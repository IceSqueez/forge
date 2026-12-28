#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use std::collections::BTreeMap;

use forge_net::{FormBody, GatewayRequest, MultipartBody, RequestBody, RequestEncodeError};

use crate::gateway_support::{Harness, platform, received};
use forge_types::Secret;
use rstest::rstest;
use serde_json::json;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn sent(request: GatewayRequest) -> wiremock::Request {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
        .mount(&server)
        .await;
    Harness::new(&server.uri(), platform()).ok(request).await;
    received(&server).await.remove(0)
}

fn content_types(request: &wiremock::Request) -> Vec<String> {
    request
        .headers
        .get_all("content-type")
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn json_body_carries_json_content_type() {
    let request =
        sent(GatewayRequest::post("items").body(RequestBody::json(&json!({"name": "a"})).unwrap()))
            .await;
    assert_eq!(content_types(&request), vec!["application/json"]);
    assert_eq!(request.body, br#"{"name":"a"}"#);
}

#[tokio::test]
async fn explicit_content_type_replaces_body_default() {
    let request = sent(
        GatewayRequest::patch("items/1")
            .header("Content-Type", "application/merge-patch+json")
            .body(RequestBody::json(&json!({"name": null})).unwrap()),
    )
    .await;
    assert_eq!(
        content_types(&request),
        vec!["application/merge-patch+json"]
    );
}

#[test]
fn json_body_rejects_unencodable_value() {
    let unencodable: BTreeMap<(u8, u8), u8> = BTreeMap::from([((1, 2), 3)]);
    assert_eq!(
        RequestBody::json(&unencodable).unwrap_err(),
        RequestEncodeError
    );
}

#[tokio::test]
async fn raw_body_is_sent_verbatim_with_content_type() {
    let request = sent(GatewayRequest::post("ssml").body(RequestBody::raw(
        "application/ssml+xml",
        b"<speak/>".to_vec(),
    )))
    .await;
    assert_eq!(content_types(&request), vec!["application/ssml+xml"]);
    assert_eq!(request.body, b"<speak/>");
}

#[tokio::test]
async fn untyped_body_is_sent_verbatim() {
    let request =
        sent(GatewayRequest::post("hook").body(RequestBody::untyped(b"ping".to_vec()))).await;

    assert_eq!(request.body, b"ping");
}

#[tokio::test]
async fn form_body_url_encodes_plain_secret_fields() {
    let request = sent(
        GatewayRequest::post("oauth/token").body(
            FormBody::new()
                .field("grant_type", "refresh token")
                .secret_field("refresh_token", Secret::new("r&t=1")),
        ),
    )
    .await;
    assert_eq!(
        content_types(&request),
        vec!["application/x-www-form-urlencoded"]
    );
    assert_eq!(
        String::from_utf8(request.body).unwrap(),
        "grant_type=refresh+token&refresh_token=r%26t%3D1"
    );
}

#[tokio::test]
async fn multipart_body_carries_text_file_parts() {
    let request = sent(
        GatewayRequest::post("webhooks/1/t").body(
            MultipartBody::new()
                .text("payload_json", r#"{"content":"hi"}"#)
                .file("files[0]", "clip.wav", "audio/wav", b"RIFFdata".to_vec()),
        ),
    )
    .await;
    let content_type = content_types(&request).remove(0);
    assert!(
        content_type.starts_with("multipart/form-data; boundary="),
        "{content_type}"
    );
    let body = String::from_utf8(request.body).unwrap();
    for expected in [
        r#"name="payload_json""#,
        r#"{"content":"hi"}"#,
        r#"name="files[0]"; filename="clip.wav""#,
        "content-type: audio/wav",
        "RIFFdata",
    ] {
        assert!(
            body.to_ascii_lowercase()
                .contains(&expected.to_ascii_lowercase()),
            "missing {expected:?} in {body}"
        );
    }
}

#[rstest]
#[case::bearer(GatewayRequest::get("me").bearer(Secret::new("tok-1")), "authorization", "Bearer tok-1")]
#[case::scheme(
    GatewayRequest::get("me").authorization("OAuth", Secret::new("tok-2")),
    "authorization",
    "OAuth tok-2"
)]
#[case::api_key(GatewayRequest::get("me").api_key("Client-Id", Secret::new("cid-1")), "client-id", "cid-1")]
#[tokio::test]
async fn credential_reaches_server_in_its_header(
    #[case] request: GatewayRequest,
    #[case] name: &str,
    #[case] value: &str,
) {
    let request = sent(request).await;
    assert_eq!(request.headers.get(name).unwrap().to_str().unwrap(), value);
}
