use forge_events::{
    ActionDone, ActionStarted, ChatSendFailed, ChatSent, CommandMatched, Event,
    GlobalArrayAppended, GlobalArrayRemoved, GlobalDecremented, GlobalDeleted, GlobalIncremented,
    GlobalSet, GlobalToggled, ScriptFailed, ScriptHttpCall, ScriptLogged, ScriptReloaded,
    ScriptStarted, SubActionDone, SubActionRun, TimerTick, TypedEvent, WhisperSent,
};
use forge_host::is_sender_fallback;
use forge_registry::EventRole;

const GLOBAL_CHANGE_KINDS: [&str; 7] = [
    GlobalSet::KIND,
    GlobalIncremented::KIND,
    GlobalDecremented::KIND,
    GlobalToggled::KIND,
    GlobalArrayAppended::KIND,
    GlobalArrayRemoved::KIND,
    GlobalDeleted::KIND,
];

const SCRIPT_ACTIVITY_KINDS: [&str; 2] = [ScriptHttpCall::KIND, ScriptReloaded::KIND];

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FeedKind {
    ChatMessage,
    ChatSent(ChatSent),
    ChatSendFailed(ChatSendFailed),
    WhisperSent(WhisperSent),
    SenderFallback,
    CommandMatched,
    ActionStarted(ActionStarted),
    ActionDone(ActionDone),
    SubActionRun,
    SubActionDone,
    TimerTick(TimerTick),
    GlobalChanged,
    ScriptStarted,
    ScriptFailed,
    ScriptLogged,
    ScriptActivity,
}

impl FeedKind {
    pub(crate) fn of(event: &Event, role: Option<EventRole>) -> Option<Self> {
        if role == Some(EventRole::ChatMessage) {
            return Some(Self::ChatMessage);
        }
        if is_sender_fallback(event) {
            return Some(Self::SenderFallback);
        }
        match event.kind.as_str() {
            ChatSent::KIND => ChatSent::from_event(event).map(Self::ChatSent),
            ChatSendFailed::KIND => ChatSendFailed::from_event(event).map(Self::ChatSendFailed),
            WhisperSent::KIND => WhisperSent::from_event(event).map(Self::WhisperSent),
            CommandMatched::KIND => CommandMatched::from_event(event).map(|_| Self::CommandMatched),
            ActionStarted::KIND => ActionStarted::from_event(event).map(Self::ActionStarted),
            ActionDone::KIND => ActionDone::from_event(event).map(Self::ActionDone),
            SubActionRun::KIND => SubActionRun::from_event(event).map(|_| Self::SubActionRun),
            SubActionDone::KIND => SubActionDone::from_event(event).map(|_| Self::SubActionDone),
            TimerTick::KIND => TimerTick::from_event(event).map(Self::TimerTick),
            ScriptStarted::KIND => ScriptStarted::from_event(event).map(|_| Self::ScriptStarted),
            ScriptFailed::KIND => ScriptFailed::from_event(event).map(|_| Self::ScriptFailed),
            ScriptLogged::KIND => ScriptLogged::from_event(event).map(|_| Self::ScriptLogged),
            kind if GLOBAL_CHANGE_KINDS.contains(&kind) => Some(Self::GlobalChanged),
            kind if SCRIPT_ACTIVITY_KINDS.contains(&kind) => Some(Self::ScriptActivity),
            _ => None,
        }
    }

    pub(crate) fn is_chat_activity(&self) -> bool {
        matches!(
            self,
            Self::ChatMessage
                | Self::ChatSent(_)
                | Self::ChatSendFailed(_)
                | Self::WhisperSent(_)
                | Self::CommandMatched
                | Self::SenderFallback
        )
    }

    pub(crate) fn is_run_bookkeeping(&self) -> bool {
        matches!(
            self,
            Self::ActionStarted(_)
                | Self::SubActionRun
                | Self::SubActionDone
                | Self::GlobalChanged
                | Self::ScriptStarted
                | Self::ScriptFailed
                | Self::ScriptLogged
                | Self::ScriptActivity
        )
    }
}

#[cfg(test)]
mod tests {
    use forge_events::{
        ActingSender, ActionDone, ActionStarted, ChatSendFailed, ChatSent, CommandMatched, Event,
        EventSource, RunOutcome, SenderRole, SubActionRun, TimerTick, TypedEvent, WhisperSent,
    };
    use forge_registry::EventRole;
    use forge_types::{ActionId, TriggerInstanceId};
    use serde_json::json;

    use super::{FeedKind, GLOBAL_CHANGE_KINDS, SCRIPT_ACTIVITY_KINDS};

    fn bot() -> Option<ActingSender> {
        Some(ActingSender {
            role: SenderRole::Bot,
            login: "forgebot".to_owned(),
        })
    }

    fn chat_sent() -> ChatSent {
        ChatSent {
            channel: "twitch".to_owned(),
            message: "hi".to_owned(),
            reply_to_message_id: None,
            sent_as: bot(),
            message_id: None,
        }
    }

    fn whisper_sent() -> WhisperSent {
        WhisperSent {
            channel: "twitch".to_owned(),
            whisper_to_login: "viewer".to_owned(),
            sent_as: bot(),
        }
    }

