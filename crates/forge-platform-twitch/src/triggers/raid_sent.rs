use super::spec::TwitchTriggerSpec;
use crate::vocabulary::RaidDirection;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, TriggerCategory,
    TriggerVariables,
};
use forge_types::TriggerConfig;

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::raid as fields;

fn matches(_config: &TriggerConfig, event: &Event) -> bool {
    event
        .payload
        .get(fields::DIRECTION)
        .and_then(|v| v.as_str())
        .is_some_and(|d| d == RaidDirection::Sent.as_str())
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), raid_target_identity)
            .count(CanonicalCount::ViewerCount, |event| {
                payload_read::number(event, fields::VIEWER_COUNT)
            })
            .legacy(
                "to_broadcaster_login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "to_broadcaster_id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_RAID_SENT,
    category: TriggerCategory::Raids,
    label: "Raid sent",
    summary: "Fires when you raid another streamer's channel",
    search_text: "twitch raid outgoing send host viewers streamer",
    icon: "sword",
    kind: event_kinds::CHANNEL_RAID,
    variables,
    matches,
    ..TwitchTriggerSpec::BASE
};

fn raid_target_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::TO_BROADCASTER),
        fields::BROADCASTER_ID,
        fields::BROADCASTER_LOGIN,
        fields::BROADCASTER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use forge_types::Variant;

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_target_with_typed_viewer_count() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "direction": "sent",
                    "viewer_count": 37,
                    "to_broadcaster": { "id": "999", "login": "target_chan", "display_name": "TargetChan" }
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("to_broadcaster_login", text("target_chan")),
                    ("to_broadcaster_id", text("999")),
                    ("viewer_count", Variant::Int(37)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
