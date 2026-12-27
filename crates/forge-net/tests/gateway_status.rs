#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use std::time::Duration;

use forge_net::{
    CallClass, DEFAULT_RETRY_AFTER, FormBody, GatewayFailure, GatewayProfile, GatewayRequest,
    HeaderLookup, MAX_REMOTE_COOLDOWN, ThrottleHintFamily, ThrottleScope,
};

use crate::gateway_support::{
    Harness, PLATFORM_NO_HINT_WAIT, chunked_ok, platform, platform_with, serve_raw_once,
};
use forge_types::Secret;
use rstest::rstest;
use serde::Deserialize;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const ERROR_BODY_READ_CAP: usize = 64 * 1024;
const EXCERPT_MAX_CHARS: usize = 512;
const FAR_FUTURE_EPOCH: &str = "99999999999";

async fn serving(template: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(template)
        .mount(&server)
        .await;
    server
}

async fn excerpt_for(body: Vec<u8>, request: GatewayRequest) -> String {
    let server =
        serving(ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST).set_body_bytes(body)).await;
    let harness = Harness::new(&server.uri(), platform());
    let failure = harness.fail(request).await;
    assert!(matches!(
        failure,
        GatewayFailure::ClientRejected { status: 400, .. }
    ));
    failure.excerpt().unwrap().as_str().to_owned()
}

fn variant(failure: &GatewayFailure) -> &'static str {
    match failure {
        GatewayFailure::Unauthorized { .. } => "Unauthorized",
        GatewayFailure::Forbidden { .. } => "Forbidden",
        GatewayFailure::NotFound { .. } => "NotFound",
        GatewayFailure::RateLimited { .. } => "RateLimited",
        GatewayFailure::ClientRejected { .. } => "ClientRejected",
        GatewayFailure::ServerError { .. } => "ServerError",
        GatewayFailure::UnexpectedStatus { .. } => "UnexpectedStatus",
        GatewayFailure::ProtocolNotOffered { .. } => "ProtocolNotOffered",
        GatewayFailure::BudgetExhausted { .. } => "BudgetExhausted",
        GatewayFailure::ResponseTooLarge { .. } => "ResponseTooLarge",
        GatewayFailure::Transport(_) => "Transport",
        GatewayFailure::Cancelled => "Cancelled",
        GatewayFailure::AddressRefused(_) => "AddressRefused",
        GatewayFailure::InvalidRequest(_) => "InvalidRequest",
    }
}

fn long_default_profile() -> GatewayProfile {
    GatewayProfile::platform_api(
        CallClass::Interactive,
        ThrottleHintFamily::RetryAfter,
        Duration::from_secs(7200),
    )
}

fn with_headers(mut template: ResponseTemplate, headers: &[(&str, &str)]) -> ResponseTemplate {
    for (name, value) in headers {
        template = template.insert_header(*name, *value);
    }
    template
}

async fn created_response() -> forge_net::GatewayResponse {
    let server = serving(
        ResponseTemplate::new(reqwest::StatusCode::CREATED)
            .insert_header("X-Request-Id", "req-7")
            .set_body_string("created"),
    )
    .await;
    Harness::new(&server.uri(), platform())
        .ok(GatewayRequest::post("items"))
        .await
}

async fn send_oauth(base: &str) -> Result<forge_net::GatewayResponse, GatewayFailure> {
    Harness::new(base, platform())
        .gateway
        .send(GatewayRequest::post("token").class(CallClass::OAuth))
        .await
}

mod success {
    use super::*;

    #[tokio::test]
    async fn exposes_status() {
        assert_eq!(created_response().await.status(), 201);
    }

    #[rstest]
    #[case::lower("x-request-id")]
    #[case::upper("X-REQUEST-ID")]
    #[case::canonical("X-Request-Id")]
    #[tokio::test]
    async fn finds_header_case_insensitively(#[case] name: &str) {
        assert_eq!(created_response().await.header_value(name), Some("req-7"));
    }

    #[tokio::test]
    async fn returns_none_for_missing_header() {
        assert_eq!(created_response().await.header_value("x-missing"), None);
    }

    #[tokio::test]
    async fn exposes_body() {
        assert_eq!(created_response().await.body(), b"created");
    }