    fn action_started() -> ActionStarted {
        ActionStarted {
            action_id: ActionId::new(),
            action_name: "Shoutout".to_owned(),
            sub_action_count: 2,
        }
    }

    fn action_done() -> ActionDone {
        ActionDone {
            action_id: ActionId::new(),
            action_name: "Shoutout".to_owned(),
            outcome: RunOutcome::Failed,
            total_ms: 12,
            manual_test: false,
            reason: None,
            reason_text: None,
        }
    }

    fn timer_tick() -> TimerTick {
        TimerTick {
            instance_id: TriggerInstanceId::new(),
            interval_minutes: 5,
            message_count: 0,
        }
    }

    fn typed_cases() -> Vec<(Event, FeedKind)> {
        let (started, done, tick) = (action_started(), action_done(), timer_tick());
        vec![
            (
                chat_sent().into_event(EventSource::Twitch, None),
                FeedKind::ChatSent(chat_sent()),
            ),
            (
                whisper_sent().into_event(EventSource::Twitch, None),
                FeedKind::WhisperSent(whisper_sent()),
            ),
            (
                ChatSendFailed {
                    channel: "kick".to_owned(),
                    error: "rate limited".to_owned(),
                    delivery: forge_events::FailedDelivery::NotDelivered,
                }
                .into_event(EventSource::Kick, None),
                FeedKind::ChatSendFailed(ChatSendFailed {
                    channel: "kick".to_owned(),
                    error: "rate limited".to_owned(),
                    delivery: forge_events::FailedDelivery::NotDelivered,
                }),
            ),
            (
                CommandMatched {
                    command: "!so".to_owned(),
                    kind_id: "twitch.chat.command".to_owned(),
                }
                .into_event(EventSource::Core, None),
                FeedKind::CommandMatched,
            ),
            (
                started.clone().into_event(EventSource::Core, None),
                FeedKind::ActionStarted(started),
            ),
            (
                done.clone().into_event(EventSource::Core, None),
                FeedKind::ActionDone(done),
            ),
            (
                SubActionRun {
                    step_index: 1,
                    kind: "chat.send".to_owned(),
                }
                .into_event(EventSource::Core, None),
                FeedKind::SubActionRun,
            ),
            (
                tick.clone().into_event(EventSource::Timer, None),
                FeedKind::TimerTick(tick),
            ),
        ]
    }

    #[test]
    fn a_typed_kind_carries_the_producers_payload() {
        for (event, expected) in typed_cases() {
            assert_eq!(FeedKind::of(&event, None), Some(expected), "{}", event.kind);
        }
    }

    #[test]
    fn a_typed_kind_whose_payload_does_not_match_its_schema_is_not_classified() {
        for (event, _) in typed_cases() {
            let malformed = Event::new(event.source, &event.kind, json!({ "unexpected": true }));

            assert_eq!(FeedKind::of(&malformed, None), None, "{}", event.kind);
        }
    }

    #[test]
    fn a_typed_kind_with_an_unknown_enum_value_is_not_classified() {
        let mut payload = serde_json::to_value(action_done()).unwrap();
        payload["outcome"] = json!("exploded");

        let event = Event::new(EventSource::Core, ActionDone::KIND, payload);

        assert_eq!(FeedKind::of(&event, None), None);
    }

    #[test]
    fn a_chat_message_role_classifies_the_event_as_chat_whatever_its_kind() {
        for kind in ["kick.chat.message.sent", ChatSent::KIND, "anything"] {
            let event = Event::new(EventSource::Kick, kind, json!({}));

            assert_eq!(
                FeedKind::of(&event, Some(EventRole::ChatMessage)),
                Some(FeedKind::ChatMessage),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_role_other_than_chat_leaves_the_kind_to_decide() {
        let event = Event::new(EventSource::Twitch, "twitch.channel.ban", json!({}));

        assert_eq!(
            FeedKind::of(&event, Some(EventRole::RestrictionChange)),
            None
        );
    }

    #[test]
    fn every_global_change_and_script_activity_kind_is_classified_by_kind_alone() {
        let cases = GLOBAL_CHANGE_KINDS
            .iter()
            .map(|kind| (*kind, FeedKind::GlobalChanged))
            .chain(
                SCRIPT_ACTIVITY_KINDS
                    .iter()
                    .map(|kind| (*kind, FeedKind::ScriptActivity)),
            );

        for (kind, expected) in cases {
            let event = Event::new(EventSource::Core, kind, json!({}));

            assert_eq!(FeedKind::of(&event, None), Some(expected), "{kind}");
        }
    }

    #[test]
    fn kinds_the_feed_does_not_read_are_not_classified() {
        let extended = format!("{}.extra", GLOBAL_CHANGE_KINDS[0]);
        for kind in [
            "twitch.channel.follow",
            "",
            "ACTION.DONE",
            "global",
            extended.as_str(),
        ] {
            let event = Event::new(EventSource::Core, kind, json!({}));

            assert_eq!(FeedKind::of(&event, None), None, "{kind:?}");
        }
    }
}
