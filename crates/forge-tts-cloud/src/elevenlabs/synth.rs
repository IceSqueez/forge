use forge_net::{CallClass, GatewayFailure, GatewayRequest, RequestBody};
use forge_speech_types::PcmBuffer;
use forge_speech_types::VoiceId;
use forge_tts_core::SynthesisRequest;
use forge_types::Secret;
use serde_json::json;

use crate::elevenlabs::SAMPLE_RATE_HZ;
use crate::elevenlabs::voices::VOICES_PATH;
use crate::error::CloudTtsError;
use crate::gateway_failure::{
    Classified, ProviderPolicy, VoiceSignal, classify, failure_detail, probe_failure_detail,
};
use crate::network::{ProviderLink, is_plain_path_segment};

pub(crate) const API_KEY_HEADER: &str = "xi-api-key";
const SPEECH_MODEL: &str = "eleven_multilingual_v2";
const VOICE_STABILITY: f32 = 0.5;
const VOICE_SIMILARITY_BOOST: f32 = 0.75;
pub(crate) const INVALID_API_KEY: &str = "invalid API key";
const SPEECH_PATH: &str = "/v1/text-to-speech";
const OUTPUT_FORMAT_QUERY: &str = "output_format";
const QUOTA_MARKERS: &[&str] = &["quota", "characters"];

const POLICY: ProviderPolicy = ProviderPolicy {
    quota_markers: QUOTA_MARKERS,
    payment_required_is_quota: true,
    voice_signal: VoiceSignal::NotFoundStatus,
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

fn classify_error(
    failure: &GatewayFailure,
    link: &ProviderLink,
    voice_id: &VoiceId,
) -> CloudTtsError {
    classify_with(failure, link, Some(voice_id), failure_detail)
}

pub(super) async fn synthesize(
    link: &ProviderLink,
    api_key: &str,
    req: SynthesisRequest,
) -> Result<PcmBuffer, CloudTtsError> {
    if !is_plain_path_segment(&req.voice_id.0) {
        return Err(CloudTtsError::VoiceNotFound(req.voice_id));
    }
    if req.rate_multiplier != 1.0 {
        tracing::debug!(
            rate_multiplier = req.rate_multiplier,
            "ElevenLabs has no rate control; rate_multiplier ignored"
        );
    }
    if req.pitch_semitones.abs() > f32::EPSILON {
        tracing::debug!(
            pitch_semitones = req.pitch_semitones,
            "ElevenLabs has no pitch control; pitch_semitones ignored"
        );
    }

    let body = RequestBody::json(&json!({
        "text": req.text.as_str(),
        "model_id": SPEECH_MODEL,
        "voice_settings": {
            "stability": VOICE_STABILITY,
            "similarity_boost": VOICE_SIMILARITY_BOOST
        }
    }))
    .map_err(|e| CloudTtsError::Rejected(e.to_string()))?;

    let request = GatewayRequest::post(format!("{SPEECH_PATH}/{}", req.voice_id.0))
        .query(OUTPUT_FORMAT_QUERY, format!("pcm_{SAMPLE_RATE_HZ}"))
        .api_key(API_KEY_HEADER, Secret::new(api_key))
        .body(body);
    let response = link
        .send(request)
        .await
        .map_err(|failure| classify_error(&failure, link, &req.voice_id))?;

    Ok(PcmBuffer::from_s16le(response.body(), SAMPLE_RATE_HZ, 1))
}

pub(super) async fn probe_connection(
    link: &ProviderLink,
    api_key: &str,
) -> Result<(), CloudTtsError> {
    let request = GatewayRequest::get(VOICES_PATH)
        .api_key(API_KEY_HEADER, Secret::new(api_key))
        .class(CallClass::Catalog);
    match link.send(request).await {
        Ok(_) => Ok(()),
        Err(failure) => Err(classify_with(&failure, link, None, probe_failure_detail)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::test_support::{
        API_KEY, assert_reveals_nothing, catalog_cap_text, classification_link, failure_labelled,
        key_echo, link_to, outcome, over_catalog_cap, rate_limited_for, rate_limited_without_hint,
        request_count, serving, throttled,
    };
    use rstest::rstest;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn request_for(voice: &str) -> SynthesisRequest {
        SynthesisRequest {
            text: "hello".into(),
            voice_id: VoiceId(voice.into()),
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
        }
    }

    fn raw_pcm_bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn status(code: reqwest::StatusCode, body: &str) -> ResponseTemplate {
        ResponseTemplate::new(code).set_body_string(body)
    }

    mod synthesize {
        use super::*;

        #[tokio::test]
        async fn requests_pcm_from_voice_path_with_key_header() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/v1/text-to-speech/voice-123"))
                .and(query_param("output_format", "pcm_24000"))
                .and(header("xi-api-key", API_KEY))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let result = synthesize(&link_to(&server), API_KEY, request_for("voice-123")).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn reads_reply_as_24khz_mono_pcm() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_bytes(raw_pcm_bytes(&[100, -100, 200, -200])),
            )
            .await;

            let pcm = synthesize(&link_to(&server), API_KEY, request_for("voice-123"))
                .await
                .unwrap();

            assert_eq!(
                (pcm.sample_rate, pcm.channels, pcm.samples),
                (24_000, 1, vec![100, -100, 200, -200])
            );
        }

        #[tokio::test]
        async fn path_unsafe_voice_is_voice_not_found_without_request() {
            let server = serving(ResponseTemplate::new(reqwest::StatusCode::OK)).await;

            let result = synthesize(&link_to(&server), API_KEY, request_for("../../v1/user")).await;

            assert!(
                matches!(result, Err(CloudTtsError::VoiceNotFound(_))),
                "{result:?}"
            );
            assert_eq!(request_count(&server).await, 0);
        }

        #[rstest]
        #[case::unauthorized(status(reqwest::StatusCode::UNAUTHORIZED, ""), "Unauthorized".into())]
        #[case::forbidden(status(reqwest::StatusCode::FORBIDDEN, ""), "Unauthorized".into())]
        #[case::payment_required(status(reqwest::StatusCode::PAYMENT_REQUIRED, ""), "QuotaExceeded".into())]
        #[case::not_found(status(reqwest::StatusCode::NOT_FOUND, ""), "VoiceNotFound".into())]
        #[case::too_many_requests_without_hint(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "too_many_concurrent_requests"),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(7), rate_limited_for(7))]
        #[case::quota_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, r#"{"status":"quota_exceeded"}"#),
            "QuotaExceeded".into()
        )]
        #[case::characters_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "not enough characters left"),
            "QuotaExceeded".into()
        )]
        #[case::unavailable_with_hint_naming_quota(
            status(reqwest::StatusCode::SERVICE_UNAVAILABLE, "quota").insert_header("Retry-After", "2"),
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

            let error = synthesize(&link_to(&server), API_KEY, request_for("voice-123"))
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
            let server = serving(status(code, &format!("quota {}", key_echo()))).await;

            let error = synthesize(&link_to(&server), API_KEY, request_for("voice-123"))
                .await
                .unwrap_err();

            assert_reveals_nothing(&error.to_string(), &server);
            assert_reveals_nothing(
                &error
                    .into_tts(forge_tts_core::ENGINE_ID_ELEVENLABS)
                    .to_string(),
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
        async fn follows_voice_catalog_status(
            #[case] reply: ResponseTemplate,
            #[case] expected: String,
        ) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/v1/voices"))
                .and(header("xi-api-key", API_KEY))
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
        #[case::not_found("404", "VoiceNotFound")]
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
