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
    Variable::custom("poll.choices", VariantKind::Array, build_choices_variant),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::POLL_PROGRESS,
    category: TriggerCategory::Polls,
    label: "Poll progress",
    summary: "Fires when vote counts update on an active poll",
    search_text: "twitch poll progress update vote",
    icon: "chart-bar",
    kind: event_kinds::CHANNEL_POLL_PROGRESS,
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
        fn publishes_poll_id_with_title() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({ "poll": { "id": "poll-2", "title": "Next game?" } }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("poll.id", text("poll-2")),
                    ("poll.title", text("Next game?")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
