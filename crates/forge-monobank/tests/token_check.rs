mod support;

use std::sync::Arc;
use std::time::Duration;

use forge_monobank::{
    CALL_INTERVAL, MonobankError, MonobankJar, MonobankProvider, MonobankRateLimits,
};
use forge_net::{RateLimitOutcome, RateLimiter, TokenBucketRateLimiter};
use forge_platform_core::PlatformError;
use rstest::rstest;
use serde_json::json;
use support::{
    Bank, CLIENT_INFO, JAR, Limits, MemoryCredentials, OTHER_JAR, OTHER_TOKEN, ScriptedLimiter,
    TOKEN, creds_with, jar_id,
};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn provider(
    base_url: &str,
    creds: Arc<MemoryCredentials>,
    limits: MonobankRateLimits,
) -> MonobankProvider {
    support::provider_on(base_url, creds, limits)
}

async fn bank_server(bank: &Bank) -> MockServer {
    let server = MockServer::start().await;
    support::mount(&server, bank).await;
    server
}

async fn client_info_answering(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(CLIENT_INFO))
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

async fn verify_against(response: ResponseTemplate) -> Result<Vec<MonobankJar>, MonobankError> {
    let server = client_info_answering(response).await;
    provider(&server.uri(), Arc::default(), Limits::open().shared())
        .verify_token(TOKEN)
        .await
}

async fn mute_server() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
        .expect(0)
        .mount(&server)
        .await;
    server
}

type Verified = Result<Vec<MonobankJar>, MonobankError>;

mod verify_token {
    use super::*;

    #[tokio::test]
    async fn lists_safe_jars_for_trimmed_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(CLIENT_INFO))
            .and(header("X-Token", TOKEN))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "clientId": "c",
                    "name": "Streamer",
                    "accounts": [{ "id": "acc-1", "balance": 1 }],
                    "jars": [support::jar(JAR), { "id": "../escape", "currencyCode": 980 }],
                })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let jars = provider(&server.uri(), Arc::default(), Limits::open().shared())
            .verify_token(&format!(" {TOKEN} "))
            .await
            .unwrap();

        assert_eq!(
            jars.iter().map(|jar| jar.id.as_str()).collect::<Vec<_>>(),
            [JAR]
        );
    }

    #[rstest]
    #[case::unauthorized(
        ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
        |result: &Verified| matches!(result, Err(MonobankError::Unauthorized))
    )]
    #[case::forbidden(
        ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
            .set_body_json(json!({ "errorDescription": "Unknown 'X-Token'" })),
        |result: &Verified| matches!(result, Err(MonobankError::Unauthorized))
    )]
    #[case::server_error(
        ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR),
        |result: &Verified| matches!(result, Err(MonobankError::Http { status: 500 }))
    )]
    #[case::non_json_body(
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("<html>"),
        |result: &Verified| matches!(result, Err(MonobankError::MalformedResponse { .. }))
    )]
    #[tokio::test]
    async fn maps_failure_status_to_error(
        #[case] response: ResponseTemplate,
        #[case] expected: fn(&Verified) -> bool,
    ) {
        let result = verify_against(response).await;

        assert!(expected(&result), "{result:?}");
    }

    #[tokio::test]
    async fn rejected_token_requires_reauth() {
        let error = verify_against(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN))
            .await
            .unwrap_err();
        assert!(
            matches!(PlatformError::from(error), PlatformError::ReauthRequired { ref platform } if platform == "monobank")
        );
    }

    #[rstest]
    #[case::blank("   ", |result: &Verified| matches!(result, Err(MonobankError::MissingToken)))]
    #[case::unsendable(
        "tok\nen",
        |result: &Verified| matches!(result, Err(MonobankError::MalformedToken))
    )]
    #[tokio::test]
    async fn rejects_unusable_token_without_request(
        #[case] raw: &str,
        #[case] expected: fn(&Verified) -> bool,
    ) {
        let server = mute_server().await;
        let provider = provider(&server.uri(), Arc::default(), Limits::open().shared());

        let result = provider.verify_token(raw).await;

        assert!(expected(&result), "{result:?}");
    }

    #[tokio::test]
    async fn unreachable_service_returns_network_error() {
        let result = provider(
            "http://127.0.0.1:0",
            Arc::default(),
            Limits::open().shared(),
        )
        .verify_token(TOKEN)
        .await;

        assert!(
            matches!(result, Err(MonobankError::Network { .. })),
            "{result:?}"
        );
    }

    async fn verify_echoing(status: u16, retry_after: Option<&'static str>) -> Verified {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(EchoToken {
                status,
                retry_after,
            })
            .mount(&server)
            .await;
        provider(&server.uri(), Arc::default(), Limits::open().shared())
            .verify_token(TOKEN)
            .await
    }

    fn renderings(error: MonobankError) -> Vec<String> {
        let mut rendered = vec![format!("{error:?}"), error.to_string()];
        let platform = PlatformError::from(error);
        rendered.extend([platform.to_string(), format!("{platform:?}")]);
        rendered
    }

    #[rstest]
    #[case::ok(200, None)]
    #[case::found(302, None)]
    #[case::bad_request(400, None)]
    #[case::unauthorized(401, None)]
    #[case::forbidden(403, None)]
    #[case::not_found(404, None)]
    #[case::too_many_requests(429, Some("3"))]
    #[case::internal_server_error(500, None)]
    #[case::hinted_service_unavailable(503, Some("4"))]
    #[case::service_unavailable(503, None)]
    #[tokio::test]
    async fn error_never_renders_echoed_token(
        #[case] status: u16,
        #[case] retry_after: Option<&'static str>,
    ) {
        let leaked: Vec<String> =
            renderings(verify_echoing(status, retry_after).await.unwrap_err())
                .into_iter()
                .filter(|rendered| rendered.contains(TOKEN))
                .collect();

        assert!(leaked.is_empty(), "{leaked:?}");
    }

    #[tokio::test]
    async fn unreachable_error_never_renders_token() {
        let error = provider(
            "http://127.0.0.1:0",
            Arc::default(),
            Limits::open().shared(),
        )
        .verify_token(TOKEN)
        .await
        .unwrap_err();

        let leaked: Vec<String> = renderings(error)
            .into_iter()
            .filter(|rendered| rendered.contains(TOKEN))
            .collect();

        assert!(leaked.is_empty(), "{leaked:?}");
    }
}

