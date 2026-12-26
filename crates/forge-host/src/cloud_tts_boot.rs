use std::sync::Arc;

use forge_storage::{CredentialId, CredentialsRepo};
use forge_tts_cloud::CloudGateways;
use forge_tts_cloud::azure::AzureEngineFactory;
use forge_tts_cloud::credentials::{
    AZURE_CREDENTIAL_ID, ELEVENLABS_CREDENTIAL_ID, OPENAI_CREDENTIAL_ID, POLLY_CREDENTIAL_ID,
};
use forge_tts_cloud::elevenlabs::ElevenLabsEngineFactory;
use forge_tts_cloud::openai::OpenAiEngineFactory;
use forge_tts_cloud::polly::PollyEngineFactory;
use forge_tts_core::{TtsEngineFactory, TtsRegistry};
use serde::de::DeserializeOwned;

pub(crate) async fn register_cloud_engines(
    registry: &mut TtsRegistry,
    creds: &dyn CredentialsRepo,
    gateways: &CloudGateways,
) {
    if let Some(stored) = load_engine_credentials(creds, AZURE_CREDENTIAL_ID, "Azure").await {
        install(
            registry,
            Arc::new(AzureEngineFactory::new(stored, gateways)),
            "Azure",
        );
    }
    if let Some(stored) =
        load_engine_credentials(creds, ELEVENLABS_CREDENTIAL_ID, "ElevenLabs").await
    {
        install(
            registry,
            Arc::new(ElevenLabsEngineFactory::new(stored, gateways)),
            "ElevenLabs",
        );
    }
    if let Some(stored) = load_engine_credentials(creds, OPENAI_CREDENTIAL_ID, "OpenAI").await {
        install(
            registry,
            Arc::new(OpenAiEngineFactory::new(stored, gateways)),
            "OpenAI",
        );
    }
    if let Some(stored) = load_engine_credentials(creds, POLLY_CREDENTIAL_ID, "Polly").await {
        install(
            registry,
            Arc::new(PollyEngineFactory::new(stored, gateways)),
            "Polly",
        );
    }
}

async fn load_engine_credentials<T: DeserializeOwned>(
    creds: &dyn CredentialsRepo,
    id: &str,
    engine: &str,
) -> Option<T> {
    let json = match creds.load(&CredentialId::new(id)).await {
        Ok(json) => json?,
        Err(error) => {
            tracing::warn!(engine, %error, "failed to load cloud TTS credentials");
            return None;
        }
    };
    serde_json::from_str(&json)
        .inspect_err(|error| tracing::warn!(engine, %error, "malformed cloud TTS credentials"))
        .ok()
}

fn install(registry: &mut TtsRegistry, factory: Arc<dyn TtsEngineFactory>, engine: &str) {
    registry.register(factory);
    tracing::info!(engine, "registered cloud TTS engine");
}
