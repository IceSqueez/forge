use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::goal as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("goal.id", fields::GOAL, fields::GOAL_ID),
    Variable::nested_text("goal.type", fields::GOAL, fields::GOAL_TYPE),
    Variable::nested_int("goal.current_amount", fields::GOAL, fields::CURRENT_AMOUNT)
        .bounded(0, super::MAX_SYNTHESIZED_COUNT),
    Variable::nested_int("goal.target_amount", fields::GOAL, fields::TARGET_AMOUNT)
        .bounded(0, super::MAX_SYNTHESIZED_COUNT),
    Variable::nested_flag("goal.is_synced", fields::GOAL, fields::IS_SYNCED),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GOAL_PROGRESS,
    category: TriggerCategory::Goals,
    label: "Goal progress",
    summary: "Fires when a creator goal receives a progress update",
    search_text: "twitch goal progress update follower subscription",
    icon: "flag",
    kind: event_kinds::CHANNEL_GOAL_PROGRESS,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use forge_types::Variant;
    use rstest::rstest;

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_progress_with_typed_amounts() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "goal": {
                        "id": "goal-2",
                        "type": "subscription",
                        "current_amount": 42,
                        "target_amount": 100,
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("goal.id", text("goal-2")),
                    ("goal.type", text("subscription")),
                    ("goal.current_amount", Variant::Int(42)),
                    ("goal.target_amount", Variant::Int(100)),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[rstest]
        #[case::synced(serde_json::json!(true), true)]
        #[case::live(serde_json::json!(false), false)]
        #[case::non_bool(serde_json::json!("true"), false)]
        fn reads_synced_flag_only_from_bool(
            #[case] wire: serde_json::Value,
            #[case] is_synced: bool,
        ) {
            let stack = stack_of(&SPEC, serde_json::json!({ "goal": { "is_synced": wire } }));
            assert_eq!(stack.get("goal.is_synced"), Some(&Variant::Bool(is_synced)));
        }
    }
}
