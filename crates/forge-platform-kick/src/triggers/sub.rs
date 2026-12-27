use forge_events::{Event, EventSource};
use forge_registry::ChatEventKind;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, EventFilter,
    KindPlatformContract, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor,
    TriggerVariables,
};
use forge_types::PlatformId;
use forge_types::TriggerConfig;

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::subscription as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct SubDescriptor;

impl TriggerCatalogEntry for SubDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Subscriptions
    }

    fn label(&self) -> &str {
        "Subscription"
    }

    fn summary(&self) -> &str {
        "Fires when a viewer subscribes to the Kick channel"
    }

    fn search_text(&self) -> &str {
        "kick subscription new sub supporter tier"
    }

    fn icon_name(&self) -> &str {
        "star"
    }
}

impl TriggerKindDescriptor for SubDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_SUBSCRIBED
    }

    fn chat_event(&self) -> Option<ChatEventKind> {
        Some(ChatEventKind::Subscription)
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHANNEL_SUBSCRIBED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), subscriber_identity)
                .count(CanonicalCount::SubCumulativeMonths, |event| {
                    payload_read::number(event, fields::MONTHS)
                })
                .sub_tier(|event| payload_read::text(event, fields::TIER))
                .legacy(
                    variables::legacy::USERNAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
                )
                .legacy(
                    variables::legacy::MONTHS,
                    CanonicalVariable::Count(CanonicalCount::SubCumulativeMonths),
                )
                .legacy(variables::legacy::TIER, CanonicalVariable::SubTier),
        )
    }
}

fn subscriber_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::SUBSCRIBER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_types::Variant;

    use rstest::rstest;
    use serde_json::json;

    fn third_month_subscription() -> Event {
        Event::new(
            EventSource::Kick,
            "kick.channel.subscribed",
            json!({
                "subscriber": { "id": 123, "username": "new_subscriber" },
                "months": 3,
                "tier": "tier1"
            }),
        )
    }

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::user_id("user_id", Variant::String("123".to_owned()))]
        #[case::user_login("user_login", Variant::String("new_subscriber".to_owned()))]
        #[case::sub_tier("sub_tier", Variant::String("tier1".to_owned()))]
        #[case::sub_cumulative_months("sub_cumulative_months", Variant::Int(3))]
        fn publishes_subscription_details(#[case] name: &str, #[case] value: Variant) {
            let stack = SubDescriptor.build_arg_stack(&third_month_subscription());
            assert_eq!(stack.get(name), Some(&value));
        }
    }
}
