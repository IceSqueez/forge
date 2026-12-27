use forge_net::{CallClass, GatewayFailure, Method};
use forge_speech_types::PcmBuffer;
use forge_speech_types::VoiceId;
use forge_tts_core::{SynthesisRequest, xml_escape};
use serde_json::json;

use crate::error::CloudTtsError;
use crate::gateway_failure::{
    Classified, ProviderPolicy, VoiceSignal, classify, failure_detail, probe_failure_detail,
};
use crate::network::ProviderLink;
use crate::polly::SAMPLE_RATE_HZ;
use crate::polly::signer::{PollySigner, SignedCall};

pub(crate) const VOICES_PATH: &str = "/v1/voices";
pub(crate) const INVALID_CREDENTIALS: &str = "invalid credentials";
const SPEECH_PATH: &str = "/v1/speech";
const QUOTA_MARKERS: &[&str] = &["quota", "characters"];

pub(crate) const NEURAL_ENGINE: &str = "neural";
const RATE_MIN_PERCENT: f32 = 20.0;
const RATE_MAX_PERCENT: f32 = 200.0;
const PERCENT_PER_UNIT: f32 = 100.0;

fn speech_body(text: &str, text_type: &str, voice_id: &str) -> String {
    json!({
        "Text": text,
        "TextType": text_type,
        "VoiceId": voice_id,
        "OutputFormat": "pcm",
        "SampleRate": SAMPLE_RATE_HZ.to_string(),
        "Engine": NEURAL_ENGINE
    })
    .to_string()
}

pub(super) fn build_polly_body(req: &SynthesisRequest) -> String {
    if req.pitch_semitones.abs() > f32::EPSILON {
        tracing::debug!(
            pitch_semitones = req.pitch_semitones,
            "Polly neural voices have no pitch control; pitch_semitones ignored"
        );
    }

    let rate_percent = (req.rate_multiplier * PERCENT_PER_UNIT)
        .clamp(RATE_MIN_PERCENT, RATE_MAX_PERCENT)
        .round() as i32;
    if rate_percent == PERCENT_PER_UNIT as i32 {
        return speech_body(&req.text, "text", &req.voice_id.0);
    }
    let text = format!(
        "<speak><prosody rate=\"{rate_percent}%\">{}</prosody></speak>",
        xml_escape(&req.text)
    );
    speech_body(&text, "ssml", &req.voice_id.0)
}

const POLICY: ProviderPolicy = ProviderPolicy {
    quota_markers: QUOTA_MARKERS,
    payment_required_is_quota: false,
    voice_signal: VoiceSignal::BadRequestNamingVoice,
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
        Classified::Auth => CloudTtsError::Unauthorized(INVALID_CREDENTIALS.into()),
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
    signer: &PollySigner,
    req: SynthesisRequest,
) -> Result<PcmBuffer, CloudTtsError> {
    let body = build_polly_body(&req);
    let request = signer.request(
        link,
        SignedCall {
            method: Method::Post,
            path: SPEECH_PATH,
            query: &[],
            json_body: Some(body.into_bytes()),
        },
    )?;
    let response = link
        .send(request)
        .await
        .map_err(|failure| classify_error(&failure, link, &req.voice_id))?;
    Ok(PcmBuffer::from_s16le(response.body(), SAMPLE_RATE_HZ, 1))
}