    #[tokio::test]
    async fn decodes_json_into_caller_type() {
        #[derive(Debug, Deserialize, PartialEq)]
        struct Item {
            id: u32,
            name: String,
        }
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_string(r#"{"id":4,"name":"x"}"#),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let response = harness.ok(GatewayRequest::get("items/4")).await;
        assert_eq!(
            response.json::<Item>().unwrap(),
            Item {
                id: 4,
                name: "x".to_owned()
            }
        );
    }
}

mod body_cap {
    use super::*;

    fn class_cap() -> usize {
        usize::try_from(CallClass::OAuth.body_cap()).unwrap()
    }

    #[rstest]
    #[case::one_under(1)]
    #[case::at_cap(0)]
    #[tokio::test]
    async fn accepts_declared_body_within_class_cap(#[case] under: usize) {
        let len = class_cap() - under;
        let server =
            serving(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(vec![b'x'; len]))
                .await;
        let response = send_oauth(&server.uri()).await.unwrap();
        assert_eq!(response.body().len(), len);
    }

    #[tokio::test]
    async fn refuses_declared_body_one_over_class_cap() {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_bytes(vec![b'x'; class_cap() + 1]),
        )
        .await;
        let failure = send_oauth(&server.uri()).await.unwrap_err();
        assert_eq!(
            failure,
            GatewayFailure::ResponseTooLarge {
                cap: CallClass::OAuth.body_cap()
            }
        );
    }

    #[tokio::test]
    async fn accepts_chunked_body_summing_to_class_cap() {
        let half = class_cap() / 2;
        let base = serve_raw_once(chunked_ok(&[vec![b'a'; half], vec![b'b'; half]])).await;
        let response = send_oauth(&base).await.unwrap();
        assert_eq!(response.body().len(), half * 2);
    }

    #[tokio::test]
    async fn refuses_chunked_body_summing_one_over_class_cap() {
        let half = class_cap() / 2;
        let base = serve_raw_once(chunked_ok(&[vec![b'a'; half], vec![b'b'; half + 1]])).await;
        let failure = send_oauth(&base).await.unwrap_err();
        assert_eq!(
            failure,
            GatewayFailure::ResponseTooLarge {
                cap: CallClass::OAuth.body_cap()
            }
        );
    }

    #[tokio::test]
    async fn falls_back_to_profile_default_class() {
        let oauth_cap = class_cap();
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_bytes(vec![b'x'; oauth_cap + 1]),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let response = harness.ok(GatewayRequest::get("big")).await;
        assert_eq!(response.body().len(), oauth_cap + 1);
    }
}

mod throttle {
    use super::*;

