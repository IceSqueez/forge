mod signer;
mod synth;
mod voices;

use async_trait::async_trait;
use forge_speech_types::PcmBuffer;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{ENGINE_ID_POLLY, SynthesisRequest, TtsEngine, TtsError};

use crate::credentials::PollyCredentials;
use crate::factory::{CloudEngine, CloudEngineFactory};
use crate::network::{ProviderGateway, ProviderLink, is_dns_label};
use crate::policy::{RetryConfig, retry_synthesize};
use signer::PollySigner;

pub(crate) const SAMPLE_RATE_HZ: u32 = 16_000;
const INVALID_REGION: &str = "AWS region must be a single region name such as us-east-1";

pub struct PollyEngine {
    id: EngineId,
    signer: PollySigner,
    link: ProviderLink,
    retry_cfg: RetryConfig,
}

fn resolved_base_url(creds: &PollyCredentials) -> String {
    creds
        .base_url
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://polly.{}.amazonaws.com", creds.region))
}

impl PollyEngine {
    fn new(credentials: PollyCredentials, provider: &ProviderGateway) -> Result<Self, TtsError> {
        let id = EngineId(ENGINE_ID_POLLY.into());
        if credentials.base_url.is_none() && !is_dns_label(&credentials.region) {
            return Err(TtsError::EngineUnavailable {
                id,
                detail: INVALID_REGION.into(),
            });
        }
        let base_url = resolved_base_url(&credentials);
        let link = provider
            .link(&base_url)
            .map_err(|e| TtsError::EngineUnavailable {
                id: id.clone(),
                detail: e.to_string(),
            })?;
        Ok(Self {
            id,
            signer: PollySigner::new(credentials),
            retry_cfg: link.retry_config(),
            link,
        })
    }
}

pub type PollyEngineFactory = CloudEngineFactory<PollyEngine>;

impl CloudEngine for PollyEngine {
    type Credentials = PollyCredentials;

    const ENGINE_ID: &'static str = ENGINE_ID_POLLY;

    fn connect(
        credentials: Self::Credentials,
        provider: &ProviderGateway,
    ) -> Result<Self, TtsError> {
        Self::new(credentials, provider)
    }
}

#[async_trait]
impl TtsEngine for PollyEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }

    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        voices::fetch_voices(&self.link, &self.signer)
            .await
            .map_err(|error| error.into_tts(ENGINE_ID_POLLY))
    }

    async fn synthesize(&self, request: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        let link = self.link.clone();
        let signer = self.signer.clone();
        let cfg = self.retry_cfg.clone();

        retry_synthesize(self.id.clone(), cfg, move || {
            let link = link.clone();
            let signer = signer.clone();
            let req = request.clone();
            async move {
                synth::synthesize(&link, &signer, req)
                    .await
                    .map_err(|error| error.into_tts(ENGINE_ID_POLLY))
            }
        })
        .await
    }

    async fn test_connection(&self) -> Result<(), TtsError> {
        synth::probe_connection(&self.link, &self.signer)
            .await
            .map_err(|error| error.into_tts(ENGINE_ID_POLLY))
    }
}

#[cfg(test)]
mod tests {
    use forge_speech_types::VoiceId;

    use super::*;
    use crate::CloudGateways;
    use crate::polly::signer::test_support::{
        POLLY_SERVICE, REGION, SECRET_ACCESS_KEY, WireRequest, credentials,
    };
    use rstest::rstest;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn build(region: &str, base_url: Option<&str>) -> Result<PollyEngine, TtsError> {
        PollyEngine::new(
            PollyCredentials {
                region: region.into(),
                ..credentials(base_url)
            },
            &CloudGateways::new().provider(ENGINE_ID_POLLY),
        )
    }

    fn is_unavailable_without_secret(result: &Result<PollyEngine, TtsError>) -> bool {
        matches!(result, Err(TtsError::EngineUnavailable { detail, .. }) if !detail.contains(SECRET_ACCESS_KEY))
    }

    mod engine_build {
        use super::*;

        #[test]
        fn accepts_dns_label_region_without_base() {
            assert!(build("us-east-1", None).is_ok());
        }

        #[test]
        fn refuses_region_that_is_not_dns_label() {
            assert!(is_unavailable_without_secret(&build(
                "evil.example/x",
                None
            )));
        }

        #[rstest]
        #[case::loopback_without_region("", "http://127.0.0.1:9")]
        #[case::localhost("us-east-1", "http://localhost:9")]
        #[case::https_with_path_prefix("us-east-1", "https://polly.example.com/prefix")]
        fn accepts_base_override(#[case] region: &str, #[case] base: &str) {
            assert!(build(region, Some(base)).is_ok());
        }

        #[rstest]
        #[case::plain_http_to_remote_host("http://polly.example.com")]
        #[case::ftp_scheme("ftp://127.0.0.1")]
        #[case::missing_scheme("polly.example.com")]
        fn refuses_base_gateway_cannot_use(#[case] base: &str) {
            assert!(is_unavailable_without_secret(&build(
                "us-east-1",
                Some(base)
            )));
        }
    }

    mod synthesize {
        use super::*;

        async fn retried_once(server: &MockServer) -> Vec<WireRequest> {
            Mock::given(any())
                .respond_with(ResponseTemplate::new(
                    reqwest::StatusCode::TOO_MANY_REQUESTS,
                ))
                .up_to_n_times(1)
                .mount(server)
                .await;
            Mock::given(any())
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(vec![0_u8; 4]),
                )
                .mount(server)
                .await;
            let engine = PollyEngine::new(
                credentials(Some(&server.uri())),
                &CloudGateways::new().provider(ENGINE_ID_POLLY),
            )
            .unwrap();

            engine
                .synthesize(SynthesisRequest::new(
                    "hello".into(),
                    VoiceId("Joanna".into()),
                    0.0,
                    1.0,
                ))
                .await
                .unwrap();

            let wire: Vec<WireRequest> = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(WireRequest::from)
                .collect();
            assert_eq!(wire.len(), 2);
            wire
        }

        #[tokio::test]
        async fn retry_carries_fresh_signature() {
            let server = MockServer::start().await;

            let wire = retried_once(&server).await;

            assert!(wire[0].header("x-amz-date") < wire[1].header("x-amz-date"));
            assert_ne!(wire[0].sent_signature(), wire[1].sent_signature());
        }

        #[tokio::test]
        async fn every_attempt_signature_verifies() {
            let server = MockServer::start().await;

            let wire = retried_once(&server).await;

            for attempt in &wire {
                assert_eq!(
                    attempt.sent_signature(),
                    attempt.verified_signature(SECRET_ACCESS_KEY, REGION, POLLY_SERVICE)
                );
            }
        }
    }
}
