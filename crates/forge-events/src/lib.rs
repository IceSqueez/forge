mod bus;
mod channel;
mod chat_receive;
mod chat_send;
mod connection;
mod donation;
mod erasure;
mod globals;
mod lane;
mod latest;
mod publisher;
mod request;
mod run;
mod script;
mod severity;
mod source;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod timer;
mod trigger;
mod typed;

pub use bus::EventsError;
pub use channel::{
    Delivery, EventChannel, EventObserver, EventSubscription, LagRecorder,
    PLATFORM_EVENT_CHANNEL_CAPACITY,
};
pub use chat_receive::{ChatReceiveHealth, ChatReceiveHealthChanged};
pub use chat_send::{
    ActingSender, ChatSendAttempt, ChatSendFailed, ChatSendRequest, ChatSent,
    CorrelatedChatSendAttempt, FailedDelivery, SENT_AS_FIELD, SendOrigin, SenderRole, WhisperSent,
};
pub use connection::{ConnectionState, PlatformConnectionChanged};
pub use donation::{DONATION_PROVIDER_CONFIG_KEY, DONATION_RECEIVED_KIND, DonationReceived};
pub use erasure::PlatformDataErased;
pub use globals::{
    GlobalArrayAppended, GlobalArrayRemoved, GlobalDecremented, GlobalDeleted, GlobalIncremented,
    GlobalSet, GlobalToggled,
};
pub use lane::DeliveryLane;
pub use latest::{LatestChanged, NOW_PLAYING_KIND, NowPlaying, PlaybackState};
pub use publisher::EventPublisher;
pub use request::RequestFailed;
pub use run::{
    ActionDone, ActionSkipped, ActionStarted, ManualTestRun, QuickActionDone, RunOutcome,
    SubActionDone, SubActionRun,
};
pub use script::{
    CUSTOM_EVENT_PREFIX, ScriptFailed, ScriptHttpCall, ScriptHttpMethod, ScriptLogLevel,
    ScriptLogged, ScriptReloaded, ScriptStarted,
};
pub use severity::EventSeverity;
pub use source::{EventSource, UnknownEventSource};
pub use timer::TimerTick;
pub use trigger::{CommandMatched, TRIGGER_BLOCKED_KIND};
pub use typed::TypedEvent;

use std::fmt;

use forge_types::{DataOrigin, EventId};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

const TEST_MARKER: &str = "test";

#[derive(Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,
    pub source: EventSource,
    pub kind: String,
    #[serde(with = "time::serde::rfc3339")]
    pub timestamp: OffsetDateTime,
    pub payload: serde_json::Value,
    pub caused_by: Option<EventId>,
    #[serde(default)]
    pub replay: bool,
    #[serde(default)]
    pub causation_depth: u16,
    #[serde(default)]
    pub data_origin: DataOrigin,
    #[serde(default)]
    pub severity: EventSeverity,
}

impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Event")
            .field("id", &self.id)
            .field("source", &self.source)
            .field("kind", &self.kind)
            .field("timestamp", &self.timestamp)
            .field("caused_by", &self.caused_by)
            .field("replay", &self.replay)
            .field("causation_depth", &self.causation_depth)
            .field("data_origin", &self.data_origin)
            .field("severity", &self.severity)
            .finish_non_exhaustive()
    }
}

impl Event {
    pub fn new(source: EventSource, kind: impl Into<String>, payload: serde_json::Value) -> Self {
        Self {
            id: EventId::new(),
            source,
            kind: kind.into(),
            timestamp: OffsetDateTime::now_utc(),
            payload,
            caused_by: None,
            replay: false,
            causation_depth: 0,
            data_origin: source.platform_origin_or(DataOrigin::Local),
            severity: EventSeverity::Neutral,
        }
    }

    pub fn child_of(
        source: EventSource,
        kind: impl Into<String>,
        payload: serde_json::Value,
        parent: EventId,
    ) -> Self {
        Self {
            caused_by: Some(parent),
            data_origin: source.platform_origin_or(DataOrigin::Unattributed),
            ..Self::new(source, kind, payload)
        }
    }

    pub fn is_rehearsal(&self) -> bool {
        self.replay
            || self
                .payload
                .get(TEST_MARKER)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
    }

