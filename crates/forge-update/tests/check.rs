#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod support;

use std::sync::Arc;

use forge_update::{ManifestSource, TrustedKeys, UpdateError, fetch_release_offer, parse_version};
use rstest::rstest;
use support::{Reply, SECRET, TestServer, client};

const TEST_KEY: &str = "RWS0+7RuIDjM/BDQuhL8FdT+3ic+WhaoX5wl1/vemvOb9gMZb5FU6dmr";
const MANIFEST: &[u8] = include_bytes!("fixtures/manifest.json");
const SIGNATURE: &[u8] = include_bytes!("fixtures/manifest.json.minisig");
const MANIFEST_LIMIT: u64 = 256 * 1024;
const SIGNATURE_LIMIT: u64 = 4 * 1024;

fn test_keys() -> TrustedKeys {
    TrustedKeys::from_base64(&[TEST_KEY]).unwrap()
}

async fn serve(manifest: Reply, signature: Reply) -> (TestServer, ManifestSource) {
    let server = TestServer::start(vec![
        ("/forge-update.json", manifest),
        ("/forge-update.json.minisig", signature),
    ])
    .await;
    let source = ManifestSource::new(
        server.url("/forge-update.json"),
        server.url("/forge-update.json.minisig"),
    );
    (server, source)
}

async fn check(source: &ManifestSource, release: &str) -> Result<String, UpdateError> {
    fetch_release_offer(
        &client(),
        source,
        &test_keys(),
        &parse_version(release).unwrap(),
    )
    .await
    .map(|offer| offer.version.to_string())
}

mod fetch_release_offer {
    use super::*;

    mod release_match {
        use super::*;

        #[rstest]
        #[case::v_prefixed("v0.6.2")]
        #[case::plain("0.6.2")]
        #[tokio::test]
        async fn offers_manifest_when_release_matches(#[case] release: &str) {
            let (_server, source) = serve(
                Reply::Full(MANIFEST.to_vec()),
                Reply::Full(SIGNATURE.to_vec()),
            )
            .await;

            let result = check(&source, release).await;

            assert_eq!(result.unwrap(), "0.6.2");
        }

        #[rstest]
        #[case::older("0.6.1")]
        #[case::prerelease("0.6.2-beta.3")]
        #[case::newer("0.6.3")]
        #[tokio::test]
        async fn refuses_manifest_when_release_differs(#[case] release: &str) {
            let (_server, source) = serve(
                Reply::Full(MANIFEST.to_vec()),
                Reply::Full(SIGNATURE.to_vec()),
            )
            .await;

            let result = check(&source, release).await;

            assert!(
                matches!(result, Err(UpdateError::ReleaseVersionMismatch { .. })),
                "{result:?}",
            );
        }
    }

    mod size_limit {
        use super::*;

        #[tokio::test]
        async fn verifies_manifest_at_limit() {
            let mut at_limit = MANIFEST.to_vec();
            at_limit.resize(MANIFEST_LIMIT as usize, b' ');
            let (_server, source) =
                serve(Reply::Full(at_limit), Reply::Full(SIGNATURE.to_vec())).await;

            let result = check(&source, "0.0.1").await;

            assert!(
                matches!(result, Err(UpdateError::UntrustedSignature)),
                "{result:?}",
            );
        }

        #[tokio::test]
        async fn parses_signature_at_limit() {
            let (_server, source) = serve(
                Reply::Full(MANIFEST.to_vec()),
                Reply::CloseDelimited(vec![b'A'; SIGNATURE_LIMIT as usize]),
            )
            .await;

            let result = check(&source, "0.0.1").await;

            assert!(
                matches!(result, Err(UpdateError::MalformedSignature)),
                "{result:?}",
            );
        }

        fn declared_over(limit: u64) -> Reply {
            Reply::Stall {
                content_length: limit + 1,
                prefix: Vec::new(),
            }
        }

        #[rstest]
        #[case::manifest(declared_over(MANIFEST_LIMIT), Reply::Full(SIGNATURE.to_vec()), MANIFEST_LIMIT)]
        #[case::signature(Reply::Full(MANIFEST.to_vec()), declared_over(SIGNATURE_LIMIT), SIGNATURE_LIMIT)]
        #[tokio::test]
        async fn refuses_file_one_byte_over_its_limit(
            #[case] manifest: Reply,
            #[case] signature: Reply,
            #[case] limit: u64,
        ) {
            let (_server, source) = serve(manifest, signature).await;

            let result = check(&source, "0.0.1").await;

            assert!(
                matches!(result, Err(UpdateError::ResponseTooLarge { limit: refused }) if refused == limit),
                "{result:?}",
            );
        }
    }

    #[tokio::test]
    async fn reports_malformed_signature_when_not_utf8() {
        let (_server, source) = serve(
            Reply::Full(MANIFEST.to_vec()),
            Reply::Full(vec![0xff, 0xfe, 0xfd]),
        )
        .await;

        let result = check(&source, "0.0.1").await;

        assert!(matches!(result, Err(UpdateError::MalformedSignature)));
    }

    mod missing_asset {
        use super::*;

        async fn missing_manifest_error() -> UpdateError {
            let (_server, source) =
                serve(Reply::Status(404), Reply::Full(SIGNATURE.to_vec())).await;
            check(&source, "0.0.1").await.unwrap_err()
        }

        #[tokio::test]
        async fn reports_status() {
            let error = missing_manifest_error().await;

            assert!(matches!(error, UpdateError::Status(404)), "{error:?}");
        }

        #[tokio::test]
        async fn hides_url() {
            let error = missing_manifest_error().await;

            assert!(!error.to_string().contains(SECRET), "{error}");
        }
    }

    mod unreachable_server {
        use super::*;

        async fn unreachable_error() -> UpdateError {
            let url = support::refused_url();
            let source = ManifestSource::new(url.clone(), url);
            check(&source, "0.0.1").await.unwrap_err()
        }

        #[tokio::test]
        async fn reports_network_error() {
            let error = unreachable_error().await;

            assert!(matches!(error, UpdateError::Network(_)), "{error:?}");
        }

        #[tokio::test]
        async fn hides_url() {
            let shown = unreachable_error().await.to_string();

            assert!(
                !shown.contains(SECRET) && !shown.contains("127.0.0.1"),
                "{shown}"
            );
        }
    }

    #[tokio::test]
    async fn reports_rate_limited_when_limiter_exhausted() {
        let (_server, source) = serve(
            Reply::Full(MANIFEST.to_vec()),
            Reply::Full(SIGNATURE.to_vec()),
        )
        .await;
        let limited = support::client_sharing(
            Arc::new(forge_net::test_support::RecordingRateLimiter::exhausted()),
            forge_net::GatewayTimings::DEFAULT,
        );

        let result = fetch_release_offer(
            &limited,
            &source,
            &test_keys(),
            &parse_version("0.0.1").unwrap(),
        )
        .await;

        assert!(matches!(result, Err(UpdateError::RateLimited)));
    }
}
