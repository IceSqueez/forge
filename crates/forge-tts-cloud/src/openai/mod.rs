mod synth;
mod voices;

use async_trait::async_trait;
use forge_speech_types::PcmBuffer;
use forge_speech_types::{EngineId, TtsVoice};
use forge_tts_core::{ENGINE_ID_OPENAI, SynthesisRequest, TtsEngine, TtsError};

use crate::credentials::OpenAiCredentials;
use crate::factory::{CloudEngine, CloudEngineFactory};
use crate::network::{ProviderGateway, ProviderLink};
use crate::policy::{RetryConfig, retry_synthesize};

const DEFAULT_BASE_URL: &str = "https://api.openai.com";

pub struct OpenAiEngine {
    id: EngineId,
    credentials: OpenAiCredentials,
    link: ProviderLink,
    retry_cfg: RetryConfig,
}

impl OpenAiEngine {
    fn new(credentials: OpenAiCredentials, provider: &ProviderGateway) -> Result<Self, TtsError> {
        let id = EngineId(ENGINE_ID_OPENAI.into());
        let base_url = credentials.base_url.as_deref().unwrap_or(DEFAULT_BASE_URL);
        let link = provider
            .link(base_url)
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

pub type OpenAiEngineFactory = CloudEngineFactory<OpenAiEngine>;

impl CloudEngine for OpenAiEngine {
    type Credentials = OpenAiCredentials;

    const ENGINE_ID: &'static str = ENGINE_ID_OPENAI;

    fn connect(
        credentials: Self::Credentials,
        provider: &ProviderGateway,
    ) -> Result<Self, TtsError> {
        Self::new(credentials, provider)
    }
}

#[async_trait]
impl TtsEngine for OpenAiEngine {
    fn engine_id(&self) -> &EngineId {
        &self.id
    }

    async fn list_voices(&self) -> Result<Vec<TtsVoice>, TtsError> {
        Ok(voices::static_voices())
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
                    .map_err(|error| error.into_tts(ENGINE_ID_OPENAI))
            }
        })
        .await
    }

    async fn test_connection(&self) -> Result<(), TtsError> {
        synth::probe_connection(&self.link, self.credentials.api_key.expose())
            .await
            .map_err(|error| error.into_tts(ENGINE_ID_OPENAI))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CloudGateways;
    use crate::network::test_support::API_KEY;
    use forge_types::Secret;
    use rstest::rstest;

    mod engine_build {
        use super::*;

        #[rstest]
        #[case::plain_http_to_remote_host("http://api.example.com")]
        #[case::missing_scheme("api.openai.com")]
        fn refuses_base_gateway_cannot_use(#[case] base: &str) {
            let result = OpenAiEngine::new(
                OpenAiCredentials {
                    api_key: Secret::new(API_KEY),
                    base_url: Some(base.into()),
                },
                &CloudGateways::new().provider(ENGINE_ID_OPENAI),
            );

            assert!(
                matches!(&result, Err(TtsError::EngineUnavailable { detail, .. }) if !detail.contains(API_KEY)),
                "{base}"
            );
        }
    }
}
