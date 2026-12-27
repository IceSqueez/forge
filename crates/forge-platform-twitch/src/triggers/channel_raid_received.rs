use super::spec::TwitchTriggerSpec;
use crate::vocabulary::RaidDirection;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::ChatEventKind;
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
        .is_some_and(|d| d == RaidDirection::Received.as_str())
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), raider_identity)
            .count(CanonicalCount::ViewerCount, raid_viewer_count)
            .legacy(
                "raid_viewer_count",
                CanonicalVariable::Count(CanonicalCount::ViewerCount),
            )
            .legacy(
                "raider_login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "raider_id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            )
            .legacy(
                "raider_display_name",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_RAID_RECEIVED,
    category: TriggerCategory::Raids,
    label: "Raid received",
    summary: "Fires when another streamer raids your channel",
    search_text: "twitch raid incoming host viewers streamer",
    icon: "sword",
    kind: event_kinds::CHANNEL_RAID,
    variables,
    matches,
    chat_event: Some(ChatEventKind::Raid),
    ..TwitchTriggerSpec::BASE
};

fn raider_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::FROM_BROADCASTER),
        fields::BROADCASTER_ID,
        fields::BROADCASTER_LOGIN,
        fields::BROADCASTER_DISPLAY_NAME,
    )
}

fn raid_viewer_count(event: &Event) -> i64 {
    payload_read::number(event, fields::VIEWER_COUNT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::raid_sent::SPEC as RAID_SENT;
    use crate::triggers::test_fixtures::{published, stack_of, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use forge_types::Variant;
    use rstest::rstest;

    mod routing {
        use super::*;

        #[rstest]
        #[case::received(Some("received"), (true, false))]
        #[case::sent(Some("sent"), (false, true))]
        #[case::missing(None, (false, false))]
        fn direction_picks_received_or_sent(
            #[case] direction: Option<&str>,
            #[case] fires_received_then_sent: (bool, bool),
        ) {
            let mut payload = serde_json::json!({ "viewer_count": 5 });
            if let Some(direction) = direction {
                payload["direction"] = serde_json::json!(direction);
            }
            let event = twitch_event("twitch.channel.raid", payload);
            let cfg = TriggerConfig::new();
            assert_eq!(
                (
                    SPEC.matches_trigger(&cfg, &event),
                    RAID_SENT.matches_trigger(&cfg, &event)
                ),
                fires_received_then_sent
            );
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_raider_as_canonical_actor_with_viewer_count() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "direction": "received",
                    "viewer_count": 250,
                    "from_broadcaster": { "id": "666", "login": "big_streamer", "display_name": "BigStreamer" },
                    "to_broadcaster": { "id": "1", "login": "me", "display_name": "Me" },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("666")),
                    ("user_name", text("BigStreamer")),
                    ("user_login", text("big_streamer")),
                    ("user_platform", text("twitch")),
                    ("viewer_count", Variant::Int(250)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
