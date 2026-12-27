use forge_net::{CallClass, GatewayFailure, GatewayRequest, RequestBody};
use forge_speech_types::PcmBuffer;
use forge_speech_types::VoiceId;
use forge_tts_core::{SynthesisRequest, pitch_ratio_from_semitones, xml_escape};
use forge_types::Secret;

use crate::azure::SAMPLE_RATE_HZ;
use crate::error::CloudTtsError;
use crate::gateway_failure::{
    Classified, ProviderPolicy, VoiceSignal, classify, failure_detail, probe_failure_detail,
};
use crate::network::ProviderLink;

pub(crate) const SUBSCRIPTION_KEY_HEADER: &str = "Ocp-Apim-Subscription-Key";
pub(crate) const VOICES_LIST_PATH: &str = "/cognitiveservices/voices/list";
pub(crate) const INVALID_API_KEY: &str = "invalid API key";
const QUOTA_MARKERS: &[&str] = &["quota", "characters"];
const FALLBACK_LOCALE: &str = "en-US";
const LOCALE_PARTS: usize = 2;
const SYNTHESIS_PATH: &str = "/cognitiveservices/v1";
const SSML_CONTENT_TYPE: &str = "application/ssml+xml";
const OUTPUT_FORMAT_HEADER: &str = "X-Microsoft-OutputFormat";
const OUTPUT_FORMAT: &str = "raw-24khz-16bit-mono-pcm";

fn format_signed_percent(val: i32) -> String {
    if val >= 0 {
        format!("+{val}%")
    } else {
        format!("{val}%")
    }
}

fn build_ssml(req: &SynthesisRequest) -> String {
    let escaped = xml_escape(&req.text);

    let rate_pct = ((req.rate_multiplier - 1.0) * 100.0).clamp(-50.0, 200.0);
    let pitch_pct =
        ((pitch_ratio_from_semitones(req.pitch_semitones) - 1.0) * 100.0).clamp(-50.0, 50.0);
    let rate_rounded = rate_pct.round() as i32;
    let pitch_rounded = pitch_pct.round() as i32;

    let inner = if rate_rounded == 0 && pitch_rounded == 0 {
        escaped
    } else {
        let mut attrs = String::new();
        if rate_rounded != 0 {
            attrs.push_str(&format!(
                " rate=\"{}\"",
                format_signed_percent(rate_rounded)
            ));
        }
        if pitch_rounded != 0 {
            attrs.push_str(&format!(
                " pitch=\"{}\"",
                format_signed_percent(pitch_rounded)
            ));
        }
        format!("<prosody{attrs}>{escaped}</prosody>")
    };

    speak_document(&req.voice_id.0, &inner)
}

fn speak_document(voice_id: &str, inner: &str) -> String {
    format!(
        r#"<speak version="1.0" xml:lang="{}"><voice name="{}">{inner}</voice></speak>"#,
        xml_escape(voice_locale(voice_id)),
        xml_escape(voice_id)
    )
}