mod rate_limit {
    use super::*;

    async fn too_many_requests(retry_after: Option<&str>) -> (Verified, Limits) {
        let mut response = ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS);
        if let Some(value) = retry_after {
            response = response.insert_header("Retry-After", value);
        }
        let server = client_info_answering(response).await;
        let limits = Limits::open();
        let result = provider(&server.uri(), Arc::default(), limits.shared())
            .verify_token(TOKEN)
            .await;
        (result, limits)
    }

    #[rstest]
    #[case::five(Some("5"), 60)]
    #[case::sixty(Some("60"), 60)]
    #[case::sixty_one(Some("61"), 61)]
    #[case::one_twenty(Some("120"), 120)]
    #[case::missing(None, 60)]
    #[tokio::test]
    async fn too_many_requests_reports_at_least_one_minute(
        #[case] retry_after: Option<&str>,
        #[case] reported: u32,
    ) {
        let (result, _limits) = too_many_requests(retry_after).await;

        assert!(
            matches!(result, Err(MonobankError::RateLimited { retry_after_secs }) if retry_after_secs == reported),
            "{result:?}"
        );
    }

    #[rstest]
    #[case::five(Some("5"), 5)]
    #[case::sixty(Some("60"), 60)]
    #[case::sixty_one(Some("61"), 61)]
    #[case::one_twenty(Some("120"), 120)]
    #[case::missing(None, 60)]
    #[tokio::test]
    async fn too_many_requests_cools_limiter_with_hint(
        #[case] retry_after: Option<&str>,
        #[case] cooled: u64,
    ) {
        let (_result, limits) = too_many_requests(retry_after).await;

        assert_eq!(
            limits.client_info.throttles(),
            vec![Duration::from_secs(cooled)]
        );
    }

    #[tokio::test]
    async fn missing_hint_cools_full_call_interval() {
        let server = client_info_answering(ResponseTemplate::new(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
        ))
        .await;
        let spare: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(10, CALL_INTERVAL));
        let limits = MonobankRateLimits {
            client_info: spare,
            statement: ScriptedLimiter::open(),
        };
        let provider = provider(&server.uri(), Arc::default(), limits);
        let before_the_refusal = std::time::Instant::now();

        let throttled = provider.verify_token(TOKEN).await;
        let retried = provider.verify_token(TOKEN).await;

        let elapsed_secs = before_the_refusal.elapsed().as_secs();
        assert!(
            matches!(throttled, Err(MonobankError::RateLimited { .. })),
            "{throttled:?}"
        );
        let full_interval = CALL_INTERVAL.as_secs();
        assert!(
            matches!(retried, Err(MonobankError::CoolingDown { retry_after_secs })
                if u64::from(retry_after_secs) <= full_interval
                    && u64::from(retry_after_secs) + elapsed_secs + 1 >= full_interval),
            "{retried:?}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[rstest]
    #[case::long_hint("90", 90)]
    #[case::short_hint_floored("7", 60)]
    #[tokio::test]
    async fn hinted_service_unavailable_is_rate_limited(
        #[case] retry_after: &str,
        #[case] reported: u32,
    ) {
        let result = verify_against(
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
                .insert_header("Retry-After", retry_after),
        )
        .await;

        assert!(
            matches!(result, Err(MonobankError::RateLimited { retry_after_secs }) if retry_after_secs == reported),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn client_info_throttle_spares_statement_limiter() {
        let server = client_info_answering(ResponseTemplate::new(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
        ))
        .await;
        let limits = Limits::open();

        assert!(
            provider(&server.uri(), Arc::default(), limits.shared())
                .verify_token(TOKEN)
                .await
                .is_err()
        );

        assert!(limits.statement.throttles().is_empty());
    }

    #[derive(Clone, Copy, Debug)]
    enum Surface {
        VerifyToken,
        StoredJars,
    }

    #[rstest]
    #[case::throttled_rounds_up(
        RateLimitOutcome::Throttled { wait_for: Duration::from_millis(41_200) },
        42
    )]
    #[case::throttled_exact(
        RateLimitOutcome::Throttled { wait_for: Duration::from_secs(7) },
        7
    )]
    #[case::exhausted(RateLimitOutcome::Exhausted, 60)]
    #[tokio::test]
    async fn local_cooldown_answers_without_request(
        #[case] outcome: RateLimitOutcome,
        #[case] secs: u32,
        #[values(Surface::VerifyToken, Surface::StoredJars)] surface: Surface,
    ) {
        const SHORTEST_SCRIPTED_WAIT: Duration = Duration::from_secs(7);
        let server = mute_server().await;
        let limits = MonobankRateLimits {
            client_info: ScriptedLimiter::answering(outcome),
            statement: ScriptedLimiter::open(),
        };
        let provider = provider(&server.uri(), creds_with(TOKEN, Some(JAR)), limits);

        let result = tokio::time::timeout(SHORTEST_SCRIPTED_WAIT, async {
            match surface {
                Surface::VerifyToken => provider.verify_token(TOKEN).await,
                Surface::StoredJars => provider.stored_jars().await,
            }
        })
        .await
        .expect("a local cooldown must not wait out the remaining time");

        assert!(
            matches!(result, Err(MonobankError::CoolingDown { retry_after_secs }) if retry_after_secs == secs),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn official_limits_allow_one_client_info_call_per_minute() {
        let bank = Bank::new(&[JAR]);
        let server = bank_server(&bank).await;
        let provider = provider(
            &server.uri(),
            Arc::default(),
            MonobankRateLimits::official(),
        );

        let first = provider.verify_token(TOKEN).await;
        let second = provider.verify_token(OTHER_TOKEN).await;

        assert!(first.is_ok(), "{first:?}");
        assert!(
            matches!(second, Err(MonobankError::CoolingDown { retry_after_secs }) if (1..=60).contains(&retry_after_secs)),
            "{second:?}"
        );
        assert_eq!(bank.client_info_calls(), 1);
    }
}

mod save_token {
    use super::*;

    #[tokio::test]
    async fn reuses_jar_list_after_verify() {
        let bank = Bank::new(&[JAR]);
        let server = bank_server(&bank).await;
        let creds = Arc::new(MemoryCredentials::default());
        let provider = provider(&server.uri(), creds.clone(), MonobankRateLimits::official());

        provider.verify_token(TOKEN).await.unwrap();
        let saved = provider.save_token(TOKEN, jar_id(JAR)).await;

        assert_eq!(
            saved
                .map(|saved| saved.id.as_str().to_owned())
                .ok()
                .as_deref(),
            Some(JAR)
        );
        assert_eq!(bank.client_info_calls(), 1);
    }

    #[tokio::test]
    async fn jar_list_is_not_reused_across_tokens() {
        let bank = Bank::new(&[JAR]);
        let server = bank_server(&bank).await;
        let provider = provider(&server.uri(), Arc::default(), Limits::open().shared());

        provider.verify_token(TOKEN).await.unwrap();
        provider.verify_token(OTHER_TOKEN).await.unwrap();

        assert_eq!(bank.client_info_calls(), 2);
    }

    #[tokio::test]
    async fn persists_token_and_selected_jar() {
        let bank = Bank::new(&[JAR, OTHER_JAR]);
        let server = bank_server(&bank).await;
        let creds = Arc::new(MemoryCredentials::default());

        let saved = provider(&server.uri(), creds.clone(), Limits::open().shared())
            .save_token(&format!("{TOKEN}\n"), jar_id(&format!(" {OTHER_JAR} ")))
            .await;

        assert!(saved.is_ok(), "{saved:?}");
        assert_eq!(
            support::stored_bundle(&creds),
            Some(json!({ "token": TOKEN, "jar_id": OTHER_JAR }))
        );
    }

    #[tokio::test]
    async fn stores_nothing_when_jar_not_listed() {
        let bank = Bank::new(&[JAR]);
        let server = bank_server(&bank).await;
        let creds = Arc::new(MemoryCredentials::default());

        let result = provider(&server.uri(), creds.clone(), Limits::open().shared())
            .save_token(TOKEN, jar_id(OTHER_JAR))
            .await;

        assert!(
            matches!(result, Err(MonobankError::JarNotFound)),
            "{result:?}"
        );
        assert_eq!(support::stored_bundle(&creds), None);
    }

    #[tokio::test]
    async fn stores_nothing_when_token_rejected() {
        let server =
            client_info_answering(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)).await;
        let creds = Arc::new(MemoryCredentials::default());

        let result = provider(&server.uri(), creds.clone(), Limits::open().shared())
            .save_token(TOKEN, jar_id(JAR))
            .await;

        assert!(
            matches!(result, Err(MonobankError::Unauthorized)),
            "{result:?}"
        );
        assert_eq!(support::stored_bundle(&creds), None);
    }
}

