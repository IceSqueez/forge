use forge_events::{Event, EventSource};
use forge_registry::ChatEventKind;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, EventFilter, KindPlatformContract,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
};
use forge_types::PlatformId;
use forge_types::TriggerConfig;

use super::payload_read::{self, youtube_actor};
use crate::vocabulary::fields::gift as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct ChannelMemberGiftReceivedDescriptor;

impl TriggerCatalogEntry for ChannelMemberGiftReceivedDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Users
    }

    fn label(&self) -> &str {
        "Gift membership received"
    }

    fn summary(&self) -> &str {
        "Fires when a viewer receives a gifted YouTube channel membership"
    }

    fn search_text(&self) -> &str {
        "youtube member gift received recipient memberships sponsor subscription level"
    }

    fn icon_name(&self) -> &str {
        "gift"
    }
}

impl TriggerKindDescriptor for ChannelMemberGiftReceivedDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_MEMBER_GIFT_RECEIVED
    }

    fn chat_event(&self) -> Option<ChatEventKind> {
        Some(ChatEventKind::MembershipGift)
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::YouTube)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::YouTube),
            kind_prefix: Some(event_kinds::CHANNEL_MEMBER_GIFT_RECEIVED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(youtube_actor(ActorRole::Principal), recipient_identity)
                .actor(youtube_actor(ActorRole::Recipient), recipient_identity)
                .actor(
                    youtube_actor(ActorRole::Gifter),
                    payload_read::gifter_identity,
                )
                .sub_tier(|event| payload_read::text(event, fields::LEVEL_NAME))
                .legacy(variables::gift::LEVEL_NAME, CanonicalVariable::SubTier)
                .legacy(
                    variables::gift::GIFTER_CHANNEL_ID,
                    CanonicalVariable::actor(ActorRole::Gifter, ActorSlot::Id),
                )
                .legacy(
                    variables::gift::GIFTER_DISPLAY_NAME,
                    CanonicalVariable::actor(ActorRole::Gifter, ActorSlot::Name),
                )
                .legacy(
                    variables::gift::RECIPIENT_CHANNEL_ID,
                    CanonicalVariable::actor(ActorRole::Recipient, ActorSlot::Id),
                )
                .legacy(
                    variables::gift::RECIPIENT_DISPLAY_NAME,
                    CanonicalVariable::actor(ActorRole::Recipient, ActorSlot::Name),
                ),
        )
    }
}

fn recipient_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::RECIPIENT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_types::Variant;
    use serde_json::json;

    fn received_event(payload: serde_json::Value) -> Event {
        Event::new(
            EventSource::YouTube,
            "youtube.channel.member_gift_received",
            payload,
        )
    }

    fn poller_payload() -> Event {
        received_event(json!({
            "level_name": "Gold",
            "recipient": { "channel_id": "UCrecipient", "display_name": "LuckyViewer" },
            "gifter": { "channel_id": "UCgifter", "display_name": null },
        }))
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_recipient_as_principal_and_recipient_role() {
            let stack = ChannelMemberGiftReceivedDescriptor.build_arg_stack(&poller_payload());
            for (name, value) in [
                ("user_id", "UCrecipient"),
                ("user_name", "LuckyViewer"),
                ("recipient_id", "UCrecipient"),
                ("recipient_name", "LuckyViewer"),
                ("sub_tier", "Gold"),
            ] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String(value.to_owned())),
                    "'{name}'"
                );
            }
        }

        #[test]
        fn keeps_gifter_id_from_wire() {
            let stack = ChannelMemberGiftReceivedDescriptor.build_arg_stack(&poller_payload());
            assert_eq!(
                stack.get("gifter_id"),
                Some(&Variant::String("UCgifter".to_owned()))
            );
        }

        #[test]
        fn gifter_name_is_empty_when_wire_omits_it() {
            let stack = ChannelMemberGiftReceivedDescriptor.build_arg_stack(&poller_payload());
            assert_eq!(
                stack.get("gifter_name"),
                Some(&Variant::String(String::new()))
            );
        }

        #[test]
        fn actor_slots_are_empty_when_payload_is_empty() {
            let stack =
                ChannelMemberGiftReceivedDescriptor.build_arg_stack(&received_event(json!({})));
            for name in [
                "user_id",
                "user_name",
                "recipient_id",
                "recipient_name",
                "gifter_id",
                "gifter_name",
                "sub_tier",
            ] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String(String::new())),
                    "'{name}'"
                );
            }
        }
    }
}
