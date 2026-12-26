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
