use forge_events::{Event, EventSource};
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, EventFilter, KindPlatformContract,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
};
use forge_types::PlatformId;
use forge_types::TriggerConfig;

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::chat as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct MessageDeletedDescriptor;

impl TriggerCatalogEntry for MessageDeletedDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Chat
    }

    fn label(&self) -> &str {
        "Message deleted"
    }

    fn summary(&self) -> &str {
        "Fires when a moderator deletes a chat message in Kick"
    }

    fn search_text(&self) -> &str {
        "kick message deleted removed moderated chat"
    }

    fn icon_name(&self) -> &str {
        "trash"
    }
}

impl TriggerKindDescriptor for MessageDeletedDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHAT_MESSAGE_DELETED
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::CHAT_MESSAGE_DELETED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), deleted_by_identity)
                .chat_message_id(|event| payload_read::text(event, fields::MESSAGE_ID))
                .legacy(
                    variables::legacy::DELETED_BY_ID,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
                ),
        )
    }
}

fn deleted_by_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::DELETED_BY))
}

#[cfg(test)]
mod tests {
    use super::*;

    use forge_types::Variant;
    use serde_json::json;

    fn deletion_by_named_moderator() -> Event {
        Event::new(
            EventSource::Kick,
            "kick.chat.message.deleted",
            json!({
                "message_id": "msg-uuid-999",
                "deleted_by": { "id": 5, "username": "the_mod" }
            }),
        )
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_deleter_as_principal() {
            let stack = MessageDeletedDescriptor.build_arg_stack(&deletion_by_named_moderator());
            let names = [
                "user_id",
                "user_login",
                "user_name",
                "message_id",
                "chat.message_id",
            ];

            assert_eq!(
                names.map(|name| stack.get(name).cloned()),
                ["5", "the_mod", "the_mod", "msg-uuid-999", "msg-uuid-999"]
                    .map(|value| Some(Variant::String(value.to_owned())))
            );
        }

        #[test]
        fn sets_only_message_id_with_deleter() {
            let published: Vec<String> = MessageDeletedDescriptor
                .build_arg_stack(&deletion_by_named_moderator())
                .snapshot()
                .into_keys()
                .collect();
            assert_eq!(
                published,
                vec![
                    "chat.message_id".to_owned(),
                    "deleted_by_id".to_owned(),
                    "message_id".to_owned(),
                    "user_id".to_owned(),
                    "user_login".to_owned(),
                    "user_name".to_owned(),
                    "user_platform".to_owned(),
                ]
            );
        }
    }
}
