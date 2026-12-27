use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::SynthesisHint;

use crate::vocabulary::fields::hype_train as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("hype.id", fields::HYPE, fields::HYPE_ID),
    Variable::nested_int("hype.level", fields::HYPE, fields::LEVEL).synthesis(
        SynthesisHint::BoundedInt {
            min: 1,
            max: super::HYPE_TRAIN_LEVEL_MAX,
        },
    ),
    Variable::nested_int("hype.total", fields::HYPE, fields::TOTAL).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_timestamp("hype.ended_at", fields::HYPE, fields::ENDED_AT),
    Variable::nested_timestamp(
        "hype.cooldown_ends_at",
        fields::HYPE,
        fields::COOLDOWN_ENDS_AT,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_HYPE_TRAIN_ENDED,
    category: TriggerCategory::Hype,
    label: "Hype Train ended",
    summary: "Fires when a Hype Train concludes on the channel",
    search_text: "twitch hype train end finish level cooldown",
    icon: "train",
    kind: event_kinds::CHANNEL_HYPE_TRAIN_END,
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
        fn publishes_train_with_typed_level_and_total() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({ "hype": { "id": "ht-9", "level": 5, "total": 9001 } }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("hype.id", text("ht-9")),
                    ("hype.level", Variant::Int(5)),
                    ("hype.total", Variant::Int(9001)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
