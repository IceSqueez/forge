mod support;

use std::sync::Arc;

use forge_donatello::DonatelloError;
use rstest::rstest;
use support::{ScriptedLimiter, TOKEN, provider_on};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn redirecting_server(status: u16) -> MockServer {
    let donatello = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/me"))
        .respond_with(ResponseTemplate::new(status).insert_header("Location", "/moved"))
        .mount(&donatello)
        .await;
    Mock::given(method("GET"))
        .and(path("/moved"))
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("{}"))
        .mount(&donatello)
        .await;
    donatello
}

async fn verify_against(donatello: &MockServer) -> Result<(), DonatelloError> {
    let provider = provider_on(
        &donatello.uri(),
        Arc::new(support::MemoryCredentials::default()),
        ScriptedLimiter::open(),
    );
    provider.verify_token(TOKEN).await.map(|_| ())
}

mod redirect {
    use super::*;

    #[rstest]
    #[case::moved_permanently(301)]
    #[case::found(302)]
    #[case::temporary(307)]
    #[case::permanent(308)]
    #[tokio::test]
    async fn is_refused_as_http_error(#[case] status: u16) {
        let donatello = redirecting_server(status).await;

        let result = verify_against(&donatello).await;

        assert!(
            matches!(result, Err(DonatelloError::Http { status: got }) if got == status),
            "{result:?}"
        );
    }

    #[rstest]
    #[case::moved_permanently(301)]
    #[case::found(302)]
    #[case::temporary(307)]
    #[case::permanent(308)]
    #[tokio::test]
    async fn is_never_followed(#[case] status: u16) {
        let donatello = redirecting_server(status).await;

        let _refused = verify_against(&donatello).await;

        let paths: Vec<String> = donatello
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect();
        assert_eq!(paths, vec!["/me".to_owned()]);
    }
}
