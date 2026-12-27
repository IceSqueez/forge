use forge_net::{CallClass, GatewayFailure, GatewayRequest};
use forge_speech_types::{EngineId, TtsVoice, VoiceGender, VoiceId};
use forge_tts_core::ENGINE_ID_AZURE;
use forge_types::Secret;
use serde::Deserialize;

use crate::azure::SAMPLE_RATE_HZ;
use crate::azure::synth::{SUBSCRIPTION_KEY_HEADER, VOICES_LIST_PATH, classify_with};
use crate::error::CloudTtsError;
use crate::gateway_failure::failure_detail;
use crate::network::ProviderLink;

#[derive(Deserialize)]
struct AzureVoice {
    #[serde(rename = "ShortName")]
    short_name: String,
    #[serde(rename = "DisplayName")]
    display_name: String,
    #[serde(rename = "Locale")]
    locale: String,
    #[serde(rename = "Gender")]
    gender: String,
}

fn gender_from_str(s: &str) -> VoiceGender {
    match s {
        "Female" => VoiceGender::Female,
        "Male" => VoiceGender::Male,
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
    let request = GatewayRequest::get(VOICES_LIST_PATH)
        .api_key(SUBSCRIPTION_KEY_HEADER, Secret::new(api_key))
        .class(CallClass::Catalog);
    let response = link
        .send(request)
        .await
        .map_err(|failure| classify_error(&failure, link))?;

    let raw: Vec<AzureVoice> = response
        .json()
        .map_err(|e| CloudTtsError::Decode(e.to_string()))?;

    let engine_id = EngineId(ENGINE_ID_AZURE.into());
    Ok(raw
        .into_iter()
        .map(|v| TtsVoice {
            id: VoiceId(v.short_name),
            name: v.display_name,
            locale: v.locale,
            gender: gender_from_str(&v.gender),
            engine_id: engine_id.clone(),
            is_neural: true,
            sample_rate_hint: SAMPLE_RATE_HZ,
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
            let body = serde_json::json!([
                {"ShortName": "en-US-AriaNeural", "DisplayName": "Aria", "Locale": "en-US", "Gender": "Female"},
                {"ShortName": "uk-UA-OstapNeural", "DisplayName": "Ostap", "Locale": "uk-UA", "Gender": "Male"},
                {"ShortName": "xx-XX-OtherNeural", "DisplayName": "Other", "Locale": "xx-XX", "Gender": "Unknown"}
            ]);
            Mock::given(method("GET"))
                .and(path("/cognitiveservices/voices/list"))
                .and(header("Ocp-Apim-Subscription-Key", API_KEY))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(&body))
                .mount(&server)
                .await;

            let voices = fetch_voices(&link_to(&server), API_KEY).await.unwrap();

            assert_eq!(
                projected(voices),
                vec![
                    (
                        "en-US-AriaNeural".into(),
                        "Aria".into(),
                        "en-US".into(),
                        VoiceGender::Female,
                        true,
                        24_000
                    ),
                    (
                        "uk-UA-OstapNeural".into(),
                        "Ostap".into(),
                        "uk-UA".into(),
                        VoiceGender::Male,
                        true,
                        24_000
                    ),
                    (
                        "xx-XX-OtherNeural".into(),
                        "Other".into(),
                        "xx-XX".into(),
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
        #[case::malformed_json(status(reqwest::StatusCode::OK, r#"[{"#), "Decode".into())]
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
