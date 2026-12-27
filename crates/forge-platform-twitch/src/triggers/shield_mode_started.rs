use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::shield as shield_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(
                twitch_actor(ActorRole::Principal),
                shield_moderator_identity,
            )
            .actor(
                twitch_actor(ActorRole::Moderator),
                shield_moderator_identity,
            )
            .event_specific_optional(
                DeclaredVariable {
                    name: "started_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| payload_read::timestamp(event, shield_fields::STARTED_AT),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_SHIELD_MODE_STARTED,
    category: TriggerCategory::Moderation,
    label: "Shield mode started",
    summary: "Fires when a moderator activates shield mode in the channel",
    search_text: "twitch shield mode protection moderation started activated",
    icon: "shield",
    kind: event_kinds::CHANNEL_SHIELD_MODE_BEGIN,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn shield_moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(shield_fields::MODERATOR),
        shield_fields::MODERATOR_ID,
        shield_fields::MODERATOR_LOGIN,
        shield_fields::MODERATOR_DISPLAY_NAME,
    )
}
