#![expect(clippy::panic, reason = "test fixtures assert directly")]

use forge_net::{GatewayFailure, GatewayRequest, RequestBody, TransportKind};

use crate::gateway_support::{Harness, platform, received};
use forge_types::Secret;
use rstest::rstest;
use serde_json::json;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

const MAX_REDIRECT_HOPS: usize = 10;

async fn redirect(server: &MockServer, from: &str, status: u16, location: &str) {
    Mock::given(path(from))
        .respond_with(ResponseTemplate::new(status).insert_header("Location", location))
        .mount(server)
        .await;
}

async fn land(server: &MockServer, at: &str) {
    Mock::given(path(at))
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("landed"))
        .mount(server)
        .await;
}

async fn request_to(server: &MockServer, at: &str) -> wiremock::Request {
    received(server)
        .await
        .into_iter()
        .find(|request| request.url.path() == at)
        .unwrap_or_else(|| panic!("no request reached {at}"))
}

fn transport_kind(failure: &GatewayFailure) -> TransportKind {
    match failure {
        GatewayFailure::Transport(transport) => transport.kind(),
        other => panic!("expected a transport failure, got {other:?}"),
    }
}

fn header<'a>(request: &'a wiremock::Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
}

async fn chained(hops: usize) -> MockServer {
    let server = MockServer::start().await;
    for hop in 0..hops {
        redirect(&server, &format!("/h{hop}"), 302, &format!("/h{}", hop + 1)).await;
    }
    land(&server, &format!("/h{hops}")).await;
    server
}

mod method {
    use super::*;

    #[rstest]
    #[case::moved_permanently(301)]
    #[case::found(302)]
    #[case::see_other(303)]
    #[tokio::test]
    async fn rewrites_to_bodyless_get(#[case] status: u16) {
        let server = MockServer::start().await;
        redirect(&server, "/start", status, "/landing").await;
        land(&server, "/landing").await;
        let harness = Harness::new(&server.uri(), platform());
        let response = harness
            .ok(GatewayRequest::post("start").body(RequestBody::json(&json!({"a": 1})).unwrap()))
            .await;
        assert_eq!(response.body(), b"landed");
        let landing = request_to(&server, "/landing").await;
        assert_eq!(landing.method.as_str(), "GET");
        assert!(landing.body.is_empty());
    }

    #[rstest]
    #[case::temporary(307)]
    #[case::permanent(308)]
    #[tokio::test]
    async fn keeps_original_method_with_body(#[case] status: u16) {
        let server = MockServer::start().await;
        redirect(&server, "/start", status, "/landing").await;
        land(&server, "/landing").await;
        let harness = Harness::new(&server.uri(), platform());
        harness
            .ok(GatewayRequest::put("start").body(RequestBody::json(&json!({"a": 1})).unwrap()))
            .await;
        let landing = request_to(&server, "/landing").await;
        assert_eq!(landing.method.as_str(), "PUT");
        assert_eq!(landing.body, br#"{"a":1}"#);
    }
}

mod hop_limit {
    use super::*;

    #[tokio::test]
    async fn follows_ten_hops() {
        let server = chained(MAX_REDIRECT_HOPS).await;
        let harness = Harness::new(&server.uri(), platform());
        let response = harness.ok(GatewayRequest::get("h0")).await;
        assert_eq!(response.body(), b"landed");
    }

    #[tokio::test]
    async fn refuses_eleventh_hop() {
        let server = chained(MAX_REDIRECT_HOPS + 1).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("h0")).await;
        assert_eq!(transport_kind(&failure), TransportKind::Redirect);
    }
}

mod query_pairs {
    use super::*;

    #[tokio::test]
    async fn reach_first_hop_only() {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, "/next").await;
        land(&server, "/next").await;
        let harness = Harness::new(&server.uri(), platform());
        harness
            .ok(GatewayRequest::get("start")
                .query("page", "2")
                .secret_query("token", Secret::new("q-secret")))
            .await;
        assert_eq!(
            request_to(&server, "/start").await.url.query(),
            Some("page=2&token=q-secret")
        );
        assert_eq!(request_to(&server, "/next").await.url.query(), None);
    }
}

mod same_origin_hop {
    use super::*;

    #[rstest]
    #[case::plain_header("x-trace", "trace-1")]
    #[case::bearer_credential("authorization", "Bearer same-origin-token")]
    #[tokio::test]
    async fn keeps_request_header(#[case] name: &str, #[case] value: &str) {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, "/next").await;
        land(&server, "/next").await;
        let harness = Harness::new(&server.uri(), platform());
        harness
            .ok(GatewayRequest::get("start")
                .header("x-trace", "trace-1")
                .bearer(Secret::new("same-origin-token")))
            .await;
        let next = request_to(&server, "/next").await;
        assert_eq!(header(&next, name), Some(value));
    }
}

mod cross_origin_hop {
    use super::*;

    #[rstest]
    #[case::bearer(
        GatewayRequest::get("start")
            .header("x-trace", "trace-1")
            .bearer(Secret::new("bearer-token"))
    )]
    #[case::api_key(
        GatewayRequest::get("start")
            .header("x-trace", "trace-1")
            .api_key("x-api-key", Secret::new("api-key-value"))
    )]
    #[tokio::test]
    async fn strips_headers_for_rest_of_chain(#[case] request: GatewayRequest) {
        let origin = MockServer::start().await;
        let other = MockServer::start().await;
        redirect(&origin, "/start", 302, &format!("{}/hop", other.uri())).await;
        redirect(&other, "/hop", 307, &format!("{}/final", origin.uri())).await;
        land(&origin, "/final").await;
        let harness = Harness::new(&origin.uri(), platform());
        harness.ok(request).await;
        let start = request_to(&origin, "/start").await;
        assert!(header(&start, "x-trace").is_some());
        for hop in [
            request_to(&other, "/hop").await,
            request_to(&origin, "/final").await,
        ] {
            for name in ["x-trace", "authorization", "x-api-key"] {
                assert_eq!(header(&hop, name), None, "{name} on {}", hop.url.path());
            }
        }
    }
}

mod platform_location {
    use super::*;

    #[rstest]
    #[case::plain_http("http://192.0.2.1/plain-http")]
    #[case::ftp_scheme("ftp://192.0.2.1/file")]
    #[case::userinfo("https://user:pw@192.0.2.1/")]
    #[case::malformed("http://[::1")]
    #[tokio::test]
    async fn refused_without_following(#[case] location: &str) {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, location).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(GatewayRequest::get("start")).await;
        assert_eq!(transport_kind(&failure), TransportKind::Redirect);
        assert_eq!(received(&server).await.len(), 1);
    }
}

mod following_off {
    use super::*;

    #[rstest]
    #[case::moved_permanently(301)]
    #[case::found(302)]
    #[case::see_other(303)]
    #[case::temporary(307)]
    #[case::permanent(308)]
    #[tokio::test]
    async fn returns_redirect_as_unexpected_status(#[case] status: u16) {
        let server = MockServer::start().await;
        redirect(&server, "/start", status, "/landing").await;
        land(&server, "/landing").await;
        let harness = Harness::new(&server.uri(), platform());

        let failure = harness
            .fail(GatewayRequest::get("start").follow_redirects(false))
            .await;

        assert!(
            matches!(failure, GatewayFailure::UnexpectedStatus { status: got, .. } if got == status),
            "{failure:?}"
        );
        let paths: Vec<String> = received(&server)
            .await
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect();
        assert_eq!(paths, vec!["/start".to_owned()]);
    }
}
