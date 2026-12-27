mod support;

use std::sync::Arc;
use std::time::Duration;

use forge_donatello::{
    DonatelloAccount, DonatelloError, DonatelloProvider, MAX_POLL_INTERVAL, MIN_POLL_INTERVAL,
    default_rate_limiter,
};
use forge_net::RateLimitOutcome;
use forge_platform_core::PlatformError;
use rstest::rstest;
use serde_json::json;
use support::{MemoryCredentials, ScriptedLimiter, TOKEN};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn provider(
    base_url: &str,
    creds: Arc<MemoryCredentials>,
    limiter: Arc<ScriptedLimiter>,
) -> DonatelloProvider {
    support::provider_on(base_url, creds, limiter)
}

async fn me_answering(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/me"))
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

async fn verify_against(response: ResponseTemplate) -> Result<DonatelloAccount, DonatelloError> {
    let server = me_answering(response).await;
    provider(&server.uri(), Arc::default(), ScriptedLimiter::open())
        .verify_token(TOKEN)
        .await
}

type Verified = Result<DonatelloAccount, DonatelloError>;

mod verify_token {
    use super::*;

    #[tokio::test]
    async fn returns_account_for_trimmed_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .and(header("X-Token", TOKEN))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "nickname": "streamer",
                    "page": "",
                    "isActive": true,
                })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let account = provider(&server.uri(), Arc::default(), ScriptedLimiter::open())
            .verify_token(&format!(" {TOKEN} "))
            .await
            .unwrap();

        assert_eq!(
            account,
            DonatelloAccount {
                nickname: Some("streamer".to_owned()),
                page: None,
            }
        );
    }

    #[rstest]
    #[case::unauthorized(
        ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)
            .set_body_json(json!({ "success": false, "message": "Помилка авторизації" })),
        |result: &Verified| matches!(result, Err(DonatelloError::Unauthorized))
    )]
    #[case::not_found_is_profile_incomplete(
        ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND),
        |result: &Verified| matches!(result, Err(DonatelloError::ProfileIncomplete))
    )]
    #[case::server_error(
        ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR),
        |result: &Verified| matches!(result, Err(DonatelloError::Http { status: 500 }))
    )]
    #[case::non_json_body(
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("<html>"),
        |result: &Verified| matches!(result, Err(DonatelloError::MalformedResponse { .. }))
    )]
    #[tokio::test]
    async fn maps_failure_status_to_error(
        #[case] response: ResponseTemplate,
        #[case] expected: fn(&Verified) -> bool,
    ) {
        let result = verify_against(response).await;

        assert!(expected(&result), "{result:?}");
    }

    #[rstest]
    #[case::blank("   ", |result: &Verified| matches!(result, Err(DonatelloError::MissingToken)))]
    #[case::unsendable("tok\nen", |result: &Verified| matches!(result, Err(DonatelloError::MalformedToken)))]
    #[tokio::test]
    async fn rejects_unusable_token_without_request(
        #[case] token: &str,
        #[case] expected: fn(&Verified) -> bool,
    ) {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .expect(0)
            .mount(&server)
            .await;

        let result = provider(&server.uri(), Arc::default(), ScriptedLimiter::open())
            .verify_token(token)
            .await;

        assert!(expected(&result), "{result:?}");
    }

    #[tokio::test]
    async fn unreachable_service_returns_network_error() {
        let result = provider(
            "http://127.0.0.1:0",
            Arc::default(),
            ScriptedLimiter::open(),
        )
        .verify_token(TOKEN)
        .await;

        assert!(
            matches!(result, Err(DonatelloError::Network { .. })),
            "{result:?}"
        );
    }
}

mod requires_user_action {
    use super::*;

