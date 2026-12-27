use crate::gateway_support::{Harness, platform, refused_base};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{BodyExcerpt, ExpectedRefusal, GatewayFailure, GatewayRequest};
use rstest::rstest;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const BAD_REQUEST: u16 = reqwest::StatusCode::BAD_REQUEST.as_u16();
const FORBIDDEN: u16 = reqwest::StatusCode::FORBIDDEN.as_u16();
const NOT_FOUND: u16 = reqwest::StatusCode::NOT_FOUND.as_u16();
const CONFLICT: u16 = reqwest::StatusCode::CONFLICT.as_u16();
const TOO_MANY_REQUESTS: u16 = reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16();
const SERVICE_UNAVAILABLE: u16 = reqwest::StatusCode::SERVICE_UNAVAILABLE.as_u16();

async fn serving(status: u16, body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    server
}

fn expecting(refusals: Vec<ExpectedRefusal>) -> GatewayRequest {
    refusals
        .into_iter()
        .fold(GatewayRequest::get("x"), GatewayRequest::expect_refusal)
}

fn status(code: u16) -> ExpectedRefusal {
    ExpectedRefusal::status(code)
}

fn marked(code: u16, marker: &str) -> ExpectedRefusal {
    ExpectedRefusal::status_with_excerpt(code, marker)
}

async fn observed_failures(reply: u16, body: &str, refusals: Vec<ExpectedRefusal>) -> usize {
    let server = serving(reply, body).await;
    let harness = Harness::new(&server.uri(), platform());

    let failure = harness.fail(expecting(refusals)).await;

    assert_eq!(failure.status(), Some(reply));
    harness.observer.seen().len()
}

#[rstest]
#[case::status_only(CONFLICT, "", vec![status(CONFLICT)])]
#[case::status_only_ignores_body(CONFLICT, "subscription already exists", vec![status(CONFLICT)])]
#[case::status_only_on_throttle(TOO_MANY_REQUESTS, "", vec![status(TOO_MANY_REQUESTS)])]
#[case::status_only_on_server_error(SERVICE_UNAVAILABLE, "", vec![status(SERVICE_UNAVAILABLE)])]
#[case::marker_in_excerpt(
    BAD_REQUEST,
    r#"{"message":"The user is not banned."}"#,
    vec![marked(BAD_REQUEST, "not banned")]
)]
#[case::upper_case_excerpt(BAD_REQUEST, "USER IS NOT BANNED", vec![marked(BAD_REQUEST, "not banned")])]
#[case::upper_case_marker(BAD_REQUEST, "user is not banned", vec![marked(BAD_REQUEST, "NOT BANNED")])]
#[case::non_ascii_case_folding(
    BAD_REQUEST,
    "КОРИСТУВАЧ НЕ ЗАБЛОКОВАНИЙ",
    vec![marked(BAD_REQUEST, "не заблокований")]
)]
#[case::second_of_several_matches(
    BAD_REQUEST,
    "Strangers are blocked",
    vec![marked(BAD_REQUEST, "doesn't allow"), marked(BAD_REQUEST, "stranger")]
)]
#[case::status_among_markers_matches(
    FORBIDDEN,
    "",
    vec![marked(BAD_REQUEST, "not banned"), status(FORBIDDEN)]
)]
#[tokio::test]
async fn matching_refusal_keeps_failure_from_observer(
    #[case] reply: u16,
    #[case] body: &str,
    #[case] refusals: Vec<ExpectedRefusal>,
) {
    assert_eq!(observed_failures(reply, body, refusals).await, 0);
}

#[rstest]
#[case::wrong_status(NOT_FOUND, "", vec![status(CONFLICT)])]
#[case::marker_missing(
    BAD_REQUEST,
    "Missing required parameter user_id",
    vec![marked(BAD_REQUEST, "not banned")]
)]
#[case::empty_body(BAD_REQUEST, "", vec![marked(BAD_REQUEST, "not banned")])]
#[case::marker_with_wrong_status(NOT_FOUND, "user is not banned", vec![marked(BAD_REQUEST, "not banned")])]
#[case::none_of_several_matches(
    BAD_REQUEST,
    "message may not be empty",
    vec![marked(BAD_REQUEST, "stranger"), marked(BAD_REQUEST, "block"), status(CONFLICT)]
)]
#[case::no_refusal_declared(CONFLICT, "", Vec::new())]
#[tokio::test]
async fn unmatched_refusal_reports_failure_to_observer(
    #[case] reply: u16,
    #[case] body: &str,
    #[case] refusals: Vec<ExpectedRefusal>,
) {
    assert_eq!(observed_failures(reply, body, refusals).await, 1);
}

#[rstest]
#[case::transport(false)]
#[case::budget(true)]
#[tokio::test]
async fn statusless_failure_reaches_observer_despite_refusals(#[case] exhausted: bool) {
    let every_refusal = vec![
        status(BAD_REQUEST),
        status(NOT_FOUND),
        status(CONFLICT),
        status(TOO_MANY_REQUESTS),
        marked(BAD_REQUEST, ""),
    ];
    let server = serving(CONFLICT, "").await;
    let (base, limiter) = if exhausted {
        (server.uri(), RecordingRateLimiter::exhausted())
    } else {
        (refused_base(), RecordingRateLimiter::granting())
    };
    let harness = Harness::with_limiter(&base, platform(), limiter);

    let failure = harness.fail(expecting(every_refusal)).await;

    assert_eq!(failure.status(), None);
    assert_eq!(harness.observer.seen().len(), 1);
}

#[rstest]
fn refusal_never_matches_statusless_failure(
    #[values(
        GatewayFailure::Cancelled,
        GatewayFailure::BudgetExhausted { retry_after: None },
        GatewayFailure::ResponseTooLarge { cap: 1 }
    )]
    failure: GatewayFailure,
    #[values(
        status(BAD_REQUEST),
        status(NOT_FOUND),
        status(TOO_MANY_REQUESTS),
        marked(BAD_REQUEST, "")
    )]
    refusal: ExpectedRefusal,
) {
    assert!(!refusal.matches(&failure));
}

fn not_found_with_empty_excerpt() -> GatewayFailure {
    GatewayFailure::NotFound {
        excerpt: BodyExcerpt::default(),
    }
}

#[test]
fn status_refusal_matches_empty_excerpt() {
    assert!(status(NOT_FOUND).matches(&not_found_with_empty_excerpt()));
}

#[test]
fn marker_refusal_rejects_empty_excerpt() {
    assert!(!marked(NOT_FOUND, "gone").matches(&not_found_with_empty_excerpt()));
}

#[tokio::test]
async fn expected_refusal_leaves_returned_failure_unchanged() {
    let body = r#"{"error":"Bad Request","status":400,"message":"The user is not banned."}"#;
    let server = serving(BAD_REQUEST, body).await;
    let harness = Harness::new(&server.uri(), platform());

    let unexpected = harness.fail(GatewayRequest::get("x")).await;
    let expected = harness
        .fail(GatewayRequest::get("x").expect_refusal(marked(BAD_REQUEST, "NOT BANNED")))
        .await;

    assert_eq!(expected, unexpected);
}
