#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use crate::gateway_streaming_support::{Step, StubServer, sized_head, stream};
use crate::gateway_support::{Harness, chunked_ok, platform, serve_raw_once};
use forge_net::{CallClass, GatewayFailure, GatewayRequest};
use rstest::rstest;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const REQUEST_CAP: u64 = 32;

async fn serving(body: Vec<u8>) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(body))
        .mount(&server)
        .await;
    server
}

fn bytes(length: u64) -> Vec<u8> {
    vec![b'x'; usize::try_from(length).unwrap()]
}

async fn send_with_request_cap(base: &str) -> Result<forge_net::GatewayResponse, GatewayFailure> {
    Harness::new(base, platform())
        .gateway
        .send(GatewayRequest::get("asset").body_cap(REQUEST_CAP))
        .await
}

mod request_cap {
    use super::*;

    #[rstest]
    #[case::empty(0)]
    #[case::at_cap(REQUEST_CAP)]
    #[tokio::test]
    async fn accepts_declared_body_within_cap(#[case] length: u64) {
        let server = serving(bytes(length)).await;

        let response = send_with_request_cap(&server.uri()).await.unwrap();

        assert_eq!(response.body().len() as u64, length);
    }

    #[tokio::test]
    async fn refuses_declared_body_one_byte_over() {
        let server = serving(bytes(REQUEST_CAP + 1)).await;

        let outcome = send_with_request_cap(&server.uri()).await;

        assert_eq!(
            outcome.unwrap_err(),
            GatewayFailure::ResponseTooLarge { cap: REQUEST_CAP }
        );
    }

    #[tokio::test]
    async fn refuses_declared_length_before_any_body_byte_arrives() {
        let server = StubServer::serving(vec![
            sized_head(usize::try_from(REQUEST_CAP + 1).unwrap()),
            Step::Hold,
        ])
        .await;
        let harness = Harness::new(&server.uri(), platform());

        let failure = harness
            .fail(GatewayRequest::get("asset").body_cap(REQUEST_CAP))
            .await;

        assert_eq!(
            failure,
            GatewayFailure::ResponseTooLarge { cap: REQUEST_CAP }
        );
    }

    #[tokio::test]
    async fn accepts_chunked_body_at_cap() {
        let half = REQUEST_CAP / 2;
        let base = serve_raw_once(chunked_ok(&[bytes(half), bytes(half)])).await;

        let response = send_with_request_cap(&base).await.unwrap();

        assert_eq!(response.body().len() as u64, REQUEST_CAP);
    }

    #[tokio::test]
    async fn refuses_chunked_body_one_byte_over_by_cumulative_size() {
        let half = REQUEST_CAP / 2;
        let base = serve_raw_once(chunked_ok(&[bytes(half), bytes(half + 1)])).await;

        let outcome = send_with_request_cap(&base).await;

        assert_eq!(
            outcome.unwrap_err(),
            GatewayFailure::ResponseTooLarge { cap: REQUEST_CAP }
        );
    }

    #[tokio::test]
    async fn never_raises_class_cap() {
        let class_cap = CallClass::OAuth.body_cap();
        let server = serving(bytes(class_cap + 1)).await;
        let harness = Harness::new(&server.uri(), platform());

        let failure = harness
            .fail(
                GatewayRequest::get("token")
                    .class(CallClass::OAuth)
                    .body_cap(class_cap * 4),
            )
            .await;

        assert_eq!(failure, GatewayFailure::ResponseTooLarge { cap: class_cap });
    }
}

mod streamed_send {
    use super::*;

    #[tokio::test]
    async fn ignores_request_cap_up_to_explicit_cap() {
        let body = bytes(REQUEST_CAP * 2);
        let server = serving(body.clone()).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("asset").body_cap(REQUEST_CAP),
            REQUEST_CAP * 2,
        )
        .await;

        assert_eq!(streamed.sink.bytes(), body);
    }

    #[tokio::test]
    async fn refuses_body_one_byte_over_explicit_cap() {
        let explicit_cap = REQUEST_CAP * 2 - 1;
        let server = serving(bytes(REQUEST_CAP * 2)).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("asset").body_cap(REQUEST_CAP),
            explicit_cap,
        )
        .await;

        assert_eq!(
            streamed.failure(),
            GatewayFailure::ResponseTooLarge { cap: explicit_cap }
        );
    }
}