    #[rstest]
    #[case::missing_token(DonatelloError::MissingToken, true)]
    #[case::malformed_token(DonatelloError::MalformedToken, true)]
    #[case::unauthorized(DonatelloError::Unauthorized, true)]
    #[case::profile_incomplete(DonatelloError::ProfileIncomplete, true)]
    #[case::rate_limited(DonatelloError::RateLimited { retry_after_secs: 1 }, false)]
    #[case::rate_limit_exhausted(DonatelloError::RateLimitExhausted, false)]
    #[case::http(DonatelloError::Http { status: 503 }, false)]
    #[case::network(DonatelloError::Network { reason: String::new() }, false)]
    #[case::malformed_response(DonatelloError::MalformedResponse { reason: String::new() }, false)]
    #[case::invalid_donation(
        DonatelloError::InvalidDonation { donation_id: String::new(), reason: String::new() },
        false
    )]
    fn holds_only_for_token_problems(#[case] error: DonatelloError, #[case] needs_user: bool) {
        assert_eq!(error.requires_user_action(), needs_user);
    }
}

mod rate_limit {
    use super::*;

    fn too_many_requests(retry_after: Option<&str>) -> ResponseTemplate {
        let response = ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS);
        match retry_after {
            Some(value) => response.insert_header("Retry-After", value),
            None => response,
        }
    }

    #[rstest]
    #[case::numeric_retry_after(Some("7"), 7)]
    #[case::missing_retry_after_defaults(None, 30)]
    #[tokio::test]
    async fn too_many_requests_reports_retry_after(
        #[case] retry_after: Option<&str>,
        #[case] secs: u32,
    ) {
        let result = verify_against(too_many_requests(retry_after)).await;

        assert!(
            matches!(result, Err(DonatelloError::RateLimited { retry_after_secs }) if retry_after_secs == secs),
            "{result:?}"
        );
    }

    #[rstest]
    #[case::numeric_retry_after(Some("7"), Duration::from_secs(7))]
    #[case::missing_retry_after_defaults(None, Duration::from_secs(30))]
    #[tokio::test]
    async fn too_many_requests_throttles_limiter(
        #[case] retry_after: Option<&str>,
        #[case] throttle: Duration,
    ) {
        let server = me_answering(too_many_requests(retry_after)).await;
        let limiter = ScriptedLimiter::open();

        let _rate_limited = provider(&server.uri(), Arc::default(), Arc::clone(&limiter))
            .verify_token(TOKEN)
            .await;

        assert_eq!(limiter.throttles(), vec![throttle]);
    }

    #[tokio::test]
    async fn exhausted_budget_reports_rate_limit_exhausted() {
        let server = me_answering(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(json!({ "nickname": "s" })),
        )
        .await;

        let result = provider(&server.uri(), Arc::default(), ScriptedLimiter::exhausted())
            .verify_token(TOKEN)
            .await;

        assert!(
            matches!(result, Err(DonatelloError::RateLimitExhausted)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn default_budget_grants_first_twenty_calls() {
        let limiter = default_rate_limiter();
        let mut outcomes = Vec::new();
        for _ in 0..20 {
            outcomes.push(limiter.acquire(1).await);
        }

        assert!(
            outcomes
                .iter()
                .all(|outcome| *outcome == Ok(RateLimitOutcome::Granted)),
            "{outcomes:?}"
        );
    }

    #[tokio::test]
    async fn default_budget_paces_twenty_first_call_by_three_seconds() {
        let limiter = default_rate_limiter();
        for _ in 0..20 {
            let _granted = limiter.acquire(1).await;
        }

        let twenty_first = limiter.acquire(1).await;

        let Ok(RateLimitOutcome::Throttled { wait_for }) = twenty_first else {
            panic!("expected throttled, got {twenty_first:?}");
        };
        assert!(
            wait_for > Duration::from_secs(2) && wait_for <= Duration::from_secs(3),
            "{wait_for:?}"
        );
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
                "{{\"message\": \"bad token {echoed}\", \"nickname\": {echoed}"
            ));
        if let Some(value) = self.retry_after {
            response = response.insert_header("Retry-After", value);
        }
        response
    }
}

