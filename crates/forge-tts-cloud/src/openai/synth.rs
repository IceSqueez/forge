use forge_net::{CallClass, GatewayFailure, GatewayRequest, RequestBody};
use forge_speech_types::PcmBuffer;
use forge_speech_types::VoiceId;
use forge_tts_core::SynthesisRequest;
use forge_types::Secret;
use serde_json::json;

use crate::error::CloudTtsError;
use crate::gateway_failure::{
    Classified, ProviderPolicy, VoiceSignal, classify, failure_detail, probe_failure_detail,
};
use crate::network::ProviderLink;

const VALID_VOICES: &[&str] = &["alloy", "echo", "fable", "onyx", "nova", "shimmer"];
const SPEECH_PATH: &str = "/v1/audio/speech";
const MODELS_PATH: &str = "/v1/models";
const INVALID_API_KEY: &str = "invalid API key";
const MIN_SPEED: f32 = 0.25;
const MAX_SPEED: f32 = 4.0;
const SPEECH_MODEL: &str = "tts-1";
const QUOTA_MARKERS: &[&str] = &["insufficient_quota", "billing"];

fn map_voice_id(id: &VoiceId) -> Result<&'static str, CloudTtsError> {
    VALID_VOICES
        .iter()
        .find(|&&v| v == id.0.as_str())
        .copied()
        .ok_or_else(|| CloudTtsError::VoiceNotFound(id.clone()))
}

fn map_speed(rate_multiplier: f32) -> f64 {
    f64::from(rate_multiplier.clamp(MIN_SPEED, MAX_SPEED))
}

const POLICY: ProviderPolicy = ProviderPolicy {
    quota_markers: QUOTA_MARKERS,
    payment_required_is_quota: true,
    voice_signal: VoiceSignal::Unreported,
};

pub(super) fn classify_with(
    failure: &GatewayFailure,
    link: &ProviderLink,
    voice: Option<&VoiceId>,
    detail: fn(&GatewayFailure) -> String,
) -> CloudTtsError {
    match classify(failure, link, POLICY, voice, detail) {
        Classified::Quota(excerpt) => CloudTtsError::QuotaExceeded(excerpt),
        Classified::Throttled(retry_after_secs) => CloudTtsError::RateLimited { retry_after_secs },
        Classified::Auth => CloudTtsError::Unauthorized(INVALID_API_KEY.into()),
        Classified::VoiceMissing(voice) => CloudTtsError::VoiceNotFound(voice),
        Classified::Rejected(detail) => CloudTtsError::Rejected(detail),
        Classified::Transient(detail) => CloudTtsError::Http(detail),
    }
}

fn classify_error(failure: &GatewayFailure, link: &ProviderLink) -> CloudTtsError {
    classify_with(failure, link, None, failure_detail)
}

pub(super) async fn synthesize(
    link: &ProviderLink,
    api_key: &str,
    req: SynthesisRequest,
) -> Result<PcmBuffer, CloudTtsError> {
    let voice = map_voice_id(&req.voice_id)?;
    let speed = map_speed(req.rate_multiplier);

    if req.pitch_semitones.abs() > f32::EPSILON {
        tracing::debug!(
            pitch_semitones = req.pitch_semitones,
            "OpenAI TTS has no pitch control; pitch_semitones ignored"
        );
    }

    let body = RequestBody::json(&json!({
        "model": SPEECH_MODEL,
        "voice": voice,
        "input": req.text.as_str(),
        "response_format": "wav",
        "speed": speed,
    }))
    .map_err(|e| CloudTtsError::Rejected(e.to_string()))?;

    let request = GatewayRequest::post(SPEECH_PATH)
        .bearer(Secret::new(api_key))
        .body(body);
    let response = link
        .send(request)
        .await
        .map_err(|failure| classify_error(&failure, link))?;
    forge_audio::decode_bytes(response.body(), Some("wav"))
        .map_err(|e| CloudTtsError::Decode(e.to_string()))
}

pub(super) async fn probe_connection(
    link: &ProviderLink,
    api_key: &str,
) -> Result<(), CloudTtsError> {
    let request = GatewayRequest::get(MODELS_PATH)
        .bearer(Secret::new(api_key))
        .class(CallClass::Catalog);
    match link.send(request).await {
        Ok(_) => Ok(()),
        Err(failure) => Err(classify_with(&failure, link, None, probe_failure_detail)),
    }
}

