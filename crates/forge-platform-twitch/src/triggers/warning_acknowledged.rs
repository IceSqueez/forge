use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::warning as warning_fields;

fn variables() -> Option<TriggerVariables> {
    Some(TriggerVariables::new().actor(twitch_actor(ActorRole::Principal), affected_user_identity))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_WARNING_ACKNOWLEDGED,
    category: TriggerCategory::Moderation,
    label: "Warning acknowledged",
    summary: "Fires when a user acknowledges a warning issued by a moderator",
    search_text: "twitch warning acknowledged user moderation",
    icon: "bell-check",
    kind: event_kinds::CHANNEL_WARNING_ACKNOWLEDGE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn affected_user_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(warning_fields::USER),
        warning_fields::USER_ID,
        warning_fields::USER_LOGIN,
        warning_fields::USER_DISPLAY_NAME,
    )
}
