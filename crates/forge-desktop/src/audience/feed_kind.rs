use forge_events::{
    ActionDone, ActionStarted, ChatSendFailed, ChatSent, CommandMatched, Event,
    GlobalArrayAppended, GlobalArrayRemoved, GlobalDecremented, GlobalDeleted, GlobalIncremented,
    GlobalSet, GlobalToggled, ScriptFailed, ScriptHttpCall, ScriptLogged, ScriptReloaded,
    ScriptStarted, SubActionDone, SubActionRun, TimerTick, TypedEvent, WhisperSent,
};
use forge_platform_twitch::vocabulary::SenderFallback;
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
    ChatSendFailed,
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
        match event.kind.as_str() {
            ChatSent::KIND => ChatSent::from_event(event).map(Self::ChatSent),
            ChatSendFailed::KIND => ChatSendFailed::from_event(event).map(|_| Self::ChatSendFailed),
            WhisperSent::KIND => WhisperSent::from_event(event).map(Self::WhisperSent),
            SenderFallback::KIND => SenderFallback::from_event(event).map(|_| Self::SenderFallback),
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
                | Self::ChatSendFailed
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
