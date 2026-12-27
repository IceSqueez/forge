use std::collections::BTreeSet;

use crate::gateway_support::{Harness, platform, refused_base, serve_raw_once};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    CallClass, Credential, DecodeCategory, FormBody, GatewayFailure, GatewayProfile,
    GatewayRequest, Method, MultipartBody, RequestBody,
};
use forge_types::Secret;
use rstest::rstest;
use serde::Deserialize;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const PATH_TOKEN: &str = "PathTokenZq81";
const BASE_TOKEN: &str = "BaseTokenXv27";
const QUERY_SECRET: &str = "QuerySecretMm40";
const QUERY_PLAIN: &str = "QueryPlainHb66";
const HEADER_VALUE: &str = "HeaderValueKd13";
const BEARER: &str = "BearerTokenWr59";
const API_KEY: &str = "ApiKeyValueNs72";
const FORM_SECRET: &str = "FormSecretLc05";
const JSON_VALUE: &str = "JsonValueTe38";
const SENSITIVE: [&str; 9] = [
    PATH_TOKEN,
    BASE_TOKEN,
    QUERY_SECRET,
    QUERY_PLAIN,
    HEADER_VALUE,
    BEARER,
    API_KEY,
    FORM_SECRET,
    JSON_VALUE,
];

fn assert_redacted(rendered: &str, what: &str) {
    for secret in SENSITIVE {
        assert!(
            !rendered.contains(secret),
            "{what} leaked {secret}: {rendered}"
        );
    }
}

fn webhook_request() -> GatewayRequest {
    GatewayRequest::post(format!("webhooks/1234/{PATH_TOKEN}"))
        .query("thread", QUERY_PLAIN)
        .secret_query("wait", Secret::new(QUERY_SECRET))
        .header("x-trace", HEADER_VALUE)
        .bearer(Secret::new(BEARER))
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

async fn serving(template: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(template)
        .mount(&server)
        .await;
    server
}

async fn failure_from(
    base: &str,
    profile: GatewayProfile,
    limiter: RecordingRateLimiter,
    request: GatewayRequest,
) -> GatewayFailure {
    let base = format!("{base}/api/webhooks/1/{BASE_TOKEN}");
    Harness::with_limiter(&base, profile, limiter)
        .fail(request)
        .await
}

mod debug_output {
    use super::*;

    #[rstest]
    #[case::request(format!("{:?}", webhook_request()))]
    #[case::request_with_api_key_form(format!(
        "{:?}",
        GatewayRequest::post(PATH_TOKEN)
            .api_key("x-api-key", Secret::new(API_KEY))
            .body(
                FormBody::new()
                    .secret_field("password", Secret::new(FORM_SECRET))
                    .field("user", QUERY_PLAIN)
            )
    ))]
    #[case::json_body(format!(
        "{:?}",
        RequestBody::json(&json!({ "content": JSON_VALUE })).unwrap()
    ))]
    #[case::raw_body(format!("{:?}", RequestBody::raw("text/plain", JSON_VALUE)))]
    #[case::multipart_body(format!(
        "{:?}",
        RequestBody::from(MultipartBody::new().text("payload_json", JSON_VALUE).file(
            "file",
            PATH_TOKEN,
            "audio/wav",
            JSON_VALUE
        ))
    ))]
    #[case::api_key_credential(format!(
        "{:?}",
        Credential::ApiKey {
            header: "x-api-key".to_owned(),
            key: Secret::new(API_KEY)
        }
    ))]
    #[case::scheme_credential(format!(
        "{:?}",
        Credential::Scheme {
            scheme: "OAuth".to_owned(),
            token: Secret::new(BEARER)
        }
    ))]
    #[case::request_with_scheme_credential(format!(
        "{:?}",
        GatewayRequest::get(PATH_TOKEN).authorization("OAuth", Secret::new(BEARER))
    ))]
    #[case::bearer_credential(format!("{:?}", Credential::Bearer(Secret::new(BEARER))))]
    fn hides_request_values(#[case] rendered: String) {
        assert_redacted(&rendered, "debug output");
    }

    async fn served_harness() -> (MockServer, Harness) {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .insert_header("set-cookie", HEADER_VALUE)
                .set_body_string(JSON_VALUE),
        )
        .await;
        let gateway_base = format!("{}/api/webhooks/1/{BASE_TOKEN}", server.uri());
        let harness = Harness::new(&gateway_base, platform());
        (server, harness)
    }

    #[tokio::test]
    async fn hides_response_header_body_values() {
        let (_server, harness) = served_harness().await;
        let response = harness.ok(GatewayRequest::get("x")).await;
        assert_redacted(&format!("{response:?}"), "response");
    }

    #[tokio::test]
    async fn hides_gateway_base_url_token() {
        let (_server, harness) = served_harness().await;
        assert_redacted(&format!("{:?}", harness.gateway), "gateway");
    }
}