fn voice_locale(voice_id: &str) -> &str {
    let mut parts = voice_id.splitn(LOCALE_PARTS + 1, '-');
    let language = parts.next().unwrap_or_default();
    let region = parts.next().unwrap_or_default();
    if parts.next().is_some() && !language.is_empty() && !region.is_empty() {
        &voice_id[..language.len() + 1 + region.len()]
    } else {
        FALLBACK_LOCALE
    }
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
    let request = GatewayRequest::post(SYNTHESIS_PATH)
        .api_key(SUBSCRIPTION_KEY_HEADER, Secret::new(api_key))
        .header(OUTPUT_FORMAT_HEADER, OUTPUT_FORMAT)
        .body(RequestBody::raw(SSML_CONTENT_TYPE, build_ssml(&req)));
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
    let request = GatewayRequest::get(VOICES_LIST_PATH)
        .api_key(SUBSCRIPTION_KEY_HEADER, Secret::new(api_key))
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
        serving, throttled,
    };
    use rstest::rstest;
    use wiremock::matchers::{body_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn plain_req(text: &str) -> SynthesisRequest {
        SynthesisRequest {
            text: text.into(),
            voice_id: VoiceId("en-US-AriaNeural".into()),
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
        }
    }

    fn for_voice(voice: &str) -> SynthesisRequest {
        SynthesisRequest {
            voice_id: VoiceId(voice.into()),
            ..plain_req("x")
        }
    }

    fn raw_pcm_bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn status(code: reqwest::StatusCode, body: &str) -> ResponseTemplate {
        ResponseTemplate::new(code).set_body_string(body)
    }

    mod build_ssml {
        use super::*;

        #[test]
        fn wraps_plain_text_in_voice_element() {
            assert_eq!(
                build_ssml(&plain_req("hello")),
                r#"<speak version="1.0" xml:lang="en-US"><voice name="en-US-AriaNeural">hello</voice></speak>"#
            );
        }

        #[test]
        fn wraps_text_in_prosody_rate_when_rate_differs() {
            let req = SynthesisRequest {
                rate_multiplier: 1.5,
                ..plain_req("hello")
            };

            assert!(build_ssml(&req).contains(r#"<prosody rate="+50%">hello</prosody>"#));
        }

        #[rstest]
        #[case::text(
            plain_req("<b>"),
            r#"<voice name="en-US-AriaNeural">&lt;b&gt;</voice>"#
        )]
        #[case::voice_name(
            for_voice(r#"en-US-AriaNeural"><audio src="x"#),
            r#"<voice name="en-US-AriaNeural&quot;&gt;&lt;audio src=&quot;x">x</voice>"#
        )]
        fn escapes_markup_in_caller_value(#[case] req: SynthesisRequest, #[case] voice: &str) {
            assert!(build_ssml(&req).contains(voice), "{}", build_ssml(&req));
        }

        #[rstest]
        #[case::two_part_voice("en-US-AriaNeural", "en-US")]
        #[case::ukrainian_voice("uk-UA-OstapNeural", "uk-UA")]
        #[case::regional_variant_voice("zh-CN-liaoning-XiaobeiNeural", "zh-CN")]
        #[case::styled_voice("de-DE-Seraphina:DragonHDLatestNeural", "de-DE")]
        fn takes_language_from_voice_locale(#[case] voice: &str, #[case] lang: &str) {
            let expected = format!(r#"<speak version="1.0" xml:lang="{lang}">"#);

            assert!(build_ssml(&for_voice(voice)).starts_with(&expected));
        }

        #[rstest]
        #[case::bare_name("Aria")]
        #[case::locale_without_name("en-US")]
        #[case::missing_language("-US-Aria")]
        #[case::missing_region("en--Aria")]
        #[case::empty("")]
        fn falls_back_to_en_us_without_voice_locale(#[case] voice: &str) {
            assert!(
                build_ssml(&for_voice(voice))
                    .starts_with(r#"<speak version="1.0" xml:lang="en-US">"#)
            );
        }
    }

    mod synthesize {
        use super::*;

        #[tokio::test]
        async fn posts_ssml_with_required_headers() {
            let request = plain_req("hello");
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/cognitiveservices/v1"))
                .and(header("Ocp-Apim-Subscription-Key", API_KEY))
                .and(header(
                    "X-Microsoft-OutputFormat",
                    "raw-24khz-16bit-mono-pcm",
                ))
                .and(header("content-type", "application/ssml+xml"))
                .and(body_string(build_ssml(&request)))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;

            let result = synthesize(&link_to(&server), API_KEY, request).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn reads_reply_as_24khz_mono_pcm() {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_bytes(raw_pcm_bytes(&[100, -100, 200, -200])),
            )
            .await;

            let pcm = synthesize(&link_to(&server), API_KEY, plain_req("hello"))
                .await
                .unwrap();

            assert_eq!(
                (pcm.sample_rate, pcm.channels, pcm.samples),
                (24_000, 1, vec![100, -100, 200, -200])
            );
        }

        #[rstest]
        #[case::unauthorized(status(reqwest::StatusCode::UNAUTHORIZED, ""), "Unauthorized".into())]
        #[case::forbidden(status(reqwest::StatusCode::FORBIDDEN, ""), "Unauthorized".into())]
        #[case::bad_request_naming_voice(
            status(reqwest::StatusCode::BAD_REQUEST, "Unsupported Voice name"),
            "VoiceNotFound".into()
        )]
        #[case::bad_request(status(reqwest::StatusCode::BAD_REQUEST, "malformed"), "Rejected".into())]
        #[case::too_many_requests_without_hint(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "slow down"),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(7), rate_limited_for(7))]
        #[case::quota_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "quota exceeded"),
            "QuotaExceeded".into()
        )]
        #[case::characters_marker(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS, "monthly characters used up"),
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

            let error = synthesize(&link_to(&server), API_KEY, plain_req("hello"))
                .await
                .unwrap_err();

            assert_eq!(outcome(&error), expected, "{error}");
        }

        #[rstest]
        #[case::unauthorized(reqwest::StatusCode::UNAUTHORIZED)]
        #[case::bad_request(reqwest::StatusCode::BAD_REQUEST)]
        #[case::too_many_requests(reqwest::StatusCode::TOO_MANY_REQUESTS)]
        #[case::server_error(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        #[tokio::test]
        async fn error_never_reveals_key_echoed_in_body(#[case] code: reqwest::StatusCode) {
            let server = serving(status(code, &format!("quota {}", key_echo()))).await;

            let error = synthesize(&link_to(&server), API_KEY, plain_req("hello"))
                .await
                .unwrap_err();

            assert_reveals_nothing(&error.to_string(), &server);
            assert_reveals_nothing(
                &error.into_tts(forge_tts_core::ENGINE_ID_AZURE).to_string(),
                &server,
            );
        }
    }

    mod probe_connection {
        use super::*;

        #[rstest]
        #[case::ok(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_bytes(b"[]"), "Ok".into())]
        #[case::unauthorized(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED), "Unauthorized".into())]
        #[case::forbidden(ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN), "Unauthorized".into())]
        #[case::too_many_requests_without_hint(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS),
            rate_limited_without_hint()
        )]
        #[case::too_many_requests_with_hint(throttled(9), rate_limited_for(9))]
        #[case::server_error(ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR), "Http".into())]
        #[tokio::test]
        async fn follows_voice_list_status(
            #[case] reply: ResponseTemplate,
            #[case] expected: String,
        ) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/cognitiveservices/voices/list"))
                .and(header("Ocp-Apim-Subscription-Key", API_KEY))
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