pub(super) async fn probe_connection(
    link: &ProviderLink,
    signer: &PollySigner,
) -> Result<(), CloudTtsError> {
    let request = signer
        .request(
            link,
            SignedCall {
                method: Method::Get,
                path: VOICES_PATH,
                query: &[],
                json_body: None,
            },
        )?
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
        assert_reveals_nothing, classification_link, failure_labelled, link_to, outcome,
        rate_limited_for, rate_limited_without_hint, serving,
    };
    use crate::polly::signer::test_support::{
        assert_reveals_no_credential, credentials, echo_server, echoing,
    };
    use rstest::rstest;
    use wiremock::matchers::{body_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn plain_req(text: &str) -> SynthesisRequest {
        SynthesisRequest {
            text: text.into(),
            voice_id: VoiceId("Joanna".into()),
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
        }
    }

    fn with_prosody(rate_multiplier: f32, pitch_semitones: f32) -> SynthesisRequest {
        SynthesisRequest {
            rate_multiplier,
            pitch_semitones,
            ..plain_req("x")
        }
    }

    fn body_of(req: &SynthesisRequest) -> serde_json::Value {
        serde_json::from_str(&build_polly_body(req)).unwrap()
    }

    fn raw_pcm_bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn signer() -> PollySigner {
        PollySigner::new(credentials(None))
    }

    mod build_polly_body {
        use super::*;

        #[rstest]
        #[case::neutral_prosody(with_prosody(1.0, 0.0))]
        #[case::pitch_alone_on_pitchless_neural_voice(with_prosody(1.0, 2.0))]
        #[case::rate_rounding_to_one_hundred_percent(with_prosody(1.004, 0.0))]
        fn sends_plain_text(#[case] req: SynthesisRequest) {
            let body = body_of(&req);

            assert_eq!(
                (&body["TextType"], &body["Text"]),
                (&"text".into(), &"x".into())
            );
        }

        #[rstest]
        #[case::faster(with_prosody(1.5, 0.0), "150%")]
        #[case::slower_with_pitch_ignored(with_prosody(0.5, -4.0), "50%")]
        fn wraps_text_in_ssml_rate_prosody(#[case] req: SynthesisRequest, #[case] rate: &str) {
            let body = body_of(&req);

            assert_eq!(
                (&body["TextType"], &body["Text"]),
                (
                    &"ssml".into(),
                    &format!(r#"<speak><prosody rate="{rate}">x</prosody></speak>"#).into()
                )
            );
        }

        #[rstest]
        #[case::below_minimum(0.19, "20%")]
        #[case::at_minimum(0.2, "20%")]
        #[case::one_above_minimum(0.21, "21%")]
        #[case::one_below_maximum(1.99, "199%")]
        #[case::at_maximum(2.0, "200%")]
        #[case::just_above_maximum(2.01, "200%")]
        #[case::far_above_maximum(50.0, "200%")]
        #[case::zero(0.0, "20%")]
        #[case::negative(-1.0, "20%")]
        fn clamps_rate_percentage_to_neural_voice_range(
            #[case] multiplier: f32,
            #[case] percent: &str,
        ) {
            let body = body_of(&with_prosody(multiplier, 0.0));

            assert_eq!(
                body["Text"],
                format!(r#"<speak><prosody rate="{percent}">x</prosody></speak>"#)
            );
        }

        #[test]
        fn escapes_markup_inside_prosody_wrapper() {
            let req = SynthesisRequest {
                rate_multiplier: 1.5,
                ..plain_req("</prosody>")
            };

            assert_eq!(
                body_of(&req)["Text"],
                r#"<speak><prosody rate="150%">&lt;/prosody&gt;</prosody></speak>"#
            );
        }

        #[rstest]
        #[case::plain_text(with_prosody(1.0, 0.0))]
        #[case::ssml(with_prosody(1.8, 0.0))]
        fn requests_neural_engine(#[case] req: SynthesisRequest) {
            assert_eq!(body_of(&req)["Engine"], "neural");
        }
    }

    mod synthesize {
        use super::*;

        #[tokio::test]
        async fn posts_json_body_to_speech_path() {
            let request = plain_req("hello");
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(SPEECH_PATH))
                .and(header("content-type", "application/json"))
                .and(body_string(build_polly_body(&request)))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let result = synthesize(&link_to(&server), &signer(), request).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn reads_reply_as_16khz_mono_little_endian_pcm() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_bytes(raw_pcm_bytes(&[100, -100, 200, -200])),
            )
            .await;

            let pcm = synthesize(&link_to(&server), &signer(), plain_req("hello"))
                .await
                .unwrap();

            assert_eq!(
                (pcm.sample_rate, pcm.channels, pcm.samples),
                (16_000, 1, vec![100, -100, 200, -200])
            );
        }

        #[rstest]
        #[case::unauthorized(401, "denied", None, "Unauthorized".into())]
        #[case::signature_mismatch(403, "SignatureDoesNotMatch", None, "Unauthorized".into())]
        #[case::bad_request_naming_voice(400, "Voice Joanna is not supported", None, "VoiceNotFound".into())]
        #[case::bad_request(400, "malformed request", None, "Rejected".into())]
        #[case::too_many_requests_without_hint(429, "slow down", None, rate_limited_without_hint())]
        #[case::too_many_requests_with_hint(429, "slow down", Some(7), rate_limited_for(7))]
        #[case::quota_marker(429, "quota exceeded", None, "QuotaExceeded".into())]
        #[case::quota_marker_beats_hint(429, "quota reached", Some(7), "QuotaExceeded".into())]
        #[case::characters_marker(429, "monthly characters used up", None, "QuotaExceeded".into())]
        #[case::unavailable_with_hint_naming_quota(503, "quota", Some(2), rate_limited_for(2))]
        #[case::unavailable(503, "unavailable", None, "Http".into())]
        #[case::server_error(500, "internal", None, "Http".into())]
        #[tokio::test]
        async fn maps_failure_status_to_provider_error(
            #[case] status: u16,
            #[case] text: &str,
            #[case] retry_after: Option<u64>,
            #[case] expected: String,
        ) {
            let server = echo_server(echoing(status, text, retry_after)).await;

            let error = synthesize(&link_to(&server), &signer(), plain_req("hello"))
                .await
                .unwrap_err();

            assert_eq!(outcome(&error), expected, "{error}");
        }

        #[rstest]
        #[case::unauthorized(401, "denied")]
        #[case::bad_request(400, "malformed request")]
        #[case::quota(429, "quota exceeded")]
        #[case::server_error(500, "internal")]
        #[tokio::test]
        async fn error_never_reveals_credentials_echoed_in_body(
            #[case] status: u16,
            #[case] text: &str,
        ) {
            let server = echo_server(echoing(status, text, None)).await;

            let error = synthesize(&link_to(&server), &signer(), plain_req("hello"))
                .await
                .unwrap_err();

            for shown in [
                error.to_string(),
                error.into_tts(forge_tts_core::ENGINE_ID_POLLY).to_string(),
            ] {
                assert_reveals_no_credential(&shown, &server).await;
                assert_reveals_nothing(&shown, &server);
            }
        }
    }

    mod probe_connection {
        use super::*;

        #[rstest]
        #[case::ok(200, None, "Ok".into())]
        #[case::unauthorized(401, None, "Unauthorized".into())]
        #[case::forbidden(403, None, "Unauthorized".into())]
        #[case::too_many_requests_without_hint(429, None, rate_limited_without_hint())]
        #[case::too_many_requests_with_hint(429, Some(7), rate_limited_for(7))]
        #[case::server_error_without_body(500, None, "Http(unexpected status 500)".into())]
        #[tokio::test]
        async fn follows_voice_list_status(
            #[case] status: u16,
            #[case] retry_after: Option<u64>,
            #[case] expected: String,
        ) {
            let server = echo_server(echoing(status, "probe reply", retry_after)).await;

            let result = probe_connection(&link_to(&server), &signer()).await;

            let seen = match &result {
                Ok(()) => "Ok".to_owned(),
                Err(CloudTtsError::Http(detail)) => format!("Http({detail})"),
                Err(error) => outcome(error),
            };
            assert_eq!(seen, expected);
        }

        #[tokio::test]
        async fn gets_voice_list_path() {
            let server = echo_server(echoing(200, "probe reply", None)).await;

            probe_connection(&link_to(&server), &signer())
                .await
                .unwrap();

            let requests = server.received_requests().await.unwrap();
            assert_eq!(
                (requests[0].method.as_str(), requests[0].url.path()),
                ("GET", VOICES_PATH)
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
        #[case::payment_required("402", "Rejected")]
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