#[tokio::test]
async fn failure_rendering_hides_url_header_credential_text_for_every_variant() {
    let echo = format!("echo {BEARER} {QUERY_SECRET}");
    let mut failures = Vec::new();
    for status in [401, 403, 404, 400, 500, 503, 429, 304] {
        let server = serving(ResponseTemplate::new(status).set_body_string(echo.clone())).await;
        failures.push(
            failure_from(
                &server.uri(),
                platform(),
                RecordingRateLimiter::granting(),
                webhook_request(),
            )
            .await,
        );
    }
    let leaky_location = serving(
        ResponseTemplate::new(reqwest::StatusCode::FOUND).insert_header(
            "Location",
            format!("http://192.0.2.1/webhooks/1234/{PATH_TOKEN}?wait={QUERY_SECRET}"),
        ),
    )
    .await;
    failures.push(
        failure_from(
            &leaky_location.uri(),
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request(),
        )
        .await,
    );
    let large = serving(
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(vec![
            b'x';
            usize::try_from(
                CallClass::OAuth.body_cap()
            )
            .unwrap()
                + 1
        ]),
    )
    .await;
    failures.push(
        failure_from(
            &large.uri(),
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request().class(CallClass::OAuth),
        )
        .await,
    );
    failures.push(
        failure_from(
            &refused_base(),
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request(),
        )
        .await,
    );
    let garbage = serve_raw_once(b"not http at all\r\n\r\n".to_vec()).await;
    failures.push(
        failure_from(
            &garbage,
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request(),
        )
        .await,
    );
    let truncated = serve_raw_once(
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort".to_vec(),
    )
    .await;
    failures.push(
        failure_from(
            &truncated,
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request(),
        )
        .await,
    );
    let token = CancellationToken::new();
    token.cancel();
    failures.push(
        failure_from(
            &refused_base(),
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request().cancel_on(token),
        )
        .await,
    );
    failures.push(
        failure_from(
            &refused_base(),
            platform(),
            RecordingRateLimiter::exhausted(),
            webhook_request(),
        )
        .await,
    );
    failures.push(
        failure_from(
            &refused_base(),
            platform(),
            RecordingRateLimiter::granting(),
            webhook_request().header("Cookie", HEADER_VALUE),
        )
        .await,
    );
    failures.push(
        Harness::new(
            &format!("https://example.invalid/{BASE_TOKEN}"),
            GatewayProfile::user_directed(false),
        )
        .fail(
            GatewayRequest::absolute(
                Method::Post,
                format!("http://10.0.0.1/webhooks/1/{PATH_TOKEN}?wait={QUERY_SECRET}"),
            )
            .bearer(Secret::new(BEARER)),
        )
        .await,
    );
    let covered: BTreeSet<&str> = failures.iter().map(variant).collect();
    assert_eq!(covered.len(), 13, "variants covered: {covered:?}");
    for failure in &failures {
        assert_redacted(&format!("{failure}"), "failure display");
        assert_redacted(&format!("{failure:?}"), "failure debug");
    }
}

#[rstest]
#[case::data(format!(r#"{{"id":"{JSON_VALUE}"}}"#), DecodeCategory::Data)]
#[case::syntax(format!("{JSON_VALUE} is not json"), DecodeCategory::Syntax)]
#[case::eof(format!(r#"{{"id":"{JSON_VALUE}"#), DecodeCategory::Eof)]
#[tokio::test]
async fn response_decode_error_carries_no_body_text(
    #[case] body: String,
    #[case] category: DecodeCategory,
) {
    #[derive(Debug, Deserialize)]
    struct Shape {
        #[expect(dead_code, reason = "held only to keep the channel open")]
        id: u32,
    }
    let server =
        serving(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string(body)).await;
    let response = Harness::new(&server.uri(), platform())
        .ok(GatewayRequest::get("x"))
        .await;
    let error = response.json::<Shape>().unwrap_err();
    assert_eq!(error.category, category);
    assert_redacted(&format!("{error}"), "decode display");
    assert_redacted(&format!("{error:?}"), "decode debug");
}
