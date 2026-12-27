use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{
    CanonicalCount, CanonicalVariable, FormField, SubActionConfigExt, TriggerCategory,
    TriggerVariables,
};
use forge_registry::{ChatEventKind, EventRole};
use forge_types::{TriggerConfig, UserText, Variant};

use super::chat_arg_stack::base_chat_variables;
use crate::vocabulary::fields::chat as fields;

const NO_MAXIMUM: i64 = 0;

fn ordered_bounds(min: i64, max: i64) -> (i64, i64) {
    (min.min(max), min.max(max))
}

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert("min_bits".to_owned(), Variant::Int(1));
    cfg.insert("max_bits".to_owned(), Variant::Int(NO_MAXIMUM));
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![
        FormField::Integer {
            key: "min_bits",
            label: "Minimum bits",
            min: 1,
            max: i64::MAX,
        },
        FormField::Integer {
            key: "max_bits",
            label: "Maximum bits (0 = no maximum)",
            min: 0,
            max: i64::MAX,
        },
    ]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    let int_of = |key: &str| match config.get(key) {
        Some(Variant::Int(n)) => Some(*n),
        _ => None,
    };
    let min = int_of("min_bits").unwrap_or(1);
    match int_of("max_bits") {
        Some(max) if max > NO_MAXIMUM => {
            let (low, high) = ordered_bounds(min, max);
            messages::condition_bits_between(low, high).into()
        }
        _ => messages::condition_bits_at_least(min).into(),
    }
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let bits = match event
        .payload
        .get(fields::CHEER)
        .and_then(|c| c.get(fields::CHEER_BITS))
        .and_then(|v| v.as_i64())
    {
        Some(b) => b,
        None => return false,
    };

    let min = config.int("min_bits").unwrap_or(1);
    let max = config.int("max_bits").unwrap_or(NO_MAXIMUM);

    if max <= NO_MAXIMUM {
        return bits >= min;
    }
    let (low, high) = ordered_bounds(min, max);
    (low..=high).contains(&bits)
}

fn variables() -> Option<TriggerVariables> {
    Some(
        base_chat_variables()
            .count(CanonicalCount::BitsAmount, cheered_bits)
            .legacy(
                "cheer.bits",
                CanonicalVariable::Count(CanonicalCount::BitsAmount),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_CHEER_MESSAGE,
    category: TriggerCategory::Bits,
    label: "Cheer message",
    summary: "Fires when a chat message contains a bits cheer",
    search_text: "twitch cheer bits chat message min max",
    icon: "diamond",
    kind: event_kinds::CHANNEL_CHAT_MESSAGE,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    chat_event: Some(ChatEventKind::Cheer),
    event_role: Some(EventRole::ChatMessage),
    ..TwitchTriggerSpec::BASE
};

fn cheered_bits(event: &Event) -> i64 {
    event
        .payload
        .get(fields::CHEER)
        .and_then(|cheer| cheer.get(fields::CHEER_BITS))
        .and_then(|value| value.as_i64())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn chat_event(cheer_bits: Option<i64>) -> Event {
        let mut payload = serde_json::json!({
            "user": { "login": "viewer", "id": "123", "roles": [] },
            "message": "cheer100 hi",
        });
        if let Some(bits) = cheer_bits {
            payload["cheer"] = serde_json::json!({ "bits": bits });
        }
        twitch_event("twitch.channel.chat.message", payload)
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::within_open_range(Some(100), 1, -1, true)]
        #[case::no_cheer(None, 1, -1, false)]
        #[case::one_below_min(Some(99), 100, -1, false)]
        #[case::at_min(Some(100), 100, -1, true)]
        #[case::at_max(Some(500), 1, 500, true)]
        #[case::one_above_max(Some(501), 1, 500, false)]
        #[case::negative_max_lifts_upper_bound(Some(1_000_000), 1, -1, true)]
        #[case::zero_max_lifts_upper_bound(Some(1_000_000), 1, 0, true)]
        #[case::zero_max_keeps_min(Some(99), 100, 0, false)]
        #[case::swapped_bounds_inside(Some(300), 500, 100, true)]
        #[case::swapped_bounds_low_end(Some(100), 500, 100, true)]
        #[case::swapped_bounds_high_end(Some(500), 500, 100, true)]
        #[case::swapped_bounds_below(Some(99), 500, 100, false)]
        #[case::swapped_bounds_above(Some(501), 500, 100, false)]
        fn bits_range_admits_cheer_within_bounds(
            #[case] bits: Option<i64>,
            #[case] min_bits: i64,
            #[case] max_bits: i64,
            #[case] fires: bool,
        ) {
            let cfg = config(&[
                ("min_bits", Variant::Int(min_bits)),
                ("max_bits", Variant::Int(max_bits)),
            ]);
            assert_eq!(SPEC.matches_trigger(&cfg, &chat_event(bits)), fires);
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_bits_as_canonical_bits_amount() {
            let stack = SPEC.build_arg_stack(&chat_event(Some(250)));
            assert_eq!(stack.get("bits_amount"), Some(&Variant::Int(250)));
        }
    }
}
