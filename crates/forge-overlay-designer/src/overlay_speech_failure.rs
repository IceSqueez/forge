use forge_components::{ToastKind, tr};
use forge_events::{Event, EventSource};
use forge_overlay_delivery::{
    OVERLAY_NAME_KEY, OVERLAY_SPEECH_FAILED_KIND, SPEECH_FAILURE_ERROR_KEY,
    SPEECH_FAILURE_MESSAGE_KEY,
};
use forge_types::MessageRef;
use gpui::App;
use serde::Deserialize;
use serde_json::Value;

use forge_components::PushToast;

use forge_ui_base::resolve_message;

pub fn report_overlay_speech_failure(event: &Event, cx: &mut App) {
    if let Some(message) = overlay_speech_failure_text(event) {
        cx.push_toast(ToastKind::Error, message);
    }
}

fn overlay_speech_failure_text(event: &Event) -> Option<String> {
    if event.source != EventSource::Core || event.kind != OVERLAY_SPEECH_FAILED_KIND {
        return None;
    }
    let text_of = |key: &str| {
        event
            .payload
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let reason = event
        .payload
        .get(SPEECH_FAILURE_MESSAGE_KEY)
        .and_then(|message| MessageRef::deserialize(message).ok())
        .map(|message| resolve_message(&message).inline())
        .unwrap_or_else(|| text_of(SPEECH_FAILURE_ERROR_KEY).to_owned());
    Some(tr!(
        "overlays_toast_speech_failed",
        overlay = text_of(OVERLAY_NAME_KEY),
        error = reason
    ))
}

#[cfg(test)]
mod tests {
    use forge_overlay_delivery::OVERLAY_SPEECH_FAILED_KIND;
    use forge_types::{MessageCode, VerbatimText};

    use super::*;

    const UNINSTALLED: &str = "core.voice_not_installed";

    fn failure_from(source: EventSource, kind: &str) -> Event {
        Event::new(
            source,
            kind,
            serde_json::json!({
                OVERLAY_NAME_KEY: "Stage alert",
                SPEECH_FAILURE_ERROR_KEY: UNINSTALLED,
            }),
        )
    }

    fn failure_with_message() -> Event {
        Event::new(
            EventSource::Core,
            OVERLAY_SPEECH_FAILED_KIND,
            serde_json::json!({
                OVERLAY_NAME_KEY: "Stage alert",
                SPEECH_FAILURE_ERROR_KEY: UNINSTALLED,
                SPEECH_FAILURE_MESSAGE_KEY: MessageRef::new(MessageCode::from_static(
                    "core",
                    "voice_not_installed"
                ))
                .with_arg("voice", VerbatimText::new("piper/amy")),
            }),
        )
    }

    fn plain(text: Option<String>) -> String {
        text.expect("a speech failure becomes a toast")
            .replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    mod speech_failure_text {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::english(forge_storage::Language::En, "The voice piper/amy is not installed")]
        #[case::ukrainian(forge_storage::Language::Uk, "Голос piper/amy не встановлено")]
        fn shows_carried_message_in_active_language(
            #[case] language: forge_storage::Language,
            #[case] expected: &str,
        ) {
            crate::test_support::install_language(language);
            let text = plain(overlay_speech_failure_text(&failure_with_message()));
            crate::test_support::install_language(forge_storage::Language::En);

            assert!(text.contains(expected), "{text}");
        }

        #[test]
        fn carried_message_hides_raw_error_code() {
            crate::test_support::install_language(forge_storage::Language::En);

            let text = plain(overlay_speech_failure_text(&failure_with_message()));

            assert!(!text.contains(UNINSTALLED), "{text}");
        }

        #[rstest]
        #[case::no_message(failure_from(EventSource::Core, OVERLAY_SPEECH_FAILED_KIND))]
        #[case::malformed_message(malformed_message())]
        fn falls_back_to_plain_error_text(#[case] event: Event) {
            crate::test_support::install_language(forge_storage::Language::En);

            let text = plain(overlay_speech_failure_text(&event));

            assert!(text.contains(UNINSTALLED), "{text}");
        }

        #[test]
        fn starts_with_overlay_name() {
            crate::test_support::install_language(forge_storage::Language::En);

            let text = plain(overlay_speech_failure_text(&failure_from(
                EventSource::Core,
                OVERLAY_SPEECH_FAILED_KIND,
            )));

            assert!(text.starts_with("Stage alert "), "{text}");
        }

        #[rstest]
        #[case::other_core_kind(EventSource::Core, "overlay.test_fire")]
        #[case::playback_failed(EventSource::Core, "playback.failed")]
        #[case::rhai_source(EventSource::Rhai, OVERLAY_SPEECH_FAILED_KIND)]
        #[case::http_source(EventSource::Http, OVERLAY_SPEECH_FAILED_KIND)]
        fn returns_none_for_other_events(#[case] source: EventSource, #[case] kind: &str) {
            assert_eq!(
                overlay_speech_failure_text(&failure_from(source, kind)),
                None
            );
        }

        fn malformed_message() -> Event {
            let mut event = failure_with_message();
            event.payload[SPEECH_FAILURE_MESSAGE_KEY] = serde_json::json!({"code": 7});
            event
        }
    }
}
