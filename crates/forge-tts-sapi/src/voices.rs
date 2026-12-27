use forge_speech_types::{EngineId, TtsVoice, VoiceGender, VoiceId};

use crate::synth::SAMPLE_RATE_HZ;

const UNDETERMINED_LOCALE: &str = "und";
const LANGUAGE_LIST_SEPARATOR: char = ';';

#[cfg_attr(
    not(any(target_os = "windows", test)),
    expect(dead_code, reason = "used only by the windows synthesis backend")
)]
pub(crate) fn lcid_to_bcp47(lcid: u32) -> Option<&'static str> {
    let tag = match lcid {
        0x0401 => "ar-SA",
        0x0402 => "bg-BG",
        0x0404 => "zh-TW",
        0x0405 => "cs-CZ",
        0x0406 => "da-DK",
        0x0407 => "de-DE",
        0x0807 => "de-CH",
        0x0C07 => "de-AT",
        0x0408 => "el-GR",
        0x0409 => "en-US",
        0x0809 => "en-GB",
        0x0C09 => "en-AU",
        0x1009 => "en-CA",
        0x040A => "es-ES",
        0x080A => "es-MX",
        0x040B => "fi-FI",
        0x040C => "fr-FR",
        0x080C => "fr-BE",
        0x0C0C => "fr-CA",
        0x040D => "he-IL",
        0x040E => "hu-HU",
        0x040F => "is-IS",
        0x0410 => "it-IT",
        0x0810 => "it-CH",
        0x0411 => "ja-JP",
        0x0412 => "ko-KR",
        0x0413 => "nl-NL",
        0x0414 => "nb-NO",
        0x0415 => "pl-PL",
        0x0416 => "pt-BR",
        0x0816 => "pt-PT",
        0x0418 => "ro-RO",
        0x0419 => "ru-RU",
        0x041A => "hr-HR",
        0x041B => "sk-SK",
        0x041D => "sv-SE",
        0x041F => "tr-TR",
        0x0422 => "uk-UA",
        0x0424 => "sl-SI",
        0x0425 => "et-EE",
        0x0426 => "lv-LV",
        0x0427 => "lt-LT",
        0x0429 => "fa-IR",
        0x0804 => "zh-CN",
        _ => return None,
    };
    Some(tag)
}

#[cfg_attr(
    not(any(target_os = "windows", test)),
    expect(dead_code, reason = "used only by the windows synthesis backend")
)]
pub(crate) fn primary_language_tag(language_attribute: &str) -> Option<&'static str> {
    language_attribute
        .split(LANGUAGE_LIST_SEPARATOR)
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .filter_map(|segment| u32::from_str_radix(segment, 16).ok())
        .find_map(lcid_to_bcp47)
}

#[cfg_attr(
    not(any(target_os = "windows", test)),
    expect(dead_code, reason = "used only by the windows synthesis backend")
)]
pub(crate) fn parse_sapi_hex_locale(language_attribute: &str) -> String {
    if let Some(tag) = primary_language_tag(language_attribute) {
        return tag.to_owned();
    }
    let trimmed = language_attribute.trim();
    if trimmed.is_empty() {
        UNDETERMINED_LOCALE.to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg_attr(
    not(any(target_os = "windows", test)),
    expect(dead_code, reason = "used only by the windows synthesis backend")
)]
pub(crate) fn parse_gender(s: &str) -> VoiceGender {
    match s {
        "Male" => VoiceGender::Male,
        "Female" => VoiceGender::Female,
        _ => VoiceGender::Neutral,
    }
}

#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "used only by the windows synthesis backend")
)]
pub(crate) fn build_tts_voice(
    id_str: String,
    name: String,
    locale_hex: &str,
    gender_str: &str,
    engine_id: &EngineId,
) -> TtsVoice {
    TtsVoice {
        id: VoiceId(id_str),
        name,
        locale: parse_sapi_hex_locale(locale_hex),
        gender: parse_gender(gender_str),
        engine_id: engine_id.clone(),
        is_neural: false,
        sample_rate_hint: SAMPLE_RATE_HZ,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod lcid_to_bcp47 {
        use super::*;

        #[rstest]
        #[case::english_us(0x0409, "en-US")]
        #[case::ukrainian(0x0422, "uk-UA")]
        fn maps_known_lcid_to_tag(#[case] lcid: u32, #[case] expected: &str) {
            assert_eq!(lcid_to_bcp47(lcid), Some(expected));
        }

        #[test]
        fn returns_none_for_unknown_lcid() {
            assert_eq!(lcid_to_bcp47(0xFFFF), None);
        }
    }

    mod primary_language_tag {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::separator_only(";")]
        #[case::unknown_lcid("FFFF")]
        #[case::language_neutral_lcid("9")]
        #[case::not_hex_then_unknown("xyz;FFFF")]
        fn returns_none_without_known_lcid(#[case] attribute: &str) {
            assert_eq!(primary_language_tag(attribute), None);
        }
    }

    mod parse_sapi_hex_locale {
        use super::*;

        #[rstest]
        #[case::single("409", "en-US")]
        #[case::known_before_neutral("409;9", "en-US")]
        #[case::unknown_before_known("FFFF;409", "en-US")]
        #[case::neutral_before_known("9;422", "uk-UA")]
        #[case::padded(" 407 ", "de-DE")]
        fn takes_first_known_lcid(#[case] attribute: &str, #[case] expected: &str) {
            assert_eq!(parse_sapi_hex_locale(attribute), expected);
        }

        #[rstest]
        #[case::unknown_lcid("FFFF", "FFFF")]
        #[case::not_hex(" xyz ", "xyz")]
        fn keeps_trimmed_input_without_known_lcid(#[case] attribute: &str, #[case] expected: &str) {
            assert_eq!(parse_sapi_hex_locale(attribute), expected);
        }

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        fn falls_back_to_undetermined_when_blank(#[case] attribute: &str) {
            assert_eq!(parse_sapi_hex_locale(attribute), UNDETERMINED_LOCALE);
        }
    }

    mod parse_gender {
        use super::*;

        #[rstest]
        #[case::neutral_word("Neutral")]
        #[case::empty("")]
        fn falls_back_to_neutral(#[case] attribute: &str) {
            assert_eq!(parse_gender(attribute), VoiceGender::Neutral);
        }
    }
}
