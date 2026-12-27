use std::sync::{Arc, OnceLock};
use std::time::Duration;

use forge_net::{
    BodyProgress, BodySink, CallClass, DEFAULT_RETRY_AFTER, Gateway, GatewayFailure,
    GatewayProfile, GatewayRequest, GatewayResponse, GatewayTimings, Method, RateLimiter,
    StreamFailure, ThrottleHintFamily, TokenBucketRateLimiter,
};
use tokio_util::sync::CancellationToken;

use crate::UpdateError;

const GITHUB_API_REQUEST_BUDGET: u32 = 60;
const GITHUB_API_WINDOW: Duration = Duration::from_secs(60 * 60);
const RELEASE_DOWNLOAD_REQUEST_BUDGET: u32 = 120;
const RELEASE_DOWNLOAD_WINDOW: Duration = Duration::from_secs(60 * 60);
const NO_HINT_WAIT: Duration = DEFAULT_RETRY_AFTER;

const RELEASE_API_PROFILE: GatewayProfile = GatewayProfile::absolute_https(
    CallClass::Catalog,
    ThrottleHintFamily::ResetEpochSeconds,
    NO_HINT_WAIT,
);
const RELEASE_DOWNLOAD_PROFILE: GatewayProfile = GatewayProfile::absolute_https(
    CallClass::Media,
    ThrottleHintFamily::RetryAfter,
    NO_HINT_WAIT,
);

#[derive(Clone)]
pub struct UpdateClient {
    release_api: Gateway,
    release_downloads: Gateway,
}

pub(crate) enum StreamError {
    TooLarge,
    Update(UpdateError),
}

#[derive(Clone)]
pub struct UpdateClientConfig {
    pub api_limiter: Arc<dyn RateLimiter>,
    pub download_limiter: Arc<dyn RateLimiter>,
    pub timings: GatewayTimings,
}

impl UpdateClientConfig {
    pub fn github() -> Self {
        static LIMITERS: OnceLock<(Arc<dyn RateLimiter>, Arc<dyn RateLimiter>)> = OnceLock::new();
        let (api_limiter, download_limiter) = LIMITERS.get_or_init(|| {
            (
                Arc::new(TokenBucketRateLimiter::new(
                    GITHUB_API_REQUEST_BUDGET,
                    GITHUB_API_WINDOW,
                )),
                Arc::new(TokenBucketRateLimiter::new(
                    RELEASE_DOWNLOAD_REQUEST_BUDGET,
                    RELEASE_DOWNLOAD_WINDOW,
                )),
            )
        });
        Self {
            api_limiter: Arc::clone(api_limiter),
            download_limiter: Arc::clone(download_limiter),
            timings: GatewayTimings::DEFAULT,
        }
    }
}

impl UpdateClient {
    pub fn new(config: UpdateClientConfig) -> Result<Self, UpdateError> {
        let UpdateClientConfig {
            api_limiter,
            download_limiter,
            timings,
        } = config;
        let build = |limiter, profile: GatewayProfile| {
            Gateway::without_base(limiter, profile.with_timings(timings), None)
                .map_err(|error| UpdateError::Client(error.to_string()))
        };
        Ok(Self {
            release_api: build(api_limiter, RELEASE_API_PROFILE)?,
            release_downloads: build(download_limiter, RELEASE_DOWNLOAD_PROFILE)?,
        })
    }

    pub(crate) async fn fetch_release_metadata(
        &self,
        url: &str,
        limit: u64,
    ) -> Result<Vec<u8>, UpdateError> {
        fetch_small(&self.release_api, url, limit).await
    }

    pub(crate) async fn fetch_release_file(
        &self,
        url: &str,
        limit: u64,
    ) -> Result<Vec<u8>, UpdateError> {
        fetch_small(&self.release_downloads, url, limit).await
    }

    pub(crate) async fn stream_release_file<S, P>(
        &self,
        url: &str,
        cap: u64,
        sink: &mut S,
        on_progress: P,
        cancel: &CancellationToken,
    ) -> Result<u64, StreamError>
    where
        S: BodySink<Error = std::io::Error>,
        P: FnMut(BodyProgress) + Send,
    {
        let request = GatewayRequest::absolute(Method::Get, url).class(CallClass::Media);
        self.release_downloads
            .send_streaming(request, cap, sink, on_progress, cancel)
            .await
            .map(|response| response.received())
            .map_err(|failure| match failure {
                StreamFailure::Gateway(GatewayFailure::ResponseTooLarge { .. }) => {
                    StreamError::TooLarge
                }
                StreamFailure::Gateway(failure) => {
                    StreamError::Update(UpdateError::from_gateway(failure))
                }
                StreamFailure::Sink(error) => StreamError::Update(UpdateError::Io(error)),
            })
    }
}