#[cfg(test)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "test fixture values are small and bounded"
)]
mod tests {
    use super::*;
    use crate::network::test_support::{
        API_KEY, assert_reveals_nothing, catalog_cap_text, classification_link, failure_labelled,
        key_echo, link_to, outcome, over_catalog_cap, rate_limited_for, rate_limited_without_hint,
        request_count, serving, throttled,
    };
    use rstest::rstest;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn make_wav_bytes(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let block_align = channels * 2;
        let byte_rate = sample_rate * u32::from(block_align);
        let file_len = 36 + data_len;

        let mut buf = Vec::with_capacity(44 + data_len as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&file_len.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        buf.extend_from_slice(&block_align.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_len.to_le_bytes());
        for &s in samples {
            buf.extend_from_slice(&s.to_le_bytes());
        }
        buf
    }

    fn silent_wav(sample_rate: u32, frames: usize) -> Vec<u8> {
        make_wav_bytes(sample_rate, 1, &vec![0i16; frames])
    }

    fn request_for(voice: &str) -> SynthesisRequest {
        SynthesisRequest {
            text: "hello".into(),
            voice_id: VoiceId(voice.into()),
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
        }
    }

    fn status(code: reqwest::StatusCode, body: &str) -> ResponseTemplate {
        ResponseTemplate::new(code).set_body_string(body)
    }

    mod map_speed {
        use super::*;

        #[rstest]
        #[case::neutral(1.0, 1.0)]
        #[case::at_minimum(0.25, 0.25)]
        #[case::below_minimum(0.1, 0.25)]
        #[case::at_maximum(4.0, 4.0)]
        #[case::above_maximum(9.0, 4.0)]
        fn clamps_into_supported_speed_range(#[case] rate: f32, #[case] speed: f64) {
            assert_eq!(map_speed(rate), speed);
        }
    }

    mod synthesize {
        use super::*;

        #[tokio::test]
        async fn sends_bearer_key_to_speech_path() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/audio/speech"))
                .and(header(
                    "authorization",
                    format!("Bearer {API_KEY}").as_str(),
                ))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_bytes(silent_wav(24_000, 1)),
                )
                .mount(&server)
                .await;

            let result = synthesize(&link_to(&server), API_KEY, request_for("alloy")).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn decodes_wav_reply() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_bytes(silent_wav(24_000, 2400)),
            )
            .await;

            let pcm = synthesize(&link_to(&server), API_KEY, request_for("alloy"))
                .await
                .unwrap();

