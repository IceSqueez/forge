use std::collections::HashMap;

use forge_net::{CallClass, GatewayFailure, GatewayRequest};
use forge_speech_types::{EngineId, TtsVoice, VoiceGender, VoiceId};
use forge_tts_core::ENGINE_ID_ELEVENLABS;
use forge_types::Secret;
use serde::Deserialize;

use crate::elevenlabs::SAMPLE_RATE_HZ;
use crate::elevenlabs::synth::{API_KEY_HEADER, classify_with};
use crate::error::CloudTtsError;
use crate::gateway_failure::failure_detail;
use crate::network::ProviderLink;

pub(super) const VOICES_PATH: &str = "/v1/voices";

#[derive(Deserialize)]
struct VoiceList {
    voices: Vec<VoiceEntry>,
}

#[derive(Deserialize)]
struct VoiceEntry {
    voice_id: String,
    name: String,
    #[serde(default)]
    labels: HashMap<String, String>,
}

fn gender_from_labels(labels: &HashMap<String, String>) -> VoiceGender {
    match labels.get("gender").map(String::as_str) {
        Some("female") => VoiceGender::Female,
        Some("male") => VoiceGender::Male,
        _ => VoiceGender::Neutral,
    }
}

fn classify_error(failure: &GatewayFailure, link: &ProviderLink) -> CloudTtsError {
    classify_with(failure, link, None, failure_detail)
}

pub(super) async fn fetch_voices(
    link: &ProviderLink,
    api_key: &str,
) -> Result<Vec<TtsVoice>, CloudTtsError> {
    let request = GatewayRequest::get(VOICES_PATH)
        .api_key(API_KEY_HEADER, Secret::new(api_key))
        .class(CallClass::Catalog);
    let response = link
        .send(request)
        .await
        .map_err(|failure| classify_error(&failure, link))?;

    let list: VoiceList = response
        .json()
        .map_err(|e| CloudTtsError::Decode(e.to_string()))?;

    let engine_id = EngineId(ENGINE_ID_ELEVENLABS.into());
    Ok(list
        .voices
        .into_iter()
        .map(|v| {
            let locale = v.labels.get("language").cloned().unwrap_or_default();
            let gender = gender_from_labels(&v.labels);
            TtsVoice {
                id: VoiceId(v.voice_id),
                name: v.name,
                locale,
                gender,
                engine_id: engine_id.clone(),
                is_neural: true,
                sample_rate_hint: SAMPLE_RATE_HZ,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::test_support::{
        API_KEY, assert_reveals_nothing, catalog_cap_text, key_echo, link_to, outcome,
        over_catalog_cap, rate_limited_for, rate_limited_without_hint, serving, throttled,
    };
    use rstest::rstest;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn status(code: reqwest::StatusCode, body: &str) -> ResponseTemplate {
        ResponseTemplate::new(code).set_body_string(body)
    }

    type Projected = (String, String, String, VoiceGender, bool, u32);

    fn projected(voices: Vec<TtsVoice>) -> Vec<Projected> {
        voices
            .into_iter()
            .map(|v| {
                (
                    v.id.0,
                    v.name,
                    v.locale,
                    v.gender,
                    v.is_neural,
                    v.sample_rate_hint,
                )
            })
            .collect()
    }

    mod fetch_voices {
        use super::*;

        #[tokio::test]
        async fn maps_each_entry_to_neural_tts_voice() {
            let server = MockServer::start().await;
            let body = serde_json::json!({
                "voices": [
                    {"voice_id": "abc123", "name": "Rachel", "labels": {"gender": "female", "language": "en"}},
                    {"voice_id": "def456", "name": "Adam", "labels": {"gender": "male", "language": "en"}},
                    {"voice_id": "ghi789", "name": "Custom Voice", "labels": {}}
                ]
            });
            Mock::given(method("GET"))
                .and(path("/v1/voices"))
                .and(header("xi-api-key", API_KEY))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(&body))
                .mount(&server)
                .await;

            let voices = fetch_voices(&link_to(&server), API_KEY).await.unwrap();

            assert_eq!(
                projected(voices),
                vec![
                    (
                        "abc123".into(),
                        "Rachel".into(),
                        "en".into(),
                        VoiceGender::Female,
                        true,
                        24_000
                    ),
                    (
                        "def456".into(),
                        "Adam".into(),
                        "en".into(),
                        VoiceGender::Male,
                        true,
                        24_000
                    ),
                    (
                        "ghi789".into(),
                        "Custom Voice".into(),
                        String::new(),
                        VoiceGender::Neutral,
                        true,
                        24_000
                    ),
                ]
            );
        }

        #[rstest]
        #[case::unauthorized(status(reqwest::StatusCode::UNAUTHORIZED, ""), "Unauthorized".into())]
        #[case::forbidden(status(reqwest::StatusCode::FORBIDDEN, ""), "Unauthorized".into())]
        #[case::too_many_requests_without_hint(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, ""),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(4), rate_limited_for(4))]
        #[case::server_error(status(reqwest::StatusCode::INTERNAL_SERVER_ERROR, ""), "Http".into())]
        #[case::malformed_json(status(reqwest::StatusCode::OK, r#"{"voices":"#), "Decode".into())]
        #[tokio::test]
        async fn maps_failure_to_provider_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: String,
        ) {
            let server = serving(reply).await;

            let error = fetch_voices(&link_to(&server), API_KEY).await.unwrap_err();

            assert_eq!(outcome(&error), expected, "{error}");
        }

        #[tokio::test]
        async fn stops_reading_at_catalog_cap() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(over_catalog_cap()),
            )
            .await;

            let error = fetch_voices(&link_to(&server), API_KEY).await.unwrap_err();

            assert!(
                matches!(&error, CloudTtsError::Rejected(detail) if detail.contains(&catalog_cap_text())),
                "{error}"
            );
        }

        #[rstest]
        #[case::unauthorized(reqwest::StatusCode::UNAUTHORIZED)]
        #[case::forbidden(reqwest::StatusCode::FORBIDDEN)]
        #[case::server_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn error_never_reveals_key_echoed_in_body(#[case] code: reqwest::StatusCode) {
            let server = serving(status(code, &key_echo())).await;

            let error = fetch_voices(&link_to(&server), API_KEY).await.unwrap_err();

            assert_reveals_nothing(&error.to_string(), &server);
        }
    }
}
