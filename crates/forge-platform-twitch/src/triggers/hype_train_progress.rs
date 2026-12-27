use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::TriggerVariables;
use forge_registry::{FormField, SubActionConfigExt, TriggerCategory};
use forge_types::{SynthesisHint, TriggerConfig, UserText, Variant};

use crate::vocabulary::fields::hype_train as fields;

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert("min_level".to_owned(), Variant::Int(1));
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![FormField::Integer {
        key: "min_level",
        label: "Minimum level",
        min: 1,
        max: super::HYPE_TRAIN_LEVEL_MAX,
    }]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    let min = match config.get("min_level") {
        Some(Variant::Int(n)) => *n,
        _ => 1,
    };
    messages::condition_level_at_least(min).into()
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let min_level = config.int("min_level").unwrap_or(1);

    let level = event
        .payload
        .get(fields::HYPE)
        .and_then(|h| h.get(fields::LEVEL))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    level >= min_level
}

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
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_HYPE_TRAIN_PROGRESS,
    category: TriggerCategory::Hype,
    label: "Hype Train progress",
    summary: "Fires on each Hype Train progress update at or above the configured level",
    search_text: "twitch hype train progress level update",
    icon: "train",
    kind: event_kinds::CHANNEL_HYPE_TRAIN_PROGRESS,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, stack_of, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    mod matching {
        use super::*;

        #[rstest]
        #[case::below_level(Some(1), true)]
        #[case::at_level(Some(3), true)]
        #[case::one_above_level(Some(4), false)]
        #[case::default(None, true)]
        fn min_level_admits_train_at_or_above(#[case] min_level: Option<i64>, #[case] fires: bool) {
            let cfg = min_level.map_or_else(
                || SPEC.default_config(),
                |min| config(&[("min_level", Variant::Int(min))]),
            );
            let event = twitch_event(
                "twitch.channel.hype_train.progress",
                serde_json::json!({ "hype": { "level": 3 } }),
            );
            assert_eq!(SPEC.matches_trigger(&cfg, &event), fires);
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_train_with_typed_progress() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "hype": { "id": "ht-3", "level": 3, "goal": 1000, "progress": 600, "total": 600 }
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("hype.id", text("ht-3")),
                    ("hype.level", Variant::Int(3)),
                    ("hype.goal", Variant::Int(1000)),
                    ("hype.progress", Variant::Int(600)),
                    ("hype.total", Variant::Int(600)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
