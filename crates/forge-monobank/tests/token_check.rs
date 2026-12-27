mod support;

use std::sync::Arc;
use std::time::Duration;

use forge_monobank::{
    CALL_INTERVAL, MonobankError, MonobankJar, MonobankProvider, MonobankRateLimits,
};
use forge_net::{RateLimitOutcome, RateLimiter, TokenBucketRateLimiter};
use forge_platform_core::{
    IntegrationSetup, PlatformError, QuickActionFieldValue, SetupDraft, SetupStep,
};
use serde_json::json;
use support::{
    Bank, CLIENT_INFO, JAR, Limits, MemoryCredentials, OTHER_JAR, OTHER_TOKEN, ScriptedLimiter,
    TOKEN, creds_with, jar_id,
};
use tokio_stream::StreamExt as _;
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

#[tokio::test]
async fn verify_token_sends_the_token_header_and_lists_the_jars() {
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

#[tokio::test]
async fn verify_token_maps_each_failure_answer_to_its_error() {
    type Verified = Result<Vec<MonobankJar>, MonobankError>;
    type Check = fn(&Verified) -> bool;
    let cases: Vec<(ResponseTemplate, Check)> = vec![
        (
            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            |result: &Verified| matches!(result, Err(MonobankError::Unauthorized)),
        ),
        (
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
                .set_body_json(json!({ "errorDescription": "Unknown 'X-Token'" })),
            |result: &Verified| matches!(result, Err(MonobankError::Unauthorized)),
        ),
        (
            ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR),
            |result: &Verified| matches!(result, Err(MonobankError::Http { status: 500 })),
        ),
        (
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("<html>"),
            |result: &Verified| matches!(result, Err(MonobankError::MalformedResponse { .. })),
        ),
    ];
    for (response, expected) in cases {
        let result = verify_against(response).await;
        assert!(expected(&result), "{result:?}");
    }
}

#[tokio::test]
async fn rejected_token_asks_the_user_to_log_in_again() {
    let error = verify_against(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN))
        .await
        .unwrap_err();
    assert!(
        matches!(PlatformError::from(error), PlatformError::ReauthRequired { ref platform } if platform == "monobank")
    );
}

#[tokio::test]
async fn verify_token_rejects_a_blank_or_unsendable_token_without_a_request() {
    let server = mute_server().await;
    let provider = provider(&server.uri(), Arc::default(), Limits::open().shared());

    let blank = provider.verify_token("   ").await;
    let unsendable = provider.verify_token("tok\nen").await;

    assert!(
        matches!(blank, Err(MonobankError::MissingToken)),
        "{blank:?}"
    );
    assert!(
        matches!(unsendable, Err(MonobankError::MalformedToken)),
        "{unsendable:?}"
    );
}

#[tokio::test]
async fn too_many_requests_reports_at_least_a_minute_and_feeds_the_hint_to_the_limiter() {
    for (retry_after, reported, cooled) in [
        (Some("5"), 60, 5),
        (Some("60"), 60, 60),
        (Some("61"), 61, 61),
        (Some("120"), 120, 120),
        (None, 60, 60),
        (Some("soon"), 60, 60),
    ] {
        let mut response = ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS);
        if let Some(value) = retry_after {
            response = response.insert_header("Retry-After", value);
        }
        let server = client_info_answering(response).await;
        let limits = Limits::open();

        let result = provider(&server.uri(), Arc::default(), limits.shared())
            .verify_token(TOKEN)
            .await;

        assert!(
            matches!(result, Err(MonobankError::RateLimited { retry_after_secs }) if retry_after_secs == reported),
            "{retry_after:?}: {result:?}"
        );
        assert_eq!(
            limits.client_info.throttles(),
            vec![Duration::from_secs(cooled)],
            "{retry_after:?}"
        );
    }
}

#[tokio::test]
async fn too_many_requests_without_a_hint_cools_a_spare_budget_for_the_full_call_interval() {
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

#[tokio::test]
async fn service_unavailable_is_a_rate_limit_only_when_it_names_a_retry_after() {
    for (retry_after, expected) in [
        (Some("90"), "rate limited 90"),
        (Some("7"), "rate limited 60"),
        (None, "http 503"),
    ] {
        let mut response = ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE);
        if let Some(value) = retry_after {
            response = response.insert_header("Retry-After", value);
        }
        let result = verify_against(response).await;
        let matched = match expected {
            "rate limited 90" => matches!(
                result,
                Err(MonobankError::RateLimited {
                    retry_after_secs: 90
                })
            ),
            "rate limited 60" => matches!(
                result,
                Err(MonobankError::RateLimited {
                    retry_after_secs: 60
                })
            ),
            _ => matches!(result, Err(MonobankError::Http { status: 503 })),
        };
        assert!(matched, "{expected}: {result:?}");
    }
}

