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
use crate::vocabulary::fields::host as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct HostDescriptor;

impl TriggerCatalogEntry for HostDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Streams
    }

    fn label(&self) -> &str {
        "Channel hosted"
    }

    fn summary(&self) -> &str {
        "Fires when another streamer hosts this Kick channel"
    }

    fn search_text(&self) -> &str {
        "kick host raid streamer hosting channel"
    }

    fn icon_name(&self) -> &str {
        "users"
    }
}

impl TriggerKindDescriptor for HostDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_HOSTED
    }

    fn chat_event(&self) -> Option<ChatEventKind> {
        Some(ChatEventKind::Raid)
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHANNEL_HOSTED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), host_identity)
                .count(CanonicalCount::ViewerCount, |event| {
                    payload_read::number(event, fields::VIEWER_COUNT)
                })
                .legacy(
                    variables::legacy::HOST_USERNAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
                ),
        )
    }
}

fn host_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::HOST))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_types::Variant;

    use serde_json::json;

    fn host_event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::Kick, "kick.channel.hosted", payload)
    }

    fn host_bringing_crowd() -> Event {
        host_event(json!({
            "host": { "id": null, "username": "hosting_channel" },
            "viewer_count": 250
        }))
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn keeps_empty_user_id_beside_login_when_id_is_absent() {
            let stack = HostDescriptor.build_arg_stack(&host_bringing_crowd());
            assert_eq!(
                (stack.get("user_id"), stack.get("user_login")),
                (
                    Some(&Variant::String(String::new())),
                    Some(&Variant::String("hosting_channel".to_owned()))
                )
            );
        }

        #[test]
        fn publishes_viewer_count_as_integer() {
            let stack = HostDescriptor.build_arg_stack(&host_bringing_crowd());
            assert_eq!(stack.get("viewer_count"), Some(&Variant::Int(250)));
        }
    }
}
