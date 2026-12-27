mod synth;
mod voices;

use async_trait::async_trait;
use forge_speech_types::PcmBuffer;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{ENGINE_ID_AZURE, SynthesisRequest, TtsEngine, TtsError};

use crate::credentials::AzureCredentials;
use crate::factory::{CloudEngine, CloudEngineFactory};
use crate::network::{ProviderGateway, ProviderLink, is_dns_label};
use crate::policy::{RetryConfig, retry_synthesize};

pub(crate) const SAMPLE_RATE_HZ: u32 = 24_000;
const INVALID_REGION: &str = "Azure region must be a single region name such as eastus";

pub struct AzureEngine {
    id: EngineId,
    credentials: AzureCredentials,
    link: ProviderLink,
    retry_cfg: RetryConfig,
}

fn resolved_base_url(creds: &AzureCredentials) -> String {
    creds
        .base_url
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://{}.tts.speech.microsoft.com", creds.region))
}

impl AzureEngine {
    fn new(credentials: AzureCredentials, provider: &ProviderGateway) -> Result<Self, TtsError> {
        let id = EngineId(ENGINE_ID_AZURE.into());
        if credentials.base_url.is_none() && !is_dns_label(&credentials.region) {
            return Err(TtsError::EngineUnavailable {
                id,
                detail: INVALID_REGION.into(),
            });
        }
        let link = provider
            .link(&resolved_base_url(&credentials))
            .map_err(|e| TtsError::EngineUnavailable {
                id: id.clone(),
                detail: e.to_string(),
            })?;
        Ok(Self {
            id,
            credentials,
            retry_cfg: link.retry_config(),
            link,
        })
    }
}

pub type AzureEngineFactory = CloudEngineFactory<AzureEngine>;

impl CloudEngine for AzureEngine {
    type Credentials = AzureCredentials;

    const ENGINE_ID: &'static str = ENGINE_ID_AZURE;

    fn connect(
        credentials: Self::Credentials,
        provider: &ProviderGateway,
    ) -> Result<Self, TtsError> {
        Self::new(credentials, provider)
    }
}

#[async_trait]
impl TtsEngine for AzureEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }

    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        voices::fetch_voices(&self.link, self.credentials.api_key.expose())
            .await
            .map_err(|error| error.into_tts(ENGINE_ID_AZURE))
    }

    async fn synthesize(&self, request: SynthesisRequest) -> Result<PcmBuffer, TtsError> {
        let link = self.link.clone();
        let api_key = self.credentials.api_key.clone();
        let cfg = self.retry_cfg.clone();

        retry_synthesize(self.id.clone(), cfg, move || {
            let link = link.clone();
            let api_key = api_key.clone();
            let req = request.clone();
            async move {
                synth::synthesize(&link, api_key.expose(), req)
                    .await
                    .map_err(|error| error.into_tts(ENGINE_ID_AZURE))
            }
        })
        .await
    }

    async fn test_connection(&self) -> Result<(), TtsError> {
        synth::probe_connection(&self.link, self.credentials.api_key.expose())
            .await
            .map_err(|error| error.into_tts(ENGINE_ID_AZURE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CloudGateways;
    use crate::network::test_support::API_KEY;
    use forge_types::Secret;
    use rstest::rstest;

    fn credentials(region: &str, base_url: Option<&str>) -> AzureCredentials {
        AzureCredentials {
            api_key: Secret::new(API_KEY),
            region: region.into(),
            base_url: base_url.map(str::to_owned),
        }
    }

    fn build(region: &str, base_url: Option<&str>) -> Result<AzureEngine, TtsError> {
        AzureEngine::new(
            credentials(region, base_url),
            &CloudGateways::new().provider(ENGINE_ID_AZURE),
        )
    }

    fn is_unavailable_without_key(result: &Result<AzureEngine, TtsError>) -> bool {
        matches!(result, Err(TtsError::EngineUnavailable { detail, .. }) if !detail.contains(API_KEY))
    }

    mod engine_build {
        use super::*;

        #[test]
        fn accepts_dns_label_region_without_base() {
            assert!(build("eastus", None).is_ok());
        }

        #[test]
        fn refuses_region_that_is_not_dns_label() {
            assert!(is_unavailable_without_key(&build("evil.example/", None)));
        }

        #[test]
        fn skips_region_check_when_base_overrides_endpoint() {
            assert!(build("", Some("http://127.0.0.1:9")).is_ok());
        }

        #[rstest]
        #[case::plain_http_to_remote_host("http://speech.example.com")]
        #[case::missing_scheme("speech.example.com")]
        fn refuses_base_gateway_cannot_use(#[case] base: &str) {
            assert!(is_unavailable_without_key(&build("eastus", Some(base))));
        }
    }
}
