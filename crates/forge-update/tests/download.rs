#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_net::{
    GatewayTimings, RateLimitError, RateLimitOutcome, RateLimiter, TokenBucketRateLimiter,
};
use rstest::rstest;
use tokio::sync::Notify;

use forge_update::{
    Artifact, CancelSignal, DownloadProgress, Sha256Digest, StagedArtifact, UpdateError,
    download_artifact, progress_channel,
};
use support::{Reply, SECRET, TestServer, client};

const HANG_GUARD: Duration = Duration::from_secs(30);
const SHORT_READ_IDLE: Duration = Duration::from_millis(50);
const NAME: &str = "forge-0.6.2-linux-x64.AppImage";
const STAGED_NAME: &str = ".forge-update-forge-0.6.2-linux-x64.AppImage";
const PARTIAL_NAME: &str = ".forge-update-forge-0.6.2-linux-x64.AppImage.part";

fn payload() -> Vec<u8> {
    (0..64 * 1024).map(|index| (index % 251) as u8).collect()
}

fn artifact(url: String, body: &[u8]) -> Artifact {
    Artifact {
        platform: "linux-x64".to_owned(),
        kind: "appimage".to_owned(),
        name: NAME.to_owned(),
        url,
        sha256: Sha256Digest::of(body),
        size: body.len() as u64,
    }
}

fn staging_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

async fn serve(reply: Reply) -> TestServer {
    TestServer::start(vec![("/artifact", reply)]).await
}

async fn download(artifact: &Artifact, dir: &Path) -> Result<StagedArtifact, UpdateError> {
    let (progress, _receiver) = progress_channel();
    download_artifact(&client(), artifact, dir, &progress, &CancelSignal::new()).await
}

fn corrupted() -> Vec<u8> {
    let mut body = payload();
    body[100] ^= 0xff;
    body
}

fn short() -> Vec<u8> {
    let body = payload();
    body[..body.len() - 1].to_vec()
}

fn longer() -> Vec<u8> {
    let mut body = payload();
    body.extend_from_slice(b"extra");
    body
}

fn closed_early() -> Reply {
    Reply::Declared {
        content_length: payload().len() as u64,
        body: short(),
    }
}

fn declared_oversize() -> Reply {
    Reply::Declared {
        content_length: payload().len() as u64 + 1,
        body: longer(),
    }
}

fn hash_mismatch(error: &UpdateError) -> bool {
    matches!(error, UpdateError::ArtifactHashMismatch)
}

fn size_mismatch(error: &UpdateError) -> bool {
    matches!(
        error,
        UpdateError::ArtifactSizeMismatch { expected, actual } if *actual + 1 == *expected
    )
}

fn network(error: &UpdateError) -> bool {
    matches!(error, UpdateError::Network(_))
}

fn oversized(error: &UpdateError) -> bool {
    matches!(error, UpdateError::ArtifactOversized { .. })
}

fn server_error(error: &UpdateError) -> bool {
    matches!(error, UpdateError::Status(500))
}

mod download_artifact {
    use super::*;

    #[tokio::test]
    async fn stages_under_staging_name() {
        let body = payload();
        let server = serve(Reply::Full(body.clone())).await;
        let staging = tempfile::tempdir().unwrap();

        let staged = download(&artifact(server.url("/artifact"), &body), staging.path())
            .await
            .unwrap();

        assert_eq!(staged.path, staging.path().join(STAGED_NAME));
    }

    #[tokio::test]
    async fn stages_served_bytes_alone() {
        let body = payload();
        let server = serve(Reply::Full(body.clone())).await;
        let staging = tempfile::tempdir().unwrap();

        let staged = download(&artifact(server.url("/artifact"), &body), staging.path())
            .await
            .unwrap();

        assert_eq!(std::fs::read(&staged.path).unwrap(), body);
        assert_eq!(staging_entries(staging.path()), [STAGED_NAME]);
    }

    #[tokio::test]
    async fn progress_ends_at_full_size() {
        let body = payload();
        let server = serve(Reply::CloseDelimited(body.clone())).await;
        let staging = tempfile::tempdir().unwrap();
        let (progress, receiver) = progress_channel();

        download_artifact(
            &client(),
            &artifact(server.url("/artifact"), &body),
            staging.path(),
            &progress,
            &CancelSignal::new(),
        )
        .await
        .unwrap();

        let total = body.len() as u64;
        assert_eq!(
            receiver.latest(),
            DownloadProgress {
                received: total,
                total
            }
        );
    }

