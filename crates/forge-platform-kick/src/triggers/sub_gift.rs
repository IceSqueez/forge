use forge_events::{Event, EventSource};
use forge_registry::ChatEventKind;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, EventFilter,
    KindPlatformContract, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor,
    TriggerVariables,
};
use forge_types::{DeclaredVariable, PlatformId, TriggerConfig, Variant, VariantKind};

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::entity as entity_fields;
use crate::vocabulary::fields::subscription_gift as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct SubGiftDescriptor;

impl TriggerCatalogEntry for SubGiftDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Subscriptions
    }

    fn label(&self) -> &str {
        "Gifted subscriptions"
    }

    fn summary(&self) -> &str {
        "Fires when a viewer gifts subscriptions to the Kick channel"
    }

    fn search_text(&self) -> &str {
        "kick gift sub gifted subscriptions community"
    }

    fn icon_name(&self) -> &str {
        "gift"
    }
}

impl TriggerKindDescriptor for SubGiftDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_SUBSCRIPTION_GIFTS
    }

    fn chat_event(&self) -> Option<ChatEventKind> {
        Some(ChatEventKind::GiftSubscription)
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHANNEL_SUBSCRIPTION_GIFTS.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), gifter_identity)
                .actor(kick_actor(ActorRole::Gifter), gifter_identity)
                .actor(kick_actor(ActorRole::Recipient), first_giftee_identity)
                .count(CanonicalCount::GiftCount, |event| {
                    payload_read::number(event, fields::COUNT)
                })
                .sub_tier(|event| payload_read::text(event, fields::TIER))
                .event_specific(
                    DeclaredVariable {
                        name: variables::gift::RECIPIENTS.to_owned(),
                        kind: VariantKind::Array,
                        synthesis: None,
                    },
                    recipient_logins,
                )
                .legacy(
                    variables::legacy::GIFTER_USERNAME,
                    CanonicalVariable::actor(ActorRole::Gifter, ActorSlot::Login),
                )
                .legacy(
                    variables::legacy::COUNT,
                    CanonicalVariable::Count(CanonicalCount::GiftCount),
                )
                .legacy(variables::legacy::TIER, CanonicalVariable::SubTier),
        )
    }
}

fn gifter_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::GIFTER))
}

fn giftees(event: &Event) -> &[serde_json::Value] {
    event
        .payload
        .get(fields::GIFTEES)
        .and_then(serde_json::Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn first_giftee_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(giftees(event).first())
}

fn recipient_logins(event: &Event) -> Variant {
    Variant::Array(
        giftees(event)
            .iter()
            .filter_map(|giftee| giftee.get(entity_fields::USERNAME))
            .filter_map(serde_json::Value::as_str)
            .map(|login| Variant::String(login.to_owned()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use rstest::rstest;
    use serde_json::json;

    fn gift_event(payload: serde_json::Value) -> Event {
        Event::new(
            EventSource::Kick,
            "kick.channel.subscription.gifts",
            payload,
        )
    }

    fn batch_of_three() -> Event {
        gift_event(json!({
            "gifter": { "id": 200, "username": "generous_viewer" },
            "giftees": [
                { "id": null, "username": "user_a" },
                { "id": null, "username": "user_b" },
                { "id": null, "username": "user_c" }
            ],
            "count": 3,
            "tier": "tier1"
        }))
    }

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::user_id("user_id", "200")]
        #[case::user_login("user_login", "generous_viewer")]
        #[case::gifter_id("gifter_id", "200")]
        #[case::gifter_login("gifter_login", "generous_viewer")]
        #[case::recipient_login("recipient_login", "user_a")]
        #[case::sub_tier("sub_tier", "tier1")]
        fn publishes_gifter_as_principal_with_first_giftee_as_recipient(
            #[case] name: &str,
            #[case] value: &str,
        ) {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_of_three());
            assert_eq!(stack.get(name), Some(&Variant::String(value.to_owned())));
        }

        #[test]
        fn publishes_gift_count() {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_of_three());
            assert_eq!(stack.get("gift_count"), Some(&Variant::Int(3)));
        }

        #[test]
        fn keeps_empty_recipient_id_beside_login() {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_of_three());
            assert_eq!(
                (stack.get("recipient_id"), stack.get("recipient_name")),
                (
                    Some(&Variant::String(String::new())),
                    Some(&Variant::String("user_a".to_owned()))
                )
            );
        }
    }

    mod missing_giftees {
        use super::*;

        fn batch_with(giftees: serde_json::Value) -> Event {
            gift_event(json!({
                "gifter": { "id": 200, "username": "generous_viewer" },
                "giftees": giftees,
                "count": 1,
                "tier": "tier1"
            }))
        }

        #[rstest]
        #[case::empty_list(json!([]))]
        #[case::null(json!(null))]
        #[case::object(json!({}))]
        #[case::string(json!("user_a"))]
        fn name_no_recipient(
            #[case] giftees: serde_json::Value,
            #[values("recipient_id", "recipient_login", "recipient_name")] slot: &str,
        ) {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_with(giftees));
            assert_eq!(stack.get(slot), Some(&Variant::String(String::new())));
        }

        #[rstest]
        #[case::empty_list(json!([]))]
        #[case::null(json!(null))]
        #[case::object(json!({}))]
        #[case::string(json!("user_a"))]
        fn list_no_recipients(#[case] giftees: serde_json::Value) {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_with(giftees));
            assert_eq!(stack.get("recipients").cloned(), logins(&[]));
        }
    }

    fn recipient_logins_of(giftees: serde_json::Value) -> Option<Variant> {
        SubGiftDescriptor
            .build_arg_stack(&gift_event(json!({ "giftees": giftees })))
            .get("recipients")
            .cloned()
    }

    fn logins(names: &[&str]) -> Option<Variant> {
        Some(Variant::Array(
            names
                .iter()
                .map(|name| Variant::String((*name).to_owned()))
                .collect(),
        ))
    }

    mod recipients {
        use super::*;

        #[test]
        fn lists_giftees_in_wire_order() {
            let stack = SubGiftDescriptor.build_arg_stack(&batch_of_three());

            assert_eq!(
                stack.get("recipients").cloned(),
                logins(&["user_a", "user_b", "user_c"])
            );
        }

        #[test]
        fn skips_entries_without_string_login() {
            assert_eq!(
                recipient_logins_of(json!([
                    null,
                    42,
                    "bare_string",
                    [],
                    { "id": 1 },
                    { "username": null },
                    { "username": 7 },
                    { "username": "user_a" }
                ])),
                logins(&["user_a"])
            );
        }

        #[test]
        fn keeps_template_like_login_as_text() {
            assert_eq!(
                recipient_logins_of(json!([{ "username": "%gifter_login%<script>" }])),
                logins(&["%gifter_login%<script>"])
            );
        }
    }

    mod gift_count {
        use super::*;

        #[rstest]
        #[case::null_count(json!({ "count": null }), "gift_count")]
        #[case::null_count_legacy(json!({ "count": null }), "count")]
        #[case::absent_count(json!({}), "gift_count")]
        #[case::absent_count_legacy(json!({}), "count")]
        fn defaults_to_one(#[case] payload: serde_json::Value, #[case] name: &str) {
            let stack = SubGiftDescriptor.build_arg_stack(&gift_event(payload));
            assert_eq!(stack.get(name), Some(&Variant::Int(1)));
        }
    }
}
