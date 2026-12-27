use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{ActorRole, EventRole, TriggerCategory, TriggerVariables};
use forge_types::{DeclaredVariable, TriggerConfig, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::moderation as fields;

fn matches(_config: &TriggerConfig, event: &Event) -> bool {
    event
        .payload
        .get(fields::IS_PERMANENT)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(
                twitch_actor(ActorRole::Principal),
                payload_read::moderated_user_identity,
            )
            .actor(
                twitch_actor(ActorRole::Moderator),
                payload_read::acting_moderator_identity,
            )
            .event_specific(
                DeclaredVariable {
                    name: "reason".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, fields::REASON)),
            )
            .event_specific_optional(
                DeclaredVariable {
                    name: "banned_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| payload_read::timestamp(event, fields::BANNED_AT),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_BAN,
    category: TriggerCategory::Moderation,
    label: "User banned (permanent)",
    summary: "Fires when a viewer is permanently banned from the channel",
    search_text: "twitch ban banned permanent moderation",
    icon: "ban",
    kind: event_kinds::CHANNEL_BAN,
    variables,
    matches,
    event_role: Some(EventRole::RestrictionChange),
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::channel_timeout::SPEC as CHANNEL_TIMEOUT;
    use crate::triggers::test_fixtures::{published, stack_of, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    mod routing {
        use super::*;

        #[rstest]
        #[case::permanent(Some(true), (true, false))]
        #[case::temporary(Some(false), (false, true))]
        #[case::flag_missing(None, (false, true))]
        fn is_permanent_flag_picks_ban_or_timeout(
            #[case] is_permanent: Option<bool>,
            #[case] fires_ban_then_timeout: (bool, bool),
        ) {
            let mut payload = serde_json::json!({ "user": { "id": "1", "login": "x" } });
            if let Some(flag) = is_permanent {
                payload["is_permanent"] = serde_json::json!(flag);
            }
            let event = twitch_event("twitch.channel.ban", payload);
            let cfg = TriggerConfig::new();
            assert_eq!(
                (
                    SPEC.matches_trigger(&cfg, &event),
                    CHANNEL_TIMEOUT.matches_trigger(&cfg, &event)
                ),
                fires_ban_then_timeout
            );
        }
    }

    mod arg_stack {
        use super::*;

        fn ban_stack() -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
                    "moderator": { "login": "mod_jane", "display_name": "ModJane" },
                    "reason": "spamming",
                    "ends_at": "2026-06-13T10:10:00Z",
                    "is_permanent": true,
                }),
            )
        }

        #[test]
        fn publishes_user_moderator_with_reason() {
            let (actual, wanted) = published(
                &ban_stack(),
                &[
                    ("user_login", text("viewer_one")),
                    ("user_id", text("777")),
                    ("user_name", text("ViewerOne")),
                    ("moderator_login", text("mod_jane")),
                    ("reason", text("spamming")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn omits_timeout_end() {
            assert_eq!(ban_stack().get("ends_at"), None);
        }
    }
}