    #[tokio::test]
    async fn follows_release_redirect_chain_onto_cdn_host() {
        let body = payload();
        let cdn = TestServer::start(vec![("/objects/artifact", Reply::Full(body.clone()))]).await;
        let release = TestServer::start(vec![
            (
                "/releases/latest/download/artifact",
                Reply::Redirect("/releases/download/v0.6.2/artifact".to_owned()),
            ),
            (
                "/releases/download/v0.6.2/artifact",
                Reply::Redirect(cdn.plain_url("localhost", "/objects/artifact")),
            ),
        ])
        .await;
        let staging = tempfile::tempdir().unwrap();

        let staged = download(
            &artifact(release.url("/releases/latest/download/artifact"), &body),
            staging.path(),
        )
        .await
        .unwrap();

        assert_eq!(std::fs::read(&staged.path).unwrap(), body);
    }

    mod rejected {
        use super::*;

        #[rstest]
        #[case::hash_mismatch(Reply::Full(corrupted()), hash_mismatch)]
        #[case::short_body(Reply::Full(short()), size_mismatch)]
        #[case::closed_early(closed_early(), network)]
        #[case::declared_oversize(declared_oversize(), oversized)]
        #[case::server_error(Reply::Status(500), server_error)]
        #[tokio::test]
        async fn reports_cause(#[case] reply: Reply, #[case] expected: fn(&UpdateError) -> bool) {
            let body = payload();
            let server = serve(reply).await;
            let staging = tempfile::tempdir().unwrap();

            let error = download(&artifact(server.url("/artifact"), &body), staging.path())
                .await
                .unwrap_err();

            assert!(expected(&error), "{error:?}");
        }

        #[rstest]
        #[case::hash_mismatch(Reply::Full(corrupted()))]
        #[case::short_body(Reply::Full(short()))]
        #[case::closed_early(closed_early())]
        #[case::declared_oversize(declared_oversize())]
        #[case::server_error(Reply::Status(500))]
        #[tokio::test]
        async fn leaves_staging_empty(#[case] reply: Reply) {
            let body = payload();
            let server = serve(reply).await;
            let staging = tempfile::tempdir().unwrap();

            download(&artifact(server.url("/artifact"), &body), staging.path())
                .await
                .unwrap_err();

            assert_eq!(staging_entries(staging.path()), Vec::<String>::new());
        }
    }

    #[rstest]
    #[case::closed_early(true)]
    #[case::unreachable(false)]
    #[tokio::test]
    async fn hides_url_in_network_error(#[case] reachable: bool) {
        let body = payload();
        let server = serve(closed_early()).await;
        let staging = tempfile::tempdir().unwrap();
        let url = if reachable {
            server.url("/artifact")
        } else {
            support::refused_url()
        };

        let error = download(&artifact(url, &body), staging.path())
            .await
            .unwrap_err();

        let shown = error.to_string();
        assert!(matches!(error, UpdateError::Network(_)), "{error:?}");
        assert!(
            !shown.contains(SECRET) && !shown.contains("127.0.0.1"),
            "{shown}"
        );
    }

    #[rstest]
    #[case::parent_escape("../escape.AppImage")]
    #[case::empty("")]
    #[case::hidden(".hidden")]
    #[case::nested("dir/forge.AppImage")]
    #[tokio::test]
    async fn refuses_non_plain_name_before_any_request(#[case] name: &str) {
        let body = payload();
        let server = serve(Reply::Full(body.clone())).await;
        let outer = tempfile::tempdir().unwrap();
        let staging = outer.path().join("staging");
        std::fs::create_dir(&staging).unwrap();
        let mut artifact = artifact(server.url("/artifact"), &body);
        artifact.name = name.to_owned();

        let result = download(&artifact, &staging).await;

        assert!(
            matches!(result, Err(UpdateError::InvalidArtifactName)),
            "{result:?}",
        );
        assert_eq!(server.hits(), 0);
        assert_eq!(staging_entries(outer.path()), ["staging"]);
    }

    #[tokio::test]
    async fn fails_after_read_idle_budget_when_headers_never_arrive() {
        let body = payload();
        let server = serve(Reply::Silent).await;
        let staging = tempfile::tempdir().unwrap();
        let silent_artifact = artifact(server.url("/artifact"), &body);
        let impatient = support::client_sharing(
            Arc::new(TokenBucketRateLimiter::new(1_000, Duration::from_secs(1))),
            GatewayTimings {
                streaming_read_idle: SHORT_READ_IDLE,
                ..GatewayTimings::DEFAULT
            },
        );
        let (progress, _receiver) = progress_channel();
        let started = tokio::time::Instant::now();

        let error = tokio::time::timeout(
            HANG_GUARD,
            download_artifact(
                &impatient,
                &silent_artifact,
                staging.path(),
                &progress,
                &CancelSignal::new(),
            ),
        )
        .await
        .expect("the download must give up on its own")
        .unwrap_err();

        let waited = started.elapsed();
        assert!(matches!(error, UpdateError::Network(_)), "{error:?}");
        assert!(waited >= SHORT_READ_IDLE, "waited {waited:?}");
    }
}

mod cancel {
    use super::*;