fn renderings(error: DonatelloError) -> Vec<String> {
    let rendered = vec![format!("{error:?}"), error.to_string()];
    let platform = PlatformError::from(error);
    rendered
        .into_iter()
        .chain([platform.to_string(), format!("{platform:?}")])
        .collect()
}

mod token_leak {
    use super::*;

    #[rstest]
    #[case::ok(200, None)]
    #[case::found(302, None)]
    #[case::bad_request(400, None)]
    #[case::unauthorized(401, None)]
    #[case::forbidden(403, None)]
    #[case::not_found(404, None)]
    #[case::too_many_requests(429, Some("3"))]
    #[case::internal_server_error(500, None)]
    #[case::unavailable_with_retry_after(503, Some("4"))]
    #[case::unavailable_without_retry_after(503, None)]
    #[tokio::test]
    async fn error_never_renders_echoed_token(
        #[case] status: u16,
        #[case] retry_after: Option<&'static str>,
    ) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(EchoToken {
                status,
                retry_after,
            })
            .mount(&server)
            .await;

        let error = provider(&server.uri(), Arc::default(), ScriptedLimiter::open())
            .verify_token(TOKEN)
            .await
            .unwrap_err();

        let leaked: Vec<String> = renderings(error)
            .into_iter()
            .filter(|rendered| rendered.contains(TOKEN))
            .collect();
        assert!(leaked.is_empty(), "{leaked:?}");
    }

    #[tokio::test]
    async fn network_error_never_renders_token() {
        let error = provider(
            "http://127.0.0.1:0",
            Arc::default(),
            ScriptedLimiter::open(),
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

mod save_token {
    use super::*;

    #[tokio::test]
    async fn stores_nothing_when_rejected() {
        let server = me_answering(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)).await;
        let creds = Arc::new(MemoryCredentials::default());

        let _rejected = provider(&server.uri(), Arc::clone(&creds), ScriptedLimiter::open())
            .save_token(TOKEN)
            .await;

        assert_eq!(creds.stored(forge_donatello::DONATELLO_CREDENTIAL_ID), None);
    }

    #[tokio::test]
    async fn reports_rejection_as_unauthorized() {
        let server = me_answering(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)).await;

        let result = provider(&server.uri(), Arc::default(), ScriptedLimiter::open())
            .save_token(TOKEN)
            .await;

        assert!(
            matches!(result, Err(DonatelloError::Unauthorized)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn persists_verified_token_trimmed() {
        let server = me_answering(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(json!({ "nickname": "s" })),
        )
        .await;
        let creds = Arc::new(MemoryCredentials::default());

        let _saved = provider(&server.uri(), Arc::clone(&creds), ScriptedLimiter::open())
            .save_token(&format!("{TOKEN}\n"))
            .await;

        assert!(
            creds
                .stored(forge_donatello::DONATELLO_CREDENTIAL_ID)
                .is_some_and(|bundle| bundle.contains(TOKEN) && !bundle.contains('\n'))
        );
    }
}

mod poll_interval {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[rstest]
    #[case::zero(Duration::ZERO, MIN_POLL_INTERVAL)]
    #[case::below_min(MIN_POLL_INTERVAL - SECOND, MIN_POLL_INTERVAL)]
    #[case::at_min(MIN_POLL_INTERVAL, MIN_POLL_INTERVAL)]
    #[case::above_min(MIN_POLL_INTERVAL + SECOND, MIN_POLL_INTERVAL + SECOND)]
    #[case::at_max(MAX_POLL_INTERVAL, MAX_POLL_INTERVAL)]
    #[case::above_max(MAX_POLL_INTERVAL + SECOND, MAX_POLL_INTERVAL)]
    #[tokio::test]
    async fn is_clamped(#[case] requested: Duration, #[case] applied: Duration) {
        let provider = provider(
            "http://127.0.0.1:9",
            Arc::default(),
            ScriptedLimiter::open(),
        );

        assert_eq!(provider.set_poll_interval(requested), applied);
    }
}