async fn fetch_small(gateway: &Gateway, url: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
    let request = GatewayRequest::absolute(Method::Get, url)
        .class(CallClass::Catalog)
        .body_cap(limit);
    gateway
        .send(request)
        .await
        .map(GatewayResponse::into_body)
        .map_err(|failure| match failure {
            GatewayFailure::ResponseTooLarge { .. } => UpdateError::ResponseTooLarge { limit },
            failure => UpdateError::from_gateway(failure),
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use forge_net::test_support::RecordingRateLimiter;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const HEADER_END: &[u8] = b"\r\n\r\n";
    const RETRY_AFTER: Duration = Duration::from_secs(7);
    const LIMIT: u64 = 16;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Call {
        Metadata,
        ReleaseFile,
        Artifact,
    }

    impl Call {
        fn uses_api_budget(self) -> bool {
            self == Self::Metadata
        }
    }

    struct Fixture {
        client: UpdateClient,
        api: Arc<RecordingRateLimiter>,
        downloads: Arc<RecordingRateLimiter>,
    }

    fn fixture(api: RecordingRateLimiter, downloads: RecordingRateLimiter) -> Fixture {
        let api = Arc::new(api);
        let downloads = Arc::new(downloads);
        let client = UpdateClient::new(UpdateClientConfig {
            api_limiter: api.clone(),
            download_limiter: downloads.clone(),
            timings: GatewayTimings::DEFAULT,
        })
        .unwrap();
        Fixture {
            client,
            api,
            downloads,
        }
    }

    fn granting() -> Fixture {
        fixture(
            RecordingRateLimiter::granting(),
            RecordingRateLimiter::granting(),
        )
    }

    struct Served {
        url: String,
        hits: Arc<AtomicUsize>,
    }

    async fn serve(response: Vec<u8>) -> Served {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                let response = response.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0_u8; 1024];
                    while !head.windows(HEADER_END.len()).any(|w| w == HEADER_END) {
                        match stream.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    if stream.write_all(&response).await.is_ok() {
                        stream.shutdown().await.ok();
                    }
                });
            }
        });
        Served { url, hits }
    }

    fn answer(status_line: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status_line}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn close_delimited(body: &[u8]) -> Vec<u8> {
        let mut out = b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_vec();
        out.extend_from_slice(body);
        out
    }

    struct MemorySink(Vec<u8>);

    impl BodySink for MemorySink {
        type Error = std::io::Error;

        async fn accept(&mut self, chunk: &[u8]) -> Result<(), std::io::Error> {
            self.0.extend_from_slice(chunk);
            Ok(())
        }
    }

    async fn run(client: &UpdateClient, call: Call, url: &str) -> Result<Vec<u8>, UpdateError> {
        match call {
            Call::Metadata => client.fetch_release_metadata(url, LIMIT).await,
            Call::ReleaseFile => client.fetch_release_file(url, LIMIT).await,
            Call::Artifact => {
                let mut sink = MemorySink(Vec::new());
                match client
                    .stream_release_file(url, LIMIT, &mut sink, |_| {}, &CancellationToken::new())
                    .await
                {
                    Ok(_) => Ok(sink.0),
                    Err(StreamError::TooLarge) => {
                        Err(UpdateError::ArtifactOversized { expected: LIMIT })
                    }
                    Err(StreamError::Update(error)) => Err(error),
                }
            }
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Framing {
        Declared,
        Streamed,
    }

    impl Framing {
        fn response(self, body: &[u8]) -> Vec<u8> {
            match self {
                Self::Declared => answer("200 OK", "", body),
                Self::Streamed => close_delimited(body),
            }
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Gateway {
        Api,
        Downloads,
    }

    fn exhausted(gateway: Gateway) -> Fixture {
        match gateway {
            Gateway::Api => fixture(
                RecordingRateLimiter::exhausted(),
                RecordingRateLimiter::granting(),
            ),
            Gateway::Downloads => fixture(
                RecordingRateLimiter::granting(),
                RecordingRateLimiter::exhausted(),
            ),
        }
    }

    mod budget {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::metadata_api(Call::Metadata, 1, 0)]
        #[case::release_file_downloads(Call::ReleaseFile, 0, 1)]
        #[case::artifact_downloads(Call::Artifact, 0, 1)]
        #[tokio::test]
        async fn draws_on_gateway_of_call(
            #[case] call: Call,
            #[case] api_draws: usize,
            #[case] download_draws: usize,
        ) {
            let served = serve(answer("200 OK", "", b"ok")).await;
            let fixture = granting();

            run(&fixture.client, call, &served.url).await.unwrap();

            assert_eq!(
                (
                    fixture.api.acquire_count(),
                    fixture.downloads.acquire_count()
                ),
                (api_draws, download_draws)
            );
        }

        #[rstest]
        #[case::api_metadata(Gateway::Api, Call::Metadata)]
        #[case::downloads_release_file(Gateway::Downloads, Call::ReleaseFile)]
        #[case::downloads_artifact(Gateway::Downloads, Call::Artifact)]
        #[tokio::test]
        async fn refuses_call_when_own_gateway_exhausted(
            #[case] gateway: Gateway,
            #[case] call: Call,
        ) {
            let served = serve(answer("200 OK", "", b"ok")).await;

            let result = run(&exhausted(gateway).client, call, &served.url).await;

            assert!(
                matches!(result, Err(UpdateError::RateLimited)),
                "{result:?}"
            );
        }

        #[rstest]
        #[case::api_metadata(Gateway::Api, Call::Metadata)]
        #[case::downloads_release_file(Gateway::Downloads, Call::ReleaseFile)]
        #[case::downloads_artifact(Gateway::Downloads, Call::Artifact)]
        #[tokio::test]
        async fn sends_no_request_when_own_gateway_exhausted(
            #[case] gateway: Gateway,
            #[case] call: Call,
        ) {
            let served = serve(answer("200 OK", "", b"ok")).await;

            run(&exhausted(gateway).client, call, &served.url)
                .await
                .unwrap_err();

            assert_eq!(served.hits.load(Ordering::SeqCst), 0);
        }

        #[rstest]
        #[case::api_release_file(Gateway::Api, Call::ReleaseFile)]
        #[case::api_artifact(Gateway::Api, Call::Artifact)]
        #[case::downloads_metadata(Gateway::Downloads, Call::Metadata)]
        #[tokio::test]
        async fn serves_call_when_other_gateway_exhausted(
            #[case] gateway: Gateway,
            #[case] call: Call,
        ) {
            let served = serve(answer("200 OK", "", b"ok")).await;

            let result = run(&exhausted(gateway).client, call, &served.url).await;

            assert_eq!(result.unwrap(), b"ok");
        }
    }

    mod throttle {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::metadata(Call::Metadata)]
        #[case::release_file(Call::ReleaseFile)]
        #[case::artifact(Call::Artifact)]
        #[tokio::test]
        async fn reports_throttle_status(#[case] call: Call) {
            let served = serve(answer("429 Too Many Requests", "retry-after: 7\r\n", b"")).await;

            let result = run(&granting().client, call, &served.url).await;

            assert!(
                matches!(result, Err(UpdateError::Status(429))),
                "{result:?}"
            );
        }

        #[rstest]
        #[case::metadata(Call::Metadata)]
        #[case::release_file(Call::ReleaseFile)]
        #[case::artifact(Call::Artifact)]
        #[tokio::test]
        async fn cools_only_receiving_gateway(#[case] call: Call) {
            let served = serve(answer("429 Too Many Requests", "retry-after: 7\r\n", b"")).await;
            let fixture = granting();

            run(&fixture.client, call, &served.url).await.unwrap_err();

            let (cooled, untouched) = if call.uses_api_budget() {
                (&fixture.api, &fixture.downloads)
            } else {
                (&fixture.downloads, &fixture.api)
            };
            assert_eq!(
                (cooled.observed_throttles(), untouched.observed_throttles()),
                (vec![RETRY_AFTER], Vec::new())
            );
        }
    }

    mod forbidden_answer {
        use rstest::rstest;

        use super::*;

        fn forbidden() -> Vec<u8> {
            answer(
                "403 Forbidden",
                "x-ratelimit-remaining: 0\r\nretry-after: 7\r\n",
                b"",
            )
        }

        #[rstest]
        #[case::metadata(Call::Metadata)]
        #[case::release_file(Call::ReleaseFile)]
        #[case::artifact(Call::Artifact)]
        #[tokio::test]
        async fn reports_plain_status(#[case] call: Call) {
            let served = serve(forbidden()).await;

            let result = run(&granting().client, call, &served.url).await;

            assert!(
                matches!(result, Err(UpdateError::Status(403))),
                "{result:?}"
            );
        }
    }

    mod body_limit {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::metadata_declared(Call::Metadata, Framing::Declared)]
        #[case::metadata_streamed(Call::Metadata, Framing::Streamed)]
        #[case::release_file_declared(Call::ReleaseFile, Framing::Declared)]
        #[case::release_file_streamed(Call::ReleaseFile, Framing::Streamed)]
        #[case::artifact_declared(Call::Artifact, Framing::Declared)]
        #[case::artifact_streamed(Call::Artifact, Framing::Streamed)]
        #[tokio::test]
        async fn accepts_body_at_limit(#[case] call: Call, #[case] framing: Framing) {
            let at_limit = vec![b'x'; LIMIT as usize];
            let served = serve(framing.response(&at_limit)).await;

            let result = run(&granting().client, call, &served.url).await;

            assert_eq!(result.unwrap(), at_limit);
        }

        #[rstest]
        #[case::metadata_declared(Call::Metadata, Framing::Declared)]
        #[case::metadata_streamed(Call::Metadata, Framing::Streamed)]
        #[case::release_file_declared(Call::ReleaseFile, Framing::Declared)]
        #[case::release_file_streamed(Call::ReleaseFile, Framing::Streamed)]
        #[tokio::test]
        async fn refuses_release_body_over_limit(#[case] call: Call, #[case] framing: Framing) {
            let served = serve(framing.response(&[b'x'; LIMIT as usize + 1])).await;

            let result = run(&granting().client, call, &served.url).await;

            assert!(
                matches!(result, Err(UpdateError::ResponseTooLarge { limit: LIMIT })),
                "{result:?}"
            );
        }

        #[rstest]
        #[case::declared(Framing::Declared)]
        #[case::streamed(Framing::Streamed)]
        #[tokio::test]
        async fn refuses_artifact_over_limit(#[case] framing: Framing) {
            let served = serve(framing.response(&[b'x'; LIMIT as usize + 1])).await;

            let result = run(&granting().client, Call::Artifact, &served.url).await;

            assert!(
                matches!(
                    result,
                    Err(UpdateError::ArtifactOversized { expected: LIMIT })
                ),
                "{result:?}"
            );
        }
    }

    mod timings {
        use rstest::rstest;

        use super::*;

        const SHORT_BUDGET: Duration = Duration::from_millis(100);
        const HANG_GUARD: Duration = Duration::from_secs(10);
        const SHORT_TIMINGS: GatewayTimings = GatewayTimings {
            interactive_total: SHORT_BUDGET,
            oauth_total: SHORT_BUDGET,
            catalog_total: SHORT_BUDGET,
            media_total: SHORT_BUDGET,
            streaming_connect: SHORT_BUDGET,
            streaming_read_idle: SHORT_BUDGET,
            max_throttle_wait: SHORT_BUDGET,
        };

        async fn silent_url() -> String {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/asset", listener.local_addr().unwrap());
            tokio::spawn(async move {
                let mut held = Vec::new();
                while let Ok((stream, _)) = listener.accept().await {
                    held.push(stream);
                }
            });
            url
        }

        #[rstest]
        #[case::metadata(Call::Metadata)]
        #[case::release_file(Call::ReleaseFile)]
        #[case::artifact(Call::Artifact)]
        #[tokio::test]
        async fn configured_budget_ends_unanswered_call(#[case] call: Call) {
            let url = silent_url().await;
            let client = UpdateClient::new(UpdateClientConfig {
                api_limiter: Arc::new(RecordingRateLimiter::granting()),
                download_limiter: Arc::new(RecordingRateLimiter::granting()),
                timings: SHORT_TIMINGS,
            })
            .unwrap();

            let result = tokio::time::timeout(HANG_GUARD, run(&client, call, &url)).await;

            assert!(
                matches!(result, Ok(Err(UpdateError::Network(_)))),
                "{result:?}"
            );
        }
    }

    mod github_client {
        use super::*;

        #[tokio::test]
        async fn shares_process_wide_budget_per_gateway() {
            let served = serve(answer("200 OK", "", b"ok")).await;
            let first = UpdateClient::new(UpdateClientConfig::github()).unwrap();
            first
                .fetch_release_metadata(&served.url, LIMIT)
                .await
                .unwrap();
            for _ in 0..2 {
                first.fetch_release_file(&served.url, LIMIT).await.unwrap();
            }

            let second = UpdateClient::new(UpdateClientConfig::github()).unwrap();

            let api = second.release_api.limiter_usage();
            let downloads = second.release_downloads.limiter_usage();
            assert_eq!(
                (api.used, api.capacity, downloads.used, downloads.capacity),
                (Some(1), Some(60), Some(2), Some(120))
            );
        }
    }
}