    #[rstest]
    #[case::retry_after_on_429(platform(), 429, &[("Retry-After", "12")], Duration::from_secs(12), ThrottleScope::Bucket)]
    #[case::missing_hint_uses_profile_default(platform(), 429, &[], PLATFORM_NO_HINT_WAIT, ThrottleScope::Bucket)]
    #[case::unparsable_retry_after_uses_profile_default(platform(), 429, &[("Retry-After", "soon")], PLATFORM_NO_HINT_WAIT, ThrottleScope::Bucket)]
    #[case::retry_after_clamped_to_ceiling(platform(), 429, &[("Retry-After", "7200")], MAX_REMOTE_COOLDOWN, ThrottleScope::Bucket)]
    #[case::long_profile_default_clamped_to_ceiling(long_default_profile(), 429, &[], MAX_REMOTE_COOLDOWN, ThrottleScope::Bucket)]
    #[case::user_directed_default(GatewayProfile::user_directed(true), 429, &[], DEFAULT_RETRY_AFTER, ThrottleScope::Bucket)]
    #[case::retry_after_on_503(platform(), 503, &[("Retry-After", "9")], Duration::from_secs(9), ThrottleScope::Bucket)]
    #[case::retry_after_on_503_clamped_to_ceiling(platform(), 503, &[("Retry-After", "7200")], MAX_REMOTE_COOLDOWN, ThrottleScope::Bucket)]
    #[case::far_reset_epoch_clamped_to_ceiling(platform_with(ThrottleHintFamily::ResetEpochSeconds), 429, &[("Ratelimit-Reset", FAR_FUTURE_EPOCH)], MAX_REMOTE_COOLDOWN, ThrottleScope::Bucket)]
    #[case::far_reset_epoch_on_503_falls_back_to_retry_after(platform_with(ThrottleHintFamily::ResetEpochSeconds), 503, &[("Ratelimit-Reset", FAR_FUTURE_EPOCH), ("Retry-After", "9")], Duration::from_secs(9), ThrottleScope::Bucket)]
    #[case::global_marker_on_503_keeps_bucket_scope(platform_with(ThrottleHintFamily::ResetAfterSeconds), 503, &[("x-ratelimit-scope", "global"), ("Retry-After", "4")], Duration::from_secs(4), ThrottleScope::Bucket)]
    #[case::reset_after_seconds(platform_with(ThrottleHintFamily::ResetAfterSeconds), 429, &[("x-ratelimit-reset-after", "2.5")], Duration::from_millis(2500), ThrottleScope::Bucket)]
    #[case::global_scope_reads_retry_after(platform_with(ThrottleHintFamily::ResetAfterSeconds), 429, &[("x-ratelimit-reset-after", "2.5"), ("x-ratelimit-scope", "global"), ("Retry-After", "4")], Duration::from_secs(4), ThrottleScope::Global)]
    #[tokio::test]
    async fn feeds_rate_limited_wait_to_limiter_once(
        #[case] profile: GatewayProfile,
        #[case] status: u16,
        #[case] headers: &[(&str, &str)],
        #[case] retry_after: Duration,
        #[case] scope: ThrottleScope,
    ) {
        let template = with_headers(
            ResponseTemplate::new(status).set_body_string("slow down"),
            headers,
        );
        let server = serving(template).await;
        let harness = Harness::new(&server.uri(), profile);
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert!(
            matches!(
                &failure,
                GatewayFailure::RateLimited { status: s, retry_after: r, scope: sc, .. }
                    if *s == status && *r == retry_after && *sc == scope
            ),
            "{failure:?}"
        );
        assert_eq!(harness.limiter.observed_throttles(), vec![retry_after]);
    }

    const SECRET: &str = "THROTTLE-SECRET";

    fn masked_long_body() -> (String, String) {
        let long_tail = "é".repeat(EXCERPT_MAX_CHARS);
        (
            format!("{SECRET}{long_tail}"),
            format!(
                "***{}",
                "é".repeat(EXCERPT_MAX_CHARS - "***".chars().count())
            ),
        )
    }

    #[rstest]
    #[case::trimmed_masked((format!("  quota for {SECRET} reached \n"), "quota for *** reached".to_owned()))]
    #[case::masked_before_cut(masked_long_body())]
    #[case::oversized_body_empty(("z".repeat(ERROR_BODY_READ_CAP + 1), String::new()))]
    #[tokio::test]
    async fn carries_error_excerpt(
        #[case] body_and_expected: (String, String),
        #[values(429, 503)] status: u16,
    ) {
        let (body, expected) = body_and_expected;
        let server = serving(
            ResponseTemplate::new(status)
                .insert_header("Retry-After", "3")
                .set_body_string(body),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness
            .fail(GatewayRequest::get("x").bearer(Secret::new(SECRET)))
            .await;
        assert!(
            matches!(&failure, GatewayFailure::RateLimited { .. }),
            "{failure:?}"
        );
        assert_eq!(
            failure.excerpt().map(|e| e.as_str()),
            Some(expected.as_str())
        );
    }
}

mod service_unavailable {
    use super::*;

    #[tokio::test]
    async fn without_hint_is_server_error_without_limiter_feedback() {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
                .set_body_string("maintenance"),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert!(matches!(
            &failure,
            GatewayFailure::ServerError { status: 503, excerpt } if excerpt.as_str() == "maintenance"
        ));
        assert!(harness.limiter.observed_throttles().is_empty());
    }

    #[rstest]
    #[case::far_future_reset_epoch(platform_with(ThrottleHintFamily::ResetEpochSeconds), &[("Ratelimit-Reset", FAR_FUTURE_EPOCH)])]
    #[case::unparsable_retry_after(platform(), &[("Retry-After", "soon")])]
    #[tokio::test]
    async fn with_unusable_hint_is_server_error_without_limiter_feedback(
        #[case] profile: GatewayProfile,
        #[case] headers: &[(&str, &str)],
    ) {
        let template = with_headers(
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE).set_body_string("down"),
            headers,
        );
        let server = serving(template).await;
        let harness = Harness::new(&server.uri(), profile);
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert_eq!(variant(&failure), "ServerError");
        assert!(harness.limiter.observed_throttles().is_empty());
    }
}

