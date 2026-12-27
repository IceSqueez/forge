use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::ChatEventKind;
use forge_registry::{
    ActorIdentity, ActorRole, CanonicalCount, CanonicalVariable, FormField, SubActionConfigExt,
    TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::support as fields;

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert("min_bits".to_owned(), Variant::Int(0));
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![FormField::Integer {
        key: "min_bits",
        label: "Minimum bits",
        min: 0,
        max: i64::MAX,
    }]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    let min_bits = match config.get("min_bits") {
        Some(Variant::Int(n)) => *n,
        _ => 0,
    };
    messages::condition_bits_at_least(min_bits).into()
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let min_bits = config.int("min_bits").unwrap_or(0);

    let bits = event
        .payload
        .get(fields::BITS)
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    bits >= min_bits
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), cheerer_identity)
            .message_text(cheer_message)
            .count(CanonicalCount::BitsAmount, |event| {
                payload_read::number(event, fields::BITS)
            })
            .event_specific(
                DeclaredVariable {
                    name: "cheer_is_anonymous".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| Variant::Bool(payload_read::flag(event, fields::IS_ANONYMOUS)),
            )
            .legacy("cheer_message", CanonicalVariable::MessageText),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SUPPORT_CHEER,
    category: TriggerCategory::Bits,
    label: "Cheer",
    summary: "Fires on a bits cheer event",
    search_text: "twitch cheer bits donation anonymous",
    icon: "diamond",
    kind: event_kinds::CHANNEL_CHEER,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    chat_event: Some(ChatEventKind::Cheer),
    ..TwitchTriggerSpec::BASE
};

fn cheerer_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::USER),
        fields::USER_ID,
        fields::USER_LOGIN,
        fields::USER_DISPLAY_NAME,
    )
}

fn cheer_message(event: &Event) -> String {
    payload_read::text(event, fields::MESSAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn cheer_event(bits: i64) -> Event {
        twitch_event(
            "twitch.channel.cheer",
            serde_json::json!({
                "bits": bits,
                "message": "PogChamp PogChamp PogChamp",
                "is_anonymous": false,
                "user": { "id": "555", "login": "cheerer", "display_name": "Cheerer" }
            }),
        )
    }

    fn min_bits(min_bits: i64) -> TriggerConfig {
        config(&[("min_bits", Variant::Int(min_bits))])
    }

    #[test]
    fn condition_display_shows_bits_threshold() {
        assert_eq!(
            SPEC.condition_display(&min_bits(100)),
            messages::condition_bits_at_least(100).into()
        );
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::at_threshold(100, 100, true)]
        #[case::above_threshold(100, 500, true)]
        #[case::below_threshold(100, 50, false)]
        #[case::zero_threshold(0, 1, true)]
        fn min_bits_admits_cheer_at_or_above(
            #[case] threshold: i64,
            #[case] bits: i64,
            #[case] fires: bool,
        ) {
            assert_eq!(
                SPEC.matches_trigger(&min_bits(threshold), &cheer_event(bits)),
                fires
            );
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_cheerer_bits_with_message() {
            let stack = SPEC.build_arg_stack(&cheer_event(200));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("555")),
                    ("user_name", text("Cheerer")),
                    ("user_login", text("cheerer")),
                    ("user_platform", text("twitch")),
                    ("message_text", text("PogChamp PogChamp PogChamp")),
                    ("bits_amount", Variant::Int(200)),
                    ("cheer_is_anonymous", Variant::Bool(false)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