    pub fn mark_test_in_object_payload(&mut self) {
        if let Some(fields) = self.payload.as_object_mut() {
            fields.insert(TEST_MARKER.to_owned(), serde_json::Value::Bool(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn stored_event_without_optional_fields() -> serde_json::Value {
        json!({
            "id": "01900000000000000000000000",
            "source": "core",
            "kind": "action.start",
            "timestamp": "1970-01-01T00:00:00Z",
            "payload": null,
            "caused_by": null
        })
    }

    mod debug {
        use super::*;

        #[test]
        fn prints_event_kind() {
            let event = Event::new(EventSource::Twitch, "chat.message", json!({}));

            let printed = format!("{event:?}");

            assert!(printed.contains("chat.message"), "{printed}");
        }

        #[test]
        fn never_prints_event_payload() {
            let event = Event::new(
                EventSource::Twitch,
                "chat.message",
                json!({ "message": "viewer-private-text" }),
            );

            let printed = format!("{event:?}");

            assert!(!printed.contains("viewer-private-text"), "{printed}");
        }
    }

    mod serialize {
        use super::*;

        #[test]
        fn writes_caused_by_when_event_has_no_cause() {
            let event = Event::new(EventSource::Timer, "timer.tick", serde_json::Value::Null);

            let json = serde_json::to_value(&event).unwrap();

            assert_eq!(json.get("caused_by"), Some(&serde_json::Value::Null));
        }
    }

    mod deserialize {
        use super::*;

        #[test]
        fn reads_missing_replay_as_false() {
            let event: Event =
                serde_json::from_value(stored_event_without_optional_fields()).unwrap();

            assert!(!event.replay);
        }

        #[rstest]
        #[case::missing(None)]
        #[case::unknown(Some("catastrophic"))]
        fn reads_severity_as_neutral(#[case] label: Option<&str>) {
            let mut json = stored_event_without_optional_fields();
            if let Some(label) = label {
                json["severity"] = json!(label);
            }

            let event: Event = serde_json::from_value(json).unwrap();

            assert_eq!(event.severity, EventSeverity::Neutral);
        }
    }

    mod is_rehearsal {
        use super::*;

        #[rstest]
        #[case::plain(false, json!({ "message": "hi" }), false)]
        #[case::replay(true, json!({ "message": "hi" }), true)]
        #[case::test_true(false, json!({ "test": true }), true)]
        #[case::test_false(false, json!({ "test": false }), false)]
        #[case::test_string(false, json!({ "test": "true" }), false)]
        #[case::test_number(false, json!({ "test": 1 }), false)]
        #[case::nested_test(false, json!({ "nested": { "test": true } }), false)]
        #[case::null_payload(false, serde_json::Value::Null, false)]
        #[case::replay_with_null_payload(true, serde_json::Value::Null, true)]
        fn holds_only_for_replay_or_top_level_test_true(
            #[case] replay: bool,
            #[case] payload: serde_json::Value,
            #[case] expected: bool,
        ) {
            let mut event = Event::new(EventSource::Twitch, "chat.message", payload);
            event.replay = replay;

            assert_eq!(event.is_rehearsal(), expected);
        }
    }

    mod mark_test_in_object_payload {
        use super::*;

        fn marked_object_event() -> Event {
            let mut event = Event::new(
                EventSource::Core,
                "action.start",
                json!({ "action_name": "greet", "test": false }),
            );
            event.mark_test_in_object_payload();
            event
        }

        #[test]
        fn makes_object_payload_rehearsal() {
            assert!(marked_object_event().is_rehearsal());
        }

        #[test]
        fn keeps_object_payload_fields() {
            assert_eq!(
                marked_object_event().payload["action_name"].as_str(),
                Some("greet")
            );
        }

        #[rstest]
        #[case::null(serde_json::Value::Null)]
        #[case::string(json!("text"))]
        #[case::array(json!([true]))]
        fn leaves_non_object_payload_untouched(#[case] payload: serde_json::Value) {
            let mut event = Event::new(EventSource::Core, "action.start", payload.clone());

            event.mark_test_in_object_payload();

            assert_eq!(event.payload, payload);
        }
    }
}
