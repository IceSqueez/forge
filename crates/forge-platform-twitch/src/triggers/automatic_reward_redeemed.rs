use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, SynthesisHint, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::automatic_reward as automatic_reward_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), redeemer_identity)
            .event_specific(
                DeclaredVariable {
                    name: "redemption.id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automatic_reward_fields::REDEMPTION,
                        automatic_reward_fields::REDEMPTION_ID,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.type".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automatic_reward_fields::REWARD,
                        automatic_reward_fields::REWARD_TYPE,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.cost".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt {
                        min: 0,
                        max: super::MAX_SYNTHESIZED_COUNT,
                    }),
                },
                |event| {
                    Variant::Int(payload_read::nested_number(
                        event,
                        automatic_reward_fields::REWARD,
                        automatic_reward_fields::REWARD_COST,
                    ))
                },
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_POINTS_AUTOMATIC_REWARD_REDEEMED,
    category: TriggerCategory::ChannelPoints,
    label: "Automatic reward redeemed",
    summary: "Fires when a viewer redeems a built-in automatic channel point reward",
    search_text: "twitch channel points automatic reward redeemed built-in highlight message",
    icon: "star",
    kind: event_kinds::CHANNEL_CHANNEL_POINTS_AUTOMATIC_REWARD_REDEMPTION_ADD,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn redeemer_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(automatic_reward_fields::USER),
        automatic_reward_fields::USER_ID,
        automatic_reward_fields::USER_LOGIN,
        automatic_reward_fields::USER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_redeemer_with_typed_reward() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "redemption": { "id": "redeem-1" },
                    "user": { "id": "42", "login": "viewer_one" },
                    "reward": { "type": "send_highlighted_message", "cost": 300 },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("reward.cost", Variant::Int(300)),
                    ("reward.type", text("send_highlighted_message")),
                    ("redemption.id", text("redeem-1")),
                    ("user_login", text("viewer_one")),
                    ("user_id", text("42")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