#[tokio::test]
async fn throttle_lands_only_on_the_endpoint_that_was_throttled() {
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

#[tokio::test]
async fn a_local_cooldown_answers_at_once_with_the_remaining_wait_and_no_request() {
    const SHORTEST_SCRIPTED_WAIT: Duration = Duration::from_secs(7);
    for (outcome, secs) in [
        (
            RateLimitOutcome::Throttled {
                wait_for: Duration::from_millis(41_200),
            },
            42,
        ),
        (
            RateLimitOutcome::Throttled {
                wait_for: Duration::from_secs(7),
            },
            7,
        ),
        (RateLimitOutcome::Exhausted, 60),
    ] {
        let server = mute_server().await;
        let limits = MonobankRateLimits {
            client_info: ScriptedLimiter::answering(outcome),
            statement: ScriptedLimiter::open(),
        };
        let provider = provider(&server.uri(), creds_with(TOKEN, Some(JAR)), limits);

        let (verified, listed) = tokio::time::timeout(SHORTEST_SCRIPTED_WAIT, async {
            (
                provider.verify_token(TOKEN).await,
                provider.stored_jars().await,
            )
        })
        .await
        .expect("a local cooldown must not wait out the remaining time");

        for result in [verified, listed] {
            assert!(
                matches!(result, Err(MonobankError::CoolingDown { retry_after_secs }) if retry_after_secs == secs),
                "{outcome:?}: {result:?}"
            );
        }
    }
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

#[tokio::test]
async fn saving_right_after_verifying_reuses_the_jar_list() {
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
async fn jar_list_of_one_token_is_not_reused_for_another() {
    let bank = Bank::new(&[JAR]);
    let server = bank_server(&bank).await;
    let provider = provider(&server.uri(), Arc::default(), Limits::open().shared());

    provider.verify_token(TOKEN).await.unwrap();
    provider.verify_token(OTHER_TOKEN).await.unwrap();

    assert_eq!(bank.client_info_calls(), 2);
}

#[tokio::test]
async fn save_token_persists_the_token_and_the_selected_jar() {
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
async fn save_token_stores_nothing_when_the_jar_is_not_among_the_tokens_jars() {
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
async fn save_token_stores_nothing_when_monobank_rejects_the_token() {
    let server = client_info_answering(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)).await;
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

#[tokio::test]
async fn save_token_refuses_an_unsafe_jar_id_without_a_request() {
    let server = mute_server().await;

    for jar in ["../client-info", "a/b", "a b", ""] {
        let draft = SetupDraft {
            values: [(
                "token".to_owned(),
                QuickActionFieldValue::Text(TOKEN.to_owned()),
            )]
            .into(),
            target: Some(jar.to_owned()),
        };
        let steps: Vec<SetupStep> = Arc::new(provider(
            &server.uri(),
            Arc::default(),
            Limits::open().shared(),
        ))
        .commit(draft)
        .collect()
        .await;
        assert!(
            matches!(
                steps.last(),
                Some(SetupStep::Failed(failure))
                    if failure.message.code_or_text().ends_with("setup_problem_no_jar")
            ),
            "{jar:?}: {steps:?}"
        );
    }
}

#[tokio::test]
async fn select_jar_needs_a_stored_token() {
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
async fn select_jar_keeps_the_stored_token_and_switches_the_jar() {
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

#[tokio::test]
async fn token_and_jar_problems_need_the_user_while_transient_failures_do_not() {
    let needs_user = [
        MonobankError::MissingToken,
        MonobankError::MalformedToken,
        MonobankError::Unauthorized,
        MonobankError::MissingJar,
        MonobankError::JarNotFound,
        MonobankError::InvalidJarId,
    ];
    let transient = [
        MonobankError::CoolingDown {
            retry_after_secs: 1,
        },
        MonobankError::RateLimited {
            retry_after_secs: 60,
        },
        MonobankError::Http { status: 503 },
        MonobankError::Network {
            reason: String::new(),
        },
        MonobankError::MalformedResponse {
            reason: String::new(),
        },
        MonobankError::InvalidDonation {
            donation_id: String::new(),
            reason: String::new(),
        },
    ];
    assert!(needs_user.iter().all(MonobankError::requires_user_action));
    assert!(!transient.iter().any(MonobankError::requires_user_action));
}

#[tokio::test]
async fn unreachable_service_is_a_network_error() {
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

#[tokio::test]
async fn no_failure_renders_a_token_the_server_echoes_back() {
    let mut errors = Vec::new();
    for (status, retry_after) in [
        (200, None),
        (302, None),
        (400, None),
        (401, None),
        (403, None),
        (404, None),
        (429, Some("3")),
        (500, None),
        (503, Some("4")),
        (503, None),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(EchoToken {
                status,
                retry_after,
            })
            .mount(&server)
            .await;
        let result = provider(&server.uri(), Arc::default(), Limits::open().shared())
            .verify_token(TOKEN)
            .await;
        errors.push(result.unwrap_err());
    }
    errors.push(
        provider(
            "http://127.0.0.1:0",
            Arc::default(),
            Limits::open().shared(),
        )
        .verify_token(TOKEN)
        .await
        .unwrap_err(),
    );

    for error in errors {
        let rendered_error = [format!("{error:?}"), error.to_string()];
        let platform = PlatformError::from(error);
        for rendered in rendered_error
            .into_iter()
            .chain([platform.to_string(), format!("{platform:?}")])
        {
            assert!(!rendered.contains(TOKEN), "token leaked: {rendered}");
        }
    }
}
