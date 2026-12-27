use std::marker::PhantomData;

use forge_speech_types::EngineId;
use forge_tts_core::{EngineClass, TtsEngine, TtsEngineFactory, TtsError};

use crate::network::{CloudGateways, ProviderGateway};

pub trait CloudEngine: TtsEngine + Sized + 'static {
    type Credentials: Clone + Send + Sync + 'static;

    const ENGINE_ID: &'static str;

    fn connect(
        credentials: Self::Credentials,
        provider: &ProviderGateway,
    ) -> Result<Self, TtsError>;
}

pub struct CloudEngineFactory<E: CloudEngine> {
    credentials: E::Credentials,
    provider: ProviderGateway,
    engine: PhantomData<fn() -> E>,
}

impl<E: CloudEngine> CloudEngineFactory<E> {
    pub fn new(credentials: E::Credentials, gateways: &CloudGateways) -> Self {
        Self {
            credentials,
            provider: gateways.provider(E::ENGINE_ID),
            engine: PhantomData,
        }
    }
}

impl<E: CloudEngine> TtsEngineFactory for CloudEngineFactory<E> {
    fn engine_id(&self) -> EngineId {
        EngineId(E::ENGINE_ID.into())
    }

    fn class(&self) -> EngineClass {
        EngineClass::Cloud
    }

    fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
        Ok(Box::new(E::connect(
            self.credentials.clone(),
            &self.provider,
        )?))
    }
}

#[cfg(test)]
mod tests {
    use forge_speech_types::VoiceId;
    use forge_tts_core::SynthesisRequest;
    use forge_types::Secret;
    use rstest::rstest;
    use wiremock::{MockServer, ResponseTemplate};

    use super::*;
    use crate::credentials::ElevenLabsCredentials;
    use crate::elevenlabs::ElevenLabsEngineFactory;
    use crate::network::test_support::{
        API_KEY, OTHER_API_KEY, PAST_WAIT_THRESHOLD_SECS, is_the_provider_cool_down, request_count,
        serving, throttled,
    };

    fn factory_at(
        api_key: &str,
        server: &MockServer,
        gateways: &CloudGateways,
    ) -> ElevenLabsEngineFactory {
        ElevenLabsEngineFactory::new(
            ElevenLabsCredentials {
                api_key: Secret::new(api_key),
                base_url: Some(server.uri()),
            },
            gateways,
        )
    }

    fn request() -> SynthesisRequest {
        SynthesisRequest::new("hello".into(), VoiceId("voice-123".into()), 0.0, 1.0)
    }

    #[derive(Clone, Copy)]
    enum Call {
        Synthesize,
        ListVoices,
        TestConnection,
    }

    async fn run(engine: &dyn TtsEngine, call: Call) -> Result<(), TtsError> {
        match call {
            Call::Synthesize => engine.synthesize(request()).await.map(|_| ()),
            Call::ListVoices => engine.list_voices().await.map(|_| ()),
            Call::TestConnection => engine.test_connection().await,
        }
    }

    mod create {
        use super::*;

        #[rstest]
        #[case::synthesize(Call::Synthesize)]
        #[case::list_voices(Call::ListVoices)]
        #[case::test_connection(Call::TestConnection)]
        #[tokio::test]
        async fn re_registered_factory_inherits_provider_cool_down(#[case] call: Call) {
            let throttling = serving(throttled(PAST_WAIT_THRESHOLD_SECS)).await;
            let healthy = serving(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
            let gateways = CloudGateways::new();
            let first = factory_at(API_KEY, &throttling, &gateways)
                .create()
                .unwrap();
            assert!(first.synthesize(request()).await.is_err());
            let re_registered = factory_at(OTHER_API_KEY, &healthy, &gateways.clone());

            let result = run(re_registered.create().unwrap().as_ref(), call).await;

            assert!(
                matches!(
                    result,
                    Err(TtsError::RateLimited { retry_after_secs }) if is_the_provider_cool_down(retry_after_secs)
                ),
                "{result:?}"
            );
            assert_eq!(request_count(&healthy).await, 0);
        }
    }
}
