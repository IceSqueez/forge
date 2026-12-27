#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{
    ALERT_KIND, BLANK_KIND, CHAT_KIND, FRAME_KIND, GOAL_KIND, TICKER_KIND, registry,
};

use std::time::Duration;

use forge_overlay::config::{DURATION, SOUND, SPEECH, SPEECH_VOICE};
use forge_overlay::{
    DeliveryDisposition, OverlayConfig, SpeechProgram, display_window, take_speech,
};
use forge_types::Variant;
use rstest::rstest;

fn stored_duration(value: Variant) -> OverlayConfig {
    OverlayConfig::from([(DURATION.to_owned(), value)])
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

mod fields {
    use super::*;

    fn offered_count(descriptor: &dyn forge_overlay::OverlayKindDescriptor, key: &str) -> usize {
        descriptor
            .config_fields()
            .iter()
            .filter(|sectioned| sectioned.field.key() == key)
            .count()
    }

    #[test]
    fn every_look_offers_one_sound_field() {
        for descriptor in registry().all() {
            assert_eq!(offered_count(descriptor, SOUND), 1, "{}", descriptor.id());
        }
    }

    #[test]
    fn every_look_defaults_sound_to_silence() {
        for descriptor in registry().all() {
            assert_eq!(
                descriptor.default_config().get(SOUND),
                Some(&text("")),
                "{}",
                descriptor.id()
            );
        }
    }

    #[test]
    fn only_transient_look_offers_duration() {
        for descriptor in registry().all() {
            let transient = descriptor.delivery_disposition() == DeliveryDisposition::Transient;

            assert_eq!(
                offered_count(descriptor, DURATION),
                usize::from(transient),
                "{}",
                descriptor.id()
            );
        }
    }
}

mod display_window {
    use super::*;

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[rstest]
    #[case::alert_default(ALERT_KIND, OverlayConfig::new(), None, secs(5))]
    #[case::ticker_default(TICKER_KIND, OverlayConfig::new(), None, secs(8))]
    #[case::blank_default(BLANK_KIND, OverlayConfig::new(), None, secs(5))]
    #[case::stored(ALERT_KIND, stored_duration(Variant::Int(3)), None, secs(3))]
    #[case::override_over_stored(
        ALERT_KIND,
        stored_duration(Variant::Int(3)),
        Some(1_500),
        Duration::from_millis(1_500)
    )]
    #[case::zero_override_ignored(ALERT_KIND, stored_duration(Variant::Int(3)), Some(0), secs(3))]
    #[case::stored_zero(ALERT_KIND, stored_duration(Variant::Int(0)), None, secs(5))]
    #[case::stored_negative(ALERT_KIND, stored_duration(Variant::Int(-4)), None, secs(5))]
    #[case::stored_text(ALERT_KIND, stored_duration(text("7")), None, secs(5))]
    #[case::ticker_stored_zero(TICKER_KIND, stored_duration(Variant::Int(0)), None, secs(8))]
    fn resolves_override_then_stored_then_default(
        #[case] kind: &str,
        #[case] stored: OverlayConfig,
        #[case] override_ms: Option<u64>,
        #[case] expected: Duration,
    ) {
        let registry = registry();
        let descriptor = registry.get(kind).expect("the look ships in this build");

        assert_eq!(
            display_window(descriptor, &stored, override_ms),
            Some(expected)
        );
    }

    #[rstest]
    #[case::goal(GOAL_KIND)]
    #[case::frame(FRAME_KIND)]
    #[case::chat(CHAT_KIND)]
    fn is_none_for_non_transient_look(#[case] kind: &str) {
        let registry = registry();
        let descriptor = registry.get(kind).expect("the look ships in this build");

        assert_eq!(
            display_window(descriptor, &OverlayConfig::new(), Some(2_000)),
            None
        );
    }
}

mod take_speech {
    use super::*;

    fn take(speech: Variant, voice: Variant, content: &mut OverlayConfig) -> Option<SpeechProgram> {
        let registry = registry();
        let descriptor = registry
            .get(ALERT_KIND)
            .expect("the look ships in this build");
        let stored = OverlayConfig::from([(SPEECH_VOICE.to_owned(), voice)]);
        content.insert(SPEECH.to_owned(), speech);
        take_speech(descriptor, &stored, content)
    }

    fn program(voice: Option<&str>) -> Option<SpeechProgram> {
        Some(SpeechProgram {
            text: "thanks Mira".to_owned(),
            voice: voice.map(str::to_owned),
        })
    }

    #[rstest]
    #[case::worded(text("thanks Mira"))]
    #[case::not_text(Variant::Int(7))]
    fn strips_speech_from_content(#[case] speech: Variant) {
        let mut content = OverlayConfig::new();

        take(speech, text("amy"), &mut content);

        assert!(!content.contains_key(SPEECH));
    }

    #[rstest]
    #[case::voiced(text("  thanks Mira \n"), text(" amy "), program(Some("amy")))]
    #[case::blank_voice(text("thanks Mira"), text("   "), program(None))]
    #[case::whitespace_only(text(" \t "), text("amy"), None)]
    #[case::non_text(Variant::Int(7), text("amy"), None)]
    fn returns_program_only_for_worded_speech(
        #[case] speech: Variant,
        #[case] voice: Variant,
        #[case] expected: Option<SpeechProgram>,
    ) {
        assert_eq!(take(speech, voice, &mut OverlayConfig::new()), expected);
    }
}