mod status_mapping {
    use super::*;

    #[rstest]
    #[case::unauthorized(401, "Unauthorized", None)]
    #[case::forbidden(403, "Forbidden", None)]
    #[case::not_found(404, "NotFound", None)]
    #[case::bad_request(400, "ClientRejected", None)]
    #[case::conflict(409, "ClientRejected", None)]
    #[case::unprocessable(422, "ClientRejected", None)]
    #[case::internal_error(500, "ServerError", None)]
    #[case::bad_gateway(502, "ServerError", None)]
    #[case::gateway_timeout(504, "ServerError", None)]
    #[case::multiple_choices(300, "UnexpectedStatus", Some("/elsewhere"))]
    #[case::moved_permanently(301, "UnexpectedStatus", None)]
    #[case::found(302, "UnexpectedStatus", None)]
    #[case::temporary_redirect(307, "UnexpectedStatus", None)]
    #[tokio::test]
    async fn maps_non_throttle_status_to_failure_variant(
        #[case] status: u16,
        #[case] expected: &str,
        #[case] location: Option<&str>,
    ) {
        let mut template = ResponseTemplate::new(status).set_body_string("  reason  ");
        if let Some(location) = location {
            template = template.insert_header("Location", location);
        }
        let server = serving(template).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert_eq!(variant(&failure), expected);
        assert_eq!(failure.status(), Some(status));
        assert_eq!(failure.excerpt().unwrap().as_str(), "reason");
        assert!(harness.limiter.observed_throttles().is_empty());
    }

    #[tokio::test]
    async fn forbidden_with_throttle_headers_stays_forbidden_without_limiter_feedback() {
        let template = with_headers(
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN),
            &[("x-ratelimit-remaining", "0"), ("Retry-After", "7")],
        );
        let server = serving(template).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert_eq!(variant(&failure), "Forbidden");
        assert!(harness.limiter.observed_throttles().is_empty());
    }

    #[tokio::test]
    async fn not_modified_is_unexpected_status_with_empty_excerpt() {
        let server = serving(ResponseTemplate::new(reqwest::StatusCode::NOT_MODIFIED)).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert!(matches!(
            &failure,
            GatewayFailure::UnexpectedStatus { status: 304, excerpt } if excerpt.is_empty()
        ));
    }
}

mod excerpt {
    use super::*;

    #[rstest]
    #[case::one_under_limit(EXCERPT_MAX_CHARS - 1, EXCERPT_MAX_CHARS - 1)]
    #[case::at_limit(EXCERPT_MAX_CHARS, EXCERPT_MAX_CHARS)]
    #[case::one_over_limit(EXCERPT_MAX_CHARS + 1, EXCERPT_MAX_CHARS)]
    #[case::far_over_limit(600, EXCERPT_MAX_CHARS)]
    #[tokio::test]
    async fn keeps_at_most_512_chars_counting_multibyte_as_one(
        #[case] len: usize,
        #[case] kept: usize,
    ) {
        let excerpt = excerpt_for("é".repeat(len).into_bytes(), GatewayRequest::get("x")).await;
        assert_eq!(excerpt, "é".repeat(kept));
    }

    #[tokio::test]
    async fn trims_before_cutting() {
        let body = format!(" \r\n\t{}\n", "a".repeat(EXCERPT_MAX_CHARS));
        let excerpt = excerpt_for(body.into_bytes(), GatewayRequest::get("x")).await;
        assert_eq!(excerpt, "a".repeat(EXCERPT_MAX_CHARS));
    }

    #[tokio::test]
    async fn decodes_invalid_utf8_lossily() {
        let excerpt = excerpt_for(vec![0xff, b'o', b'k', 0xc3], GatewayRequest::get("x")).await;
        assert_eq!(excerpt, "\u{FFFD}ok\u{FFFD}");
    }

