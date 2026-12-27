use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::guest_star as guest_star_fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text(
        "guest_star.session_id",
        guest_star_fields::SESSION,
        guest_star_fields::SESSION_ID,
    ),
    Variable::nested_timestamp(
        "guest_star.started_at",
        guest_star_fields::SESSION,
        guest_star_fields::SESSION_STARTED_AT,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GUEST_STAR_SESSION_BEGAN,
    category: TriggerCategory::Streams,
    label: "Guest Star session began",
    summary: "Fires when the broadcaster starts a new Guest Star session",
    search_text: "twitch guest star session began started host",
    icon: "star",
    kind: event_kinds::CHANNEL_GUEST_STAR_SESSION_BEGIN,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_session_id() {
            let stack = stack_of(&SPEC, serde_json::json!({ "session": { "id": "sess-42" } }));
            assert_eq!(stack.get("guest_star.session_id"), Some(&text("sess-42")));
        }
    }
}
