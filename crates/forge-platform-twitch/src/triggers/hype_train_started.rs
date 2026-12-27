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
    Variable::nested_int("hype.goal", fields::HYPE, fields::GOAL).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_int("hype.progress", fields::HYPE, fields::PROGRESS).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_int("hype.total", fields::HYPE, fields::TOTAL).synthesis(
        SynthesisHint::BoundedInt {
            min: 0,
            max: super::MAX_SYNTHESIZED_COUNT,
        },
    ),
    Variable::nested_timestamp("hype.started_at", fields::HYPE, fields::STARTED_AT),
    Variable::nested_timestamp("hype.expires_at", fields::HYPE, fields::EXPIRES_AT),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_HYPE_TRAIN_STARTED,
    category: TriggerCategory::Hype,
    label: "Hype Train started",
    summary: "Fires when a Hype Train begins on the channel",
    search_text: "twitch hype train begin start level",
    icon: "train",
    kind: event_kinds::CHANNEL_HYPE_TRAIN_BEGIN,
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
        fn publishes_train_with_typed_progress() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "hype": { "id": "ht-1", "level": 3, "goal": 1000, "progress": 450, "total": 450 }
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("hype.id", text("ht-1")),
                    ("hype.level", Variant::Int(3)),
                    ("hype.goal", Variant::Int(1000)),
                    ("hype.progress", Variant::Int(450)),
                    ("hype.total", Variant::Int(450)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