    #[rstest]
    #[case::at_read_cap(ERROR_BODY_READ_CAP, false)]
    #[case::one_over_read_cap(ERROR_BODY_READ_CAP + 1, true)]
    #[tokio::test]
    async fn is_empty_only_past_64_kib_read_cap(#[case] len: usize, #[case] empty: bool) {
        let excerpt = excerpt_for(vec![b'z'; len], GatewayRequest::get("x")).await;
        assert_eq!(excerpt.is_empty(), empty);
    }

    const MIXED_BODY: &str =
        "bearer=BEARER-1 key=APIKEY-1 query=QSECRET-1 form=FSECRET-1 plain=PLAIN-1 open=OPEN-1";

    #[rstest]
    #[case::every_secret_kind(
        MIXED_BODY,
        GatewayRequest::post("x")
            .bearer(Secret::new("BEARER-1"))
            .secret_query("token", Secret::new("QSECRET-1"))
            .query("open", "OPEN-1")
            .body(
                FormBody::new()
                    .secret_field("password", Secret::new("FSECRET-1"))
                    .field("user", "PLAIN-1"),
            ),
        "bearer=*** key=APIKEY-1 query=*** form=*** plain=PLAIN-1 open=OPEN-1",
    )]
    #[case::custom_authorization_scheme(
        MIXED_BODY,
        GatewayRequest::get("x").authorization("OAuth", Secret::new("BEARER-1")),
        "bearer=*** key=APIKEY-1 query=QSECRET-1 form=FSECRET-1 plain=PLAIN-1 open=OPEN-1",
    )]
    #[case::bearer_only(
        MIXED_BODY,
        GatewayRequest::get("x").bearer(Secret::new("BEARER-1")),
        "bearer=*** key=APIKEY-1 query=QSECRET-1 form=FSECRET-1 plain=PLAIN-1 open=OPEN-1",
    )]
    #[case::api_key_only(
        MIXED_BODY,
        GatewayRequest::get("x").api_key("x-api-key", Secret::new("APIKEY-1")),
        "bearer=BEARER-1 key=*** query=QSECRET-1 form=FSECRET-1 plain=PLAIN-1 open=OPEN-1",
    )]
    #[case::longer_query_secret_over_shorter_bearer(
        "abcdef",
        GatewayRequest::get("x")
            .bearer(Secret::new("abc"))
            .secret_query("t", Secret::new("abcdef")),
        "***",
    )]
    #[case::longer_bearer_over_shorter_query_secret(
        "abcdef",
        GatewayRequest::get("x")
            .bearer(Secret::new("abcdef"))
            .secret_query("t", Secret::new("abc")),
        "***",
    )]
    #[case::longer_query_secret_listed_last(
        "abcdef",
        GatewayRequest::get("x")
            .secret_query("short", Secret::new("abc"))
            .secret_query("long", Secret::new("abcdef")),
        "***",
    )]
    #[case::longer_query_secret_listed_first(
        "abcdef",
        GatewayRequest::get("x")
            .secret_query("long", Secret::new("abcdef"))
            .secret_query("short", Secret::new("abc")),
        "***",
    )]
    #[case::empty_bearer(
        "plain reason",
        GatewayRequest::get("x").bearer(Secret::new("")),
        "plain reason",
    )]
    #[case::empty_query_secret(
        "plain reason",
        GatewayRequest::get("x").secret_query("t", Secret::new("")),
        "plain reason",
    )]
    #[case::empty_form_secret(
        "plain reason",
        GatewayRequest::post("x")
            .bearer(Secret::new(""))
            .body(FormBody::new().secret_field("p", Secret::new(""))),
        "plain reason",
    )]
    #[tokio::test]
    async fn masks_request_secrets_only(
        #[case] body: &str,
        #[case] request: GatewayRequest,
        #[case] expected: &str,
    ) {
        let excerpt = excerpt_for(body.as_bytes().to_vec(), request).await;
        assert_eq!(excerpt, expected);
    }

    #[tokio::test]
    async fn masks_secret_straddling_cut_before_cutting() {
        let secret = "STRADDLING-SECRET";
        let body = format!("{}{secret}", "a".repeat(EXCERPT_MAX_CHARS - 2));
        let excerpt = excerpt_for(
            body.into_bytes(),
            GatewayRequest::get("x").bearer(Secret::new(secret)),
        )
        .await;
        assert_eq!(excerpt, format!("{}**", "a".repeat(EXCERPT_MAX_CHARS - 2)));
    }
}
