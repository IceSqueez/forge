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
    Variable::nested_flag("goal.is_achieved", fields::GOAL, fields::IS_ACHIEVED),
    Variable::nested_timestamp("goal.ended_at", fields::GOAL, fields::ENDED_AT),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GOAL_ENDED,
    category: TriggerCategory::Goals,
    label: "Goal ended",
    summary: "Fires when a creator goal ends, whether achieved or not",
    search_text: "twitch goal ended completed achieved follower subscription",
    icon: "flag",
    kind: event_kinds::CHANNEL_GOAL_END,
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

        fn goal_end_stack(is_achieved: bool) -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "goal": {
                        "id": "goal-3",
                        "type": "follower",
                        "current_amount": 1000,
                        "target_amount": 1000,
                        "is_achieved": is_achieved,
                    },
                }),
            )
        }

        #[test]
        fn publishes_goal_with_typed_amounts() {
            let (actual, wanted) = published(
                &goal_end_stack(true),
                &[
                    ("goal.id", text("goal-3")),
                    ("goal.current_amount", Variant::Int(1000)),
                    ("goal.target_amount", Variant::Int(1000)),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[rstest]
        #[case::achieved(true)]
        #[case::missed(false)]
        fn publishes_achieved_flag(#[case] is_achieved: bool) {
            assert_eq!(
                goal_end_stack(is_achieved).get("goal.is_achieved"),
                Some(&Variant::Bool(is_achieved))
            );
        }
    }
}
