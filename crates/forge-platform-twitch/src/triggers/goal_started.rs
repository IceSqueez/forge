use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::SynthesisHint;

use crate::vocabulary::fields::goal as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("goal.id", fields::GOAL, fields::GOAL_ID),
    Variable::nested_text("goal.type", fields::GOAL, fields::GOAL_TYPE),
    Variable::nested_text("goal.description", fields::GOAL, fields::DESCRIPTION),
    Variable::nested_int("goal.current_amount", fields::GOAL, fields::CURRENT_AMOUNT).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_int("goal.target_amount", fields::GOAL, fields::TARGET_AMOUNT).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_timestamp("goal.started_at", fields::GOAL, fields::STARTED_AT),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GOAL_STARTED,
    category: TriggerCategory::Goals,
    label: "Goal started",
    summary: "Fires when a creator goal begins on the broadcaster's channel",
    search_text: "twitch goal started begin follower subscription",
    icon: "flag",
    kind: event_kinds::CHANNEL_GOAL_BEGIN,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use forge_types::Variant;

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_goal_with_typed_amounts() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "goal": {
                        "id": "goal-1",
                        "type": "follower",
                        "description": "Road to 1k",
                        "current_amount": 250,
                        "target_amount": 1000,
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("goal.id", text("goal-1")),
                    ("goal.type", text("follower")),
                    ("goal.description", text("Road to 1k")),
                    ("goal.current_amount", Variant::Int(250)),
                    ("goal.target_amount", Variant::Int(1000)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
