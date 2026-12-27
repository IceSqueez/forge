mod support;

use std::sync::Arc;

use forge_monobank::{MonobankError, MonobankProvider};
use rstest::rstest;
use support::{CLIENT_INFO, Limits, TOKEN, provider_on};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn redirecting_bank(status: u16) -> (MockServer, MonobankProvider) {
    let bank = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(CLIENT_INFO))
        .respond_with(ResponseTemplate::new(status).insert_header("Location", "/moved"))
        .mount(&bank)
        .await;
    Mock::given(method("GET"))
        .and(path("/moved"))
        .respond_with(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("{\"jars\": []}"),
        )
        .mount(&bank)
        .await;
    let provider = provider_on(
        &bank.uri(),
        Arc::new(support::MemoryCredentials::default()),
        Limits::open().shared(),
    );
    (bank, provider)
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
        let (_bank, provider) = redirecting_bank(status).await;

        let result = provider.verify_token(TOKEN).await;

        assert!(
            matches!(result, Err(MonobankError::Http { status: got }) if got == status),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn is_never_followed() {
        let (bank, provider) = redirecting_bank(302).await;

        let _refused = provider.verify_token(TOKEN).await;

        let paths: Vec<String> = bank
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect();
        assert_eq!(paths, vec![CLIENT_INFO.to_owned()]);
    }
}
