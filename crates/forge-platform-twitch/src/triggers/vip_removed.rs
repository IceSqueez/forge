use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorIdentity, ActorRole, TriggerCategory, TriggerVariables};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::vip as vip_fields;

fn variables() -> Option<TriggerVariables> {
    Some(TriggerVariables::new().actor(twitch_actor(ActorRole::Principal), affected_user_identity))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_VIP_REMOVED,
    category: TriggerCategory::Moderation,
    label: "VIP removed",
    summary: "Fires when VIP status is revoked from a viewer",
    search_text: "twitch vip removed revoked unvip diamond moderation",
    icon: "diamond-off",
    kind: event_kinds::CHANNEL_VIP_REMOVE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn affected_user_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(vip_fields::USER),
        vip_fields::USER_ID,
        vip_fields::USER_LOGIN,
        vip_fields::USER_DISPLAY_NAME,
    )
}