mod select_jar {
    use super::*;

    #[tokio::test]
    async fn requires_stored_token() {
        let server = mute_server().await;

        let result = provider(&server.uri(), Arc::default(), Limits::open().shared())
            .select_jar(jar_id(JAR))
            .await;

        assert!(
            matches!(result, Err(MonobankError::MissingToken)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn switches_jar_keeping_token() {
        let bank = Bank::new(&[JAR, OTHER_JAR]);
        let server = bank_server(&bank).await;
        let creds = creds_with(TOKEN, Some(JAR));

        let selected = provider(&server.uri(), creds.clone(), Limits::open().shared())
            .select_jar(jar_id(OTHER_JAR))
            .await;

        assert!(selected.is_ok(), "{selected:?}");
        assert_eq!(
            support::stored_bundle(&creds),
            Some(json!({ "token": TOKEN, "jar_id": OTHER_JAR }))
        );
    }
}

mod error {
    use super::*;

    #[rstest]
    #[case::missing_token(MonobankError::MissingToken, true)]
    #[case::malformed_token(MonobankError::MalformedToken, true)]
    #[case::unauthorized(MonobankError::Unauthorized, true)]
    #[case::missing_jar(MonobankError::MissingJar, true)]
    #[case::jar_not_found(MonobankError::JarNotFound, true)]
    #[case::invalid_jar_id(MonobankError::InvalidJarId, true)]
    #[case::cooling_down(MonobankError::CoolingDown { retry_after_secs: 1 }, false)]
    #[case::rate_limited(MonobankError::RateLimited { retry_after_secs: 60 }, false)]
    #[case::http(MonobankError::Http { status: 503 }, false)]
    #[case::network(MonobankError::Network { reason: String::new() }, false)]
    #[case::malformed_response(MonobankError::MalformedResponse { reason: String::new() }, false)]
    #[case::invalid_donation(
        MonobankError::InvalidDonation { donation_id: String::new(), reason: String::new() },
        false
    )]
    fn requires_user_action(#[case] error: MonobankError, #[case] expected: bool) {
        assert_eq!(error.requires_user_action(), expected);
    }
}

struct EchoToken {
    status: u16,
    retry_after: Option<&'static str>,
}

impl Respond for EchoToken {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let echoed = request
            .headers
            .get("x-token")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let mut response = ResponseTemplate::new(self.status)
            .insert_header("Location", format!("/moved?token={echoed}"))
            .insert_header("X-Echo", echoed.as_str())
            .set_body_string(format!(
                "{{\"errorDescription\": \"bad token {echoed}\", \"jars\": {echoed}"
            ));
        if let Some(value) = self.retry_after {
            response = response.insert_header("Retry-After", value);
        }
        response
    }
}
