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
    use rstest::rstest;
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

    fn chat_send_failed() -> ChatSendFailed {
        ChatSendFailed {
            channel: "kick".to_owned(),
            error: "rate limited".to_owned(),
            delivery: forge_events::FailedDelivery::NotDelivered,
        }
    }

    fn command_matched() -> CommandMatched {
        CommandMatched {
            command: "!so".to_owned(),
            kind_id: "twitch.chat.command".to_owned(),
        }
    }

    fn sub_action_run() -> SubActionRun {
        SubActionRun {
            step_index: 1,
            kind: "chat.send".to_owned(),
        }
    }

    fn typed<T: TypedEvent>(
        payload: T,
        source: EventSource,
        expected: FeedKind,
    ) -> (Event, FeedKind) {
        (payload.into_event(source, None), expected)
    }

    fn chat_sent_case() -> (Event, FeedKind) {
        typed(
            chat_sent(),
            EventSource::Twitch,
            FeedKind::ChatSent(chat_sent()),
        )
    }

    fn whisper_sent_case() -> (Event, FeedKind) {
        typed(
            whisper_sent(),
            EventSource::Twitch,
            FeedKind::WhisperSent(whisper_sent()),
        )
    }

    fn chat_send_failed_case() -> (Event, FeedKind) {
        typed(
            chat_send_failed(),
            EventSource::Kick,
            FeedKind::ChatSendFailed(chat_send_failed()),
        )
    }

    fn command_matched_case() -> (Event, FeedKind) {
        typed(
            command_matched(),
            EventSource::Core,
            FeedKind::CommandMatched,
        )
    }

    fn action_started_case() -> (Event, FeedKind) {
        let started = action_started();
        typed(
            started.clone(),
            EventSource::Core,
            FeedKind::ActionStarted(started),
        )
    }

    fn action_done_case() -> (Event, FeedKind) {
        let done = action_done();
        typed(done.clone(), EventSource::Core, FeedKind::ActionDone(done))
    }

    fn sub_action_run_case() -> (Event, FeedKind) {
        typed(sub_action_run(), EventSource::Core, FeedKind::SubActionRun)
    }

    fn timer_tick_case() -> (Event, FeedKind) {
        let tick = timer_tick();
        typed(tick.clone(), EventSource::Timer, FeedKind::TimerTick(tick))
    }

    mod typed_kind {
        use super::*;

        #[rstest]
        #[case::chat_sent(chat_sent_case())]
        #[case::whisper_sent(whisper_sent_case())]
        #[case::chat_send_failed(chat_send_failed_case())]
        #[case::command_matched(command_matched_case())]
        #[case::action_started(action_started_case())]
        #[case::action_done(action_done_case())]
        #[case::sub_action_run(sub_action_run_case())]
        #[case::timer_tick(timer_tick_case())]
        fn carries_producer_payload(#[case] case: (Event, FeedKind)) {
            let (event, expected) = case;

            assert_eq!(FeedKind::of(&event, None), Some(expected));
        }

        #[rstest]
        #[case::chat_sent(chat_sent_case())]
        #[case::whisper_sent(whisper_sent_case())]
        #[case::chat_send_failed(chat_send_failed_case())]
        #[case::command_matched(command_matched_case())]
        #[case::action_started(action_started_case())]
        #[case::action_done(action_done_case())]
        #[case::sub_action_run(sub_action_run_case())]
        #[case::timer_tick(timer_tick_case())]
        fn unclassified_when_payload_breaks_schema(#[case] case: (Event, FeedKind)) {
            let (event, _) = case;
            let malformed = Event::new(event.source, &event.kind, json!({ "unexpected": true }));

            assert_eq!(FeedKind::of(&malformed, None), None);
        }
    }

    mod role {
        use super::*;

        #[rstest]
        #[case::kick_chat("kick.chat.message.sent")]
        #[case::chat_sent_kind(ChatSent::KIND)]
        #[case::unknown_kind("anything")]
        fn chat_message_role_classifies_as_chat_whatever_kind(#[case] kind: &str) {
            let event = Event::new(EventSource::Kick, kind, json!({}));

            assert_eq!(
                FeedKind::of(&event, Some(EventRole::ChatMessage)),
                Some(FeedKind::ChatMessage)
            );
        }

        #[test]
        fn non_chat_role_defers_to_kind() {
            let event = Event::new(EventSource::Twitch, "twitch.channel.ban", json!({}));

            assert_eq!(
                FeedKind::of(&event, Some(EventRole::RestrictionChange)),
                None
            );
        }
    }

    mod kind_list {
        use super::*;

        #[rstest]
        #[case::global_change(&GLOBAL_CHANGE_KINDS, FeedKind::GlobalChanged)]
        #[case::script_activity(&SCRIPT_ACTIVITY_KINDS, FeedKind::ScriptActivity)]
        fn classifies_every_listed_kind(#[case] kinds: &[&str], #[case] expected: FeedKind) {
            let classified = kinds
                .iter()
                .map(|kind| FeedKind::of(&Event::new(EventSource::Core, *kind, json!({})), None))
                .collect::<Vec<_>>();

            assert_eq!(classified, vec![Some(expected); kinds.len()]);
        }

        #[rstest]
        #[case::follow("twitch.channel.follow".to_owned())]
        #[case::empty(String::new())]
        #[case::upper_case("ACTION.DONE".to_owned())]
        #[case::bare_prefix("global".to_owned())]
        #[case::extended_kind(format!("{}.extra", GLOBAL_CHANGE_KINDS[0]))]
        fn unread_kind_is_unclassified(#[case] kind: String) {
            let event = Event::new(EventSource::Core, &kind, json!({}));

            assert_eq!(FeedKind::of(&event, None), None);
        }
    }
}
