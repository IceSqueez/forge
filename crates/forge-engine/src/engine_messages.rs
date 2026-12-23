use forge_script::ScriptError;
use forge_types::{
    ActionId, MessageArg, MessageCatalog, MessageCode, MessageRef, UpstreamDetail, VerbatimText,
};
use std::fmt::Display;

const CORE_NAMESPACE: &str = "core";

const ACTION_ARG: &str = "action";
const LIMIT_ARG: &str = "limit";
const KIND_ARG: &str = "kind";
const SERVICE_CONDITION_ARG: &str = "service";
const EVENT_CONDITION_ARG: &str = "event";
const MINUTES_CONDITION_ARG: &str = "minutes";
const COUNT_CONDITION_ARG: &str = "count";
const NAME_ARG: &str = "name";
const ACTUAL_ARG: &str = "actual";
const EXPECTED_ARG: &str = "expected";

const UNKNOWN_ACTION: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "unknown_action");
pub const STORAGE_FAILED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "storage_failed");
pub const CONDITION_FAILED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_failed");
const ACTION_DISABLED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "action_disabled");
const NESTED_STEPS_UNAVAILABLE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "nested_steps_unavailable");
const RUN_DEPTH_EXCEEDED: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "run_depth_exceeded");
const ACTION_STOPPED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "action_stopped");
const UNKNOWN_STEP_KIND: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "unknown_step_kind");
const STEP_DISABLED: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "step_disabled");
const CONDITION_NOT_MET: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_not_met");
pub(crate) const CONDITION_ANY_DONATION_SERVICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_any_donation_service");
pub(crate) const CONDITION_ANY_EVENT: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_any_event");
pub(crate) const CONDITION_TIMER_LIVE_ONLY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_live_only");
const CONDITION_DONATION_SERVICE: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_donation_service");
const CONDITION_EVENT: MessageCode = MessageCode::from_static(CORE_NAMESPACE, "condition_event");
const CONDITION_TIMER_EVERY: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_every");
const CONDITION_TIMER_MIN_MESSAGES: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "condition_timer_min_messages");
const SCRIPT_INPUT_MISSING: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "script_input_missing");
const SCRIPT_INPUT_MISMATCH: MessageCode =
    MessageCode::from_static(CORE_NAMESPACE, "script_input_mismatch");

pub const ENGINE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: CORE_NAMESPACE,
    codes: &[
        UNKNOWN_ACTION,
        STORAGE_FAILED,
        CONDITION_FAILED,
        ACTION_DISABLED,
        NESTED_STEPS_UNAVAILABLE,
        SCRIPT_INPUT_MISSING,
        SCRIPT_INPUT_MISMATCH,
        RUN_DEPTH_EXCEEDED,
        ACTION_STOPPED,
        UNKNOWN_STEP_KIND,
        STEP_DISABLED,
        CONDITION_NOT_MET,
        CONDITION_ANY_DONATION_SERVICE,
        CONDITION_ANY_EVENT,
        CONDITION_TIMER_LIVE_ONLY,
        CONDITION_DONATION_SERVICE,
        CONDITION_EVENT,
        CONDITION_TIMER_EVERY,
        CONDITION_TIMER_MIN_MESSAGES,
    ],
    en_ftl: include_str!("../locales/en/engine.ftl"),
    uk_ftl: include_str!("../locales/uk/engine.ftl"),
};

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

pub fn unknown_action(action: ActionId) -> MessageRef {
    MessageRef::new(UNKNOWN_ACTION).with_arg(ACTION_ARG, verbatim(action.to_string()))
}

pub fn storage_failed(cause: impl Display) -> MessageRef {
    with_cause(STORAGE_FAILED, cause)
}

pub fn condition_failed(cause: impl Display) -> MessageRef {
    with_cause(CONDITION_FAILED, cause)
}

pub(crate) fn action_disabled() -> MessageRef {
    MessageRef::new(ACTION_DISABLED)
}

pub(crate) fn nested_steps_unavailable() -> MessageRef {
    MessageRef::new(NESTED_STEPS_UNAVAILABLE)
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

pub fn script_input_failure(error: &ScriptError) -> Option<MessageRef> {
    match error {
        ScriptError::MissingInput { name } => {
            Some(MessageRef::new(SCRIPT_INPUT_MISSING).with_arg(NAME_ARG, verbatim(name)))
        }
        ScriptError::InputTypeMismatch {
            name,
            expected,
            got,
        } => Some(
            MessageRef::new(SCRIPT_INPUT_MISMATCH)
                .with_arg(NAME_ARG, verbatim(name))
                .with_arg(EXPECTED_ARG, *expected)
                .with_arg(ACTUAL_ARG, *got),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_test_support::ftl_variables;

    use super::*;

    const ENGINE_EN_FTL: &str = include_str!("../locales/en/engine.ftl");
    const ENGINE_UK_FTL: &str = include_str!("../locales/uk/engine.ftl");

    fn every_engine_message() -> Vec<MessageRef> {
        vec![
            unknown_action(ActionId::new()),
            storage_failed("c"),
            condition_failed("c"),
            action_disabled(),
            nested_steps_unavailable(),
            run_depth_exceeded(8_i64),
            action_stopped(),
            unknown_step_kind("k"),
            step_disabled(),
            condition_not_met(),
            MessageRef::new(CONDITION_ANY_DONATION_SERVICE),
            MessageRef::new(CONDITION_ANY_EVENT),
            MessageRef::new(CONDITION_TIMER_LIVE_ONLY),
            condition_donation_service("s"),
            condition_event("e"),
            condition_timer_every(1),
            condition_timer_min_messages(1),
            script_input_failure(&ScriptError::MissingInput {
                name: "n".to_owned(),
            })
            .unwrap(),
            script_input_failure(&ScriptError::InputTypeMismatch {
                name: "n".to_owned(),
                expected: forge_types::VariantKind::String,
                got: forge_types::VariantKind::Int,
            })
            .unwrap(),
        ]
    }

    #[test]
    fn the_engine_fragment_localizes_exactly_the_engine_messages_with_the_variables_they_pass() {
        let expected: BTreeMap<String, BTreeSet<String>> = every_engine_message()
            .iter()
            .map(|message| {
                (
                    message.code().ftl_key(),
                    message.args().map(|(name, _)| name.to_owned()).collect(),
                )
            })
            .collect();

        for (language, ftl) in [("en", ENGINE_EN_FTL), ("uk", ENGINE_UK_FTL)] {
            assert_eq!(ftl_variables(ftl), expected, "{language}");
        }
    }
}
