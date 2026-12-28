use forge_events::{Event, EventSource};
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, EventFilter, KindPlatformContract,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
};
use forge_types::{DeclaredVariable, PlatformId, TriggerConfig, Variant, VariantKind};

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::reward as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct RewardRedeemedDescriptor;

impl TriggerCatalogEntry for RewardRedeemedDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::ChannelPoints
    }

    fn label(&self) -> &str {
        "Reward redeemed"
    }

    fn summary(&self) -> &str {
        "Fires when a viewer redeems a Kick channel reward"
    }

    fn search_text(&self) -> &str {
        "kick reward redeem channel points redemption gift viewer"
    }

    fn icon_name(&self) -> &str {
        "gift"
    }
}

impl TriggerKindDescriptor for RewardRedeemedDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_REWARD_REDEMPTION_UPDATED
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHANNEL_REWARD_REDEMPTION_UPDATED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), redeemer_identity)
                .message_text(|event| payload_read::text(event, fields::USER_INPUT))
                .event_specific(
                    DeclaredVariable {
                        name: variables::reward::REDEMPTION_ID.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| Variant::String(payload_read::text(event, fields::ID)),
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::reward::REWARD_ID.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| {
                        Variant::String(payload_read::nested_text(
                            event.payload.get(fields::REWARD),
                            fields::ID,
                        ))
                    },
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::reward::REWARD_TITLE.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| {
                        Variant::String(payload_read::nested_text(
                            event.payload.get(fields::REWARD),
                            fields::REWARD_TITLE,
                        ))
                    },
                )
                .legacy(
                    variables::legacy::USERNAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
                )
                .legacy(
                    variables::legacy::USER_INPUT,
                    CanonicalVariable::MessageText,
                ),
        )
    }
}

fn redeemer_identity(event: &Event) -> ActorIdentity {
    payload_read::identity_keyed(
        event.payload.get(fields::REDEEMER),
        fields::REDEEMER_USER_ID,
        fields::REDEEMER_USERNAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    fn redemption_event(payload: serde_json::Value) -> Event {
        Event::new(
            EventSource::Kick,
            "kick.channel.reward.redemption.updated",
            payload,
        )
    }

    fn redemption_with_note() -> Event {
        redemption_event(json!({
            "id": "rdm-1",
            "reward": { "id": "rwd-2", "title": "Hydrate" },
            "redeemer": { "user_id": 123, "username": "v" },
            "user_input": "drink up"
        }))
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn reads_official_api_key_names() {
            let stack = RewardRedeemedDescriptor.build_arg_stack(&redemption_with_note());
            let names = [
                "user_id",
                "user_login",
                "redemption_id",
                "reward_id",
                "reward_title",
            ];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                ["123", "v", "rdm-1", "rwd-2", "Hydrate"]
                    .map(|value| Some(Variant::String(value.to_owned())))
            );
        }

        #[test]
        fn publishes_user_input_as_message_text() {
            let stack = RewardRedeemedDescriptor.build_arg_stack(&redemption_with_note());
            assert_eq!(
                stack.get("message_text"),
                Some(&Variant::String("drink up".to_owned()))
            );
        }

        fn anonymous_redemption() -> Event {
            redemption_event(json!({
                "id": "rdm-9",
                "reward": { "id": "rwd-9", "title": "Anonymous reward" },
                "user_input": ""
            }))
        }

        #[test]
        fn leaves_redeemer_empty_when_absent() {
            let stack = RewardRedeemedDescriptor.build_arg_stack(&anonymous_redemption());
            let names = ["user_id", "user_login", "user_name", "message_text"];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                [(); 4].map(|()| Some(Variant::String(String::new())))
            );
        }

        #[test]
        fn keeps_reward_id_when_redeemer_is_absent() {
            let stack = RewardRedeemedDescriptor.build_arg_stack(&anonymous_redemption());
            assert_eq!(
                stack.get("reward_id"),
                Some(&Variant::String("rwd-9".to_owned()))
            );
        }
    }
}
