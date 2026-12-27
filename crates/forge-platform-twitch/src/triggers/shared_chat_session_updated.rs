use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::shared_chat as shared_chat_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), session_host_identity)
            .event_specific(
                DeclaredVariable {
                    name: "shared_chat.session_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        shared_chat_fields::SHARED_CHAT,
                        shared_chat_fields::SESSION_ID,
                    ))
                },
            )
            .legacy(
                "host_login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "host_id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::SHARED_CHAT_SESSION_UPDATED,
    category: TriggerCategory::Chat,
    label: "Shared Chat session updated",
    summary: "Fires when the active shared chat session the broadcaster's channel is in changes",
    search_text: "twitch shared chat session updated changed host",
    icon: "chat",
    kind: event_kinds::CHANNEL_SHARED_CHAT_UPDATE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn session_host_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(shared_chat_fields::HOST),
        shared_chat_fields::HOST_ID,
        shared_chat_fields::HOST_LOGIN,
        shared_chat_fields::HOST_DISPLAY_NAME,
    )
}
