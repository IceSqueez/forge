use forge_types::{ActionId, MessageArg, MessageCode, MessageRef, UpstreamDetail, VerbatimText};
use std::fmt::Display;

const CORE_NAMESPACE: &str = "core";

const ACTION_ARG: &str = "action";
const LIMIT_ARG: &str = "limit";
const KIND_ARG: &str = "kind";
const SERVICE_CONDITION_ARG: &str = "service";
const EVENT_CONDITION_ARG: &str = "event";
const MINUTES_CONDITION_ARG: &str = "minutes";
const COUNT_CONDITION_ARG: &str = "count";

pub(crate) const UNKNOWN_ACTION: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "unknown_action");
pub(crate) const SCHEDULER_NOT_READY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "scheduler_not_ready");
pub(crate) const SCHEDULER_STOPPED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "scheduler_stopped");
pub(crate) const STORAGE_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "storage_failed");
pub(crate) const CONDITION_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_failed");
pub(crate) const ACTION_DISABLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_disabled");
pub(crate) const RUN_DEPTH_EXCEEDED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "run_depth_exceeded");
pub(crate) const ACTION_STOPPED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "action_stopped");
pub(crate) const UNKNOWN_STEP_KIND: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "unknown_step_kind");
pub(crate) const STEP_DISABLED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "step_disabled");
pub(crate) const CONDITION_NOT_MET: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_not_met");
pub(crate) const CONDITION_ANY_DONATION_SERVICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_any_donation_service");
pub(crate) const CONDITION_ANY_EVENT: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_any_event");
pub(crate) const CONDITION_TIMER_LIVE_ONLY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_live_only");
pub(crate) const CONDITION_DONATION_SERVICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_donation_service");
pub(crate) const CONDITION_EVENT: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_event");
pub(crate) const CONDITION_TIMER_EVERY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_every");
pub(crate) const CONDITION_TIMER_MIN_MESSAGES: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_min_messages");

fn verbatim(text: impl Into<String>) -> VerbatimText {
    VerbatimText::new(text)
}

fn with_cause(code: MessageCode, cause: impl Display) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(cause.to_string()))
}

pub(crate) fn run_depth_exceeded(limit: impl Into<MessageArg>) -> MessageRef {
    MessageRef::new(RUN_DEPTH_EXCEEDED).with_arg(LIMIT_ARG, limit)
}

pub(crate) fn action_stopped() -> MessageRef {
    MessageRef::new(ACTION_STOPPED)
}

pub(crate) fn unknown_step_kind(kind: &str) -> MessageRef {
    MessageRef::new(UNKNOWN_STEP_KIND).with_arg(KIND_ARG, verbatim(kind))
}

pub(crate) fn step_disabled() -> MessageRef {
    MessageRef::new(STEP_DISABLED)
}

pub(crate) fn condition_not_met() -> MessageRef {
    MessageRef::new(CONDITION_NOT_MET)
}

pub(crate) fn unknown_action(action: ActionId) -> MessageRef {
    MessageRef::new(UNKNOWN_ACTION).with_arg(ACTION_ARG, verbatim(action.to_string()))
}

pub(crate) fn storage_failed(cause: impl Display) -> MessageRef {
    with_cause(STORAGE_FAILED, cause)
}

pub(crate) fn condition_failed(cause: impl Display) -> MessageRef {
    with_cause(CONDITION_FAILED, cause)
}

pub(crate) fn action_disabled() -> MessageRef {
    MessageRef::new(ACTION_DISABLED)
}

pub(crate) fn condition_donation_service(service: &str) -> MessageRef {
    MessageRef::new(CONDITION_DONATION_SERVICE)
        .with_arg(SERVICE_CONDITION_ARG, VerbatimText::new(service))
}

pub(crate) fn condition_event(event: &str) -> MessageRef {
    MessageRef::new(CONDITION_EVENT).with_arg(EVENT_CONDITION_ARG, VerbatimText::new(event))
}

pub(crate) fn condition_timer_every(minutes: i64) -> MessageRef {
    MessageRef::new(CONDITION_TIMER_EVERY).with_arg(MINUTES_CONDITION_ARG, minutes)
}

pub(crate) fn condition_timer_min_messages(count: i64) -> MessageRef {
    MessageRef::new(CONDITION_TIMER_MIN_MESSAGES).with_arg(COUNT_CONDITION_ARG, count)
}