    #[tokio::test]
    async fn removes_partial_file_mid_stream() {
        let body = payload();
        let server = serve(Reply::Stall {
            content_length: body.len() as u64,
            prefix: body[..4096].to_vec(),
        })
        .await;
        let staging = tempfile::tempdir().unwrap();
        let (progress, mut receiver) = progress_channel();
        let cancel = CancelSignal::new();
        let artifact = artifact(server.url("/artifact"), &body);

        let client = client();
        let download = download_artifact(&client, &artifact, staging.path(), &progress, &cancel);
        let canceller = async {
            while let Some(step) = receiver.changed().await {
                if step.received > 0 {
                    assert!(
                        !staging_entries(staging.path()).is_empty(),
                        "no partial file while streaming",
                    );
                    cancel.cancel();
                    return;
                }
            }
        };
        let (result, ()) = tokio::join!(download, canceller);

        assert!(matches!(result, Err(UpdateError::Cancelled)), "{result:?}");
        assert!(staging_entries(staging.path()).is_empty());
    }

    #[tokio::test]
    async fn sends_no_request_when_cancelled_before_start() {
        let body = payload();
        let server = serve(Reply::Full(body.clone())).await;
        let staging = tempfile::tempdir().unwrap();
        let (progress, _receiver) = progress_channel();
        let cancel = CancelSignal::new();
        cancel.cancel();

        let result = download_artifact(
            &client(),
            &artifact(server.url("/artifact"), &body),
            staging.path(),
            &progress,
            &cancel,
        )
        .await;

        assert!(matches!(result, Err(UpdateError::Cancelled)), "{result:?}");
        assert_eq!(server.hits(), 0);
        assert!(staging_entries(staging.path()).is_empty());
    }

    struct RateLimitedCancel {
        result: Result<StagedArtifact, UpdateError>,
        hits: usize,
        left: Vec<String>,
    }

    async fn cancel_while_rate_limited() -> RateLimitedCancel {
        let body = payload();
        let server = serve(Reply::Full(body.clone())).await;
        let staging = tempfile::tempdir().unwrap();
        let (progress, _receiver) = progress_channel();
        let cancel = CancelSignal::new();
        let limiter = Arc::new(StuckLimiter::default());
        let client =
            support::client_sharing(limiter.clone() as _, forge_net::GatewayTimings::DEFAULT);
        let artifact = artifact(server.url("/artifact"), &body);

        let download = download_artifact(&client, &artifact, staging.path(), &progress, &cancel);
        let canceller = async {
            limiter.entered.notified().await;
            assert_eq!(staging_entries(staging.path()), [PARTIAL_NAME]);
            cancel.cancel();
        };
        let (result, ()) = tokio::join!(download, canceller);
        RateLimitedCancel {
            result,
            hits: server.hits(),
            left: staging_entries(staging.path()),
        }
    }

    #[tokio::test]
    async fn sends_nothing_when_cancelled_while_rate_limited() {
        let outcome = cancel_while_rate_limited().await;

        assert!(
            matches!(outcome.result, Err(UpdateError::Cancelled)),
            "{:?}",
            outcome.result
        );
        assert_eq!(outcome.hits, 0);
    }

    #[tokio::test]
    async fn removes_partial_file_when_cancelled_while_rate_limited() {
        let outcome = cancel_while_rate_limited().await;

        assert_eq!(outcome.left, Vec::<String>::new());
    }
}

mod drop {
    use super::*;

    #[tokio::test]
    async fn removes_partial_file_mid_stream() {
        let body = payload();
        let server = serve(Reply::Stall {
            content_length: body.len() as u64,
            prefix: body[..4096].to_vec(),
        })
        .await;
        let staging = tempfile::tempdir().unwrap();
        let (progress, mut receiver) = progress_channel();
        let cancel = CancelSignal::new();
        let artifact = artifact(server.url("/artifact"), &body);

        {
            let client = client();
            let download =
                download_artifact(&client, &artifact, staging.path(), &progress, &cancel);
            tokio::pin!(download);
            tokio::select! {
                result = &mut download => panic!("the stalled download finished: {result:?}"),
                step = async {
                    loop {
                        match receiver.changed().await {
                            Some(step) if step.received > 0 => return step,
                            Some(_) => continue,
                            None => panic!("progress closed"),
                        }
                    }
                } => assert!(step.received > 0),
            }
            assert!(!staging_entries(staging.path()).is_empty());
        }

        assert!(staging_entries(staging.path()).is_empty());
    }
}

#[derive(Default)]
struct StuckLimiter {
    entered: Notify,
}

#[async_trait]
impl RateLimiter for StuckLimiter {
    async fn acquire(&self, _weight: u32) -> Result<RateLimitOutcome, RateLimitError> {
        self.entered.notify_one();
        std::future::pending().await
    }

    async fn observe_remote_throttle(&self, _retry_after: Duration) {}
}
