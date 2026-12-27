use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::VariantKind;

use super::families::build_choices_variant;
use crate::vocabulary::fields::poll as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("poll.id", fields::POLL, fields::POLL_ID),
    Variable::nested_text("poll.title", fields::POLL, fields::POLL_TITLE),
    Variable::nested_text("poll.status", fields::POLL, fields::STATUS),
    Variable::nested_timestamp("poll.ended_at", fields::POLL, fields::ENDED_AT),
    Variable::custom("poll.choices", VariantKind::Array, build_choices_variant),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::POLL_ENDED,
    category: TriggerCategory::Polls,
    label: "Poll ended",
    summary: "Fires when a poll ends (completed, archived, or terminated)",
    search_text: "twitch poll ended completed archived terminated",
    icon: "chart-bar",
    kind: event_kinds::CHANNEL_POLL_END,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_poll_with_status() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({ "poll": { "id": "poll-3", "title": "Map vote", "status": "completed" } }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("poll.id", text("poll-3")),
                    ("poll.title", text("Map vote")),
                    ("poll.status", text("completed")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