            assert_eq!(
                (pcm.sample_rate, pcm.channels, pcm.samples.len()),
                (24_000, 1, 2400)
            );
        }

        #[tokio::test]
        async fn rejects_unknown_voice_before_any_request() {
            let server = serving(ResponseTemplate::new(reqwest::StatusCode::OK)).await;

            let result = synthesize(&link_to(&server), API_KEY, request_for("unknown-voice")).await;

            assert!(matches!(result, Err(CloudTtsError::VoiceNotFound(_))));
            assert_eq!(request_count(&server).await, 0);
        }

        #[rstest]
        #[case::unauthorized(status(reqwest::StatusCode::UNAUTHORIZED, ""), "Unauthorized".into())]
        #[case::payment_required(status(reqwest::StatusCode::PAYMENT_REQUIRED, ""), "QuotaExceeded".into())]
        #[case::too_many_requests_without_hint(
            status(
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                "Rate limit reached for requests"
            ),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(7), rate_limited_for(7))]
        #[case::insufficient_quota_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, r#"{"code":"insufficient_quota"}"#),
            "QuotaExceeded".into()
        )]
        #[case::billing_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "check your billing details"),
            "QuotaExceeded".into()
        )]
        #[case::unavailable_with_hint_naming_quota(
            status(reqwest::StatusCode::SERVICE_UNAVAILABLE, "insufficient_quota")
                .insert_header("Retry-After", "2"),
            rate_limited_for(2)
        )]
        #[case::unavailable(status(reqwest::StatusCode::SERVICE_UNAVAILABLE, ""), "Http".into())]
        #[case::server_error(status(reqwest::StatusCode::INTERNAL_SERVER_ERROR, ""), "Http".into())]
        #[tokio::test]
        async fn maps_failure_status_to_provider_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: String,
        ) {
            let server = serving(reply).await;

            let error = synthesize(&link_to(&server), API_KEY, request_for("alloy"))
                .await
                .unwrap_err();

            assert_eq!(outcome(&error), expected, "{error}");
        }

        #[rstest]
        #[case::unauthorized(reqwest::StatusCode::UNAUTHORIZED)]
        #[case::payment_required(reqwest::StatusCode::PAYMENT_REQUIRED)]
        #[case::too_many_requests(reqwest::StatusCode::TOO_MANY_REQUESTS)]
        #[case::server_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn error_never_reveals_key_echoed_in_body(#[case] code: reqwest::StatusCode) {
            let server = serving(status(code, &format!("insufficient_quota {}", key_echo()))).await;

            let error = synthesize(&link_to(&server), API_KEY, request_for("alloy"))
                .await
                .unwrap_err();

            assert_reveals_nothing(&error.to_string(), &server);
            assert_reveals_nothing(
                &error.into_tts(forge_tts_core::ENGINE_ID_OPENAI).to_string(),
                &server,
            );
        }
    }

    mod probe_connection {
        use super::*;

        #[rstest]
        #[case::ok(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(b"{}"), "Ok".into())]
        #[case::unauthorized(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED), "Unauthorized".into())]
        #[case::forbidden(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN), "Unauthorized".into())]
        #[case::too_many_requests_without_hint(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(9), rate_limited_for(9))]
        #[case::server_error(ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR), "Http".into())]
        #[tokio::test]
        async fn follows_models_endpoint_status(
            #[case] reply: ResponseTemplate,
            #[case] expected: String,
        ) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/v1/models"))
                .and(header(
                    "authorization",
                    format!("Bearer {API_KEY}").as_str(),
                ))
                .respond_with(reply)
                .mount(&server)
                .await;

            let result = probe_connection(&link_to(&server), API_KEY).await;

            let got = result.as_ref().map_or_else(outcome, |_| "Ok".to_owned());
            assert_eq!(got, expected);
        }

        #[tokio::test]
        async fn reports_status_without_body() {
            let server = serving(status(
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                &format!("boom {API_KEY}"),
            ))
            .await;

            let error = probe_connection(&link_to(&server), API_KEY)
                .await
                .unwrap_err();

            assert!(
                matches!(&error, CloudTtsError::Http(detail) if detail == "unexpected status 500"),
                "{error}"
            );
        }

        #[tokio::test]
        async fn stops_reading_at_catalog_cap() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(over_catalog_cap()),
            )
            .await;

            let error = probe_connection(&link_to(&server), API_KEY)
                .await
                .unwrap_err();

            assert!(
                matches!(&error, CloudTtsError::Rejected(detail) if detail.contains(&catalog_cap_text())),
                "{error}"
            );
        }
    }

    mod classify_with {
        use super::*;

        #[rstest]
        #[case::unauthorized("401", "Unauthorized")]
        #[case::forbidden("403", "Unauthorized")]
        #[case::not_found("404", "Rejected")]
        #[case::too_many_requests("429", "RateLimited(3)")]
        #[case::bad_request("400", "Rejected")]
        #[case::payment_required("402", "QuotaExceeded")]
        #[case::request_timeout("408", "Http")]
        #[case::teapot("418", "Rejected")]
        #[case::server_error("500", "Http")]
        #[case::redirect("302", "Rejected")]
        #[case::budget_exhausted("budget", "RateLimited(0)")]
        #[case::too_large("too-large", "Rejected")]
        #[case::cancelled("cancelled", "Rejected")]
        #[case::address_refused("address", "Rejected")]
        #[case::invalid_request("invalid", "Rejected")]
        fn sorts_bodiless_gateway_failure_by_provider_policy(
            #[case] failure: &str,
            #[case] expected: &str,
        ) {
            let voice = VoiceId("v".into());

            let classified = classify_with(
                &failure_labelled(failure),
                &classification_link(),
                Some(&voice),
                failure_detail,
            );

            assert_eq!(outcome(&classified), expected);
        }
    }
}
