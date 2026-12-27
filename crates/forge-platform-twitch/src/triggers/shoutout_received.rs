use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, TriggerCategory,
    TriggerVariables,
};
use forge_types::{DeclaredVariable, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::shoutout as shoutout_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(
                twitch_actor(ActorRole::Principal),
                shoutout_channel_identity,
            )
            .count(CanonicalCount::ViewerCount, |event| {
                payload_read::number(event, shoutout_fields::VIEWER_COUNT)
            })
            .event_specific_optional(
                DeclaredVariable {
                    name: "started_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| payload_read::timestamp(event, shoutout_fields::STARTED_AT),
            )
            .legacy(
                "from_broadcaster_login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "from_broadcaster_id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_SHOUTOUT_RECEIVED,
    category: TriggerCategory::Moderation,
    label: "Shoutout received",
    summary: "Fires when another broadcaster gives the channel a shoutout",
    search_text: "twitch shoutout received incoming raid moderation",
    icon: "megaphone",
    kind: event_kinds::CHANNEL_SHOUTOUT_RECEIVE,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn shoutout_channel_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(shoutout_fields::FROM_BROADCASTER),
        shoutout_fields::BROADCASTER_ID,
        shoutout_fields::BROADCASTER_LOGIN,
        shoutout_fields::BROADCASTER_DISPLAY_NAME,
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
        fn publishes_source_with_typed_viewer_count() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "from_broadcaster": { "id": "999", "login": "raider_chan", "display_name": "RaiderChan" },
                    "viewer_count": 7,
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("from_broadcaster_login", text("raider_chan")),
                    ("from_broadcaster_id", text("999")),
                    ("viewer_count", Variant::Int(7)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
