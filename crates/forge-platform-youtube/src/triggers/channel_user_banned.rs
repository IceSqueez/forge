use forge_events::{Event, EventSource};
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, EventFilter, EventRole, FormField,
    KindPlatformContract, SubActionConfigExt, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerVariables,
};
use forge_types::{
    DeclaredVariable, PlatformId, SynthesisHint, TriggerConfig, UserText, Variant, VariantKind,
};

use super::payload_read::{self, youtube_actor};
use crate::vocabulary::fields::ban as fields;
use crate::vocabulary::{event_kinds, messages, trigger_ids, variables};

const MAX_BAN_SECONDS: i64 = 86_400;
const ANY_BAN: &str = "any";
const PERMANENT_BAN: &str = "permanent";
const TEMPORARY_BAN: &str = "temporary";

pub(crate) struct ChannelUserBannedDescriptor;

impl TriggerCatalogEntry for ChannelUserBannedDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Users
    }

    fn label(&self) -> &str {
        "User banned"
    }

    fn summary(&self) -> &str {
        "Fires when a user is banned (permanent or temporary) from YouTube live chat"
    }

    fn search_text(&self) -> &str {
        "youtube channel user banned timeout temporary permanent moderation"
    }

    fn icon_name(&self) -> &str {
        "user-x"
    }
}

impl TriggerKindDescriptor for ChannelUserBannedDescriptor {
    fn id(&self) -> &str {
        trigger_ids::CHANNEL_USER_BANNED
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::YouTube)
    }

    fn default_config(&self) -> TriggerConfig {
        let mut cfg = TriggerConfig::new();
        cfg.insert(
            "ban_type_filter".to_owned(),
            Variant::String(ANY_BAN.to_owned()),
        );
        cfg
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::Select {
            key: "ban_type_filter",
            label: "Ban type",
            options: &[ANY_BAN, PERMANENT_BAN, TEMPORARY_BAN],
        }]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        match config.get("ban_type_filter").and_then(Variant::as_str) {
            Some(PERMANENT_BAN) => messages::CONDITION_PERMANENT_BAN_ONLY.into(),
            Some(TEMPORARY_BAN) => messages::CONDITION_TEMPORARY_TIMEOUT_ONLY.into(),
            _ => messages::CONDITION_ANY_BAN_TYPE.into(),
        }
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::YouTube),
            kind_prefix: Some(event_kinds::CHANNEL_USER_BANNED.to_owned()),
        }
    }

    fn event_role(&self) -> Option<EventRole> {
        Some(EventRole::RestrictionChange)
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        let filter = config.str("ban_type_filter").unwrap_or(ANY_BAN);

        match filter {
            PERMANENT_BAN => ban_type(event) == PERMANENT_BAN,
            TEMPORARY_BAN => ban_type(event) == TEMPORARY_BAN,
            _ => true,
        }
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(youtube_actor(ActorRole::Principal), target_identity)
                .actor(youtube_actor(ActorRole::Moderator), moderator_identity)
                .event_specific(
                    DeclaredVariable {
                        name: variables::ban::TYPE.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| Variant::String(ban_type(event)),
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::ban::DURATION_SECONDS.to_owned(),
                        kind: VariantKind::Int,
                        synthesis: Some(SynthesisHint::BoundedInt {
                            min: 0,
                            max: MAX_BAN_SECONDS,
                        }),
                    },
                    |event| Variant::Int(payload_read::number(event, fields::DURATION_SECONDS)),
                )
                .legacy(
                    variables::ban::TARGET_DISPLAY_NAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
                )
                .legacy(
                    variables::ban::TARGET_CHANNEL_ID,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
                )
                .legacy(
                    variables::ban::MODERATOR_CHANNEL_ID,
                    CanonicalVariable::actor(ActorRole::Moderator, ActorSlot::Id),
                )
                .legacy(
                    variables::ban::MODERATOR_DISPLAY_NAME,
                    CanonicalVariable::actor(ActorRole::Moderator, ActorSlot::Name),
                ),
        )
    }
}

fn target_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::TARGET_USER))
}

fn moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::MODERATOR))
}

fn ban_type(event: &Event) -> String {
    let declared = payload_read::text(event, fields::TYPE);
    if declared.is_empty() {
        PERMANENT_BAN.to_owned()
    } else {
        declared
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn ban_event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::YouTube, "youtube.channel.user_banned", payload)
    }

    fn filter_config(ban_type: &str) -> TriggerConfig {
        let mut cfg = TriggerConfig::new();
        cfg.insert(
            "ban_type_filter".to_owned(),
            Variant::String(ban_type.to_owned()),
        );
        cfg
    }

    fn five_minute_timeout() -> Event {
        ban_event(json!({
            "target_user": { "display_name": "Troll", "channel_id": "UCtarget" },
            "moderator": { "channel_id": "UCmod", "display_name": "ModName" },
            "type": "temporary",
            "duration_seconds": 300_i64,
        }))
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_target_as_principal_and_moderator_block() {
            let stack = ChannelUserBannedDescriptor.build_arg_stack(&five_minute_timeout());
            for (name, value) in [
                ("user_id", "UCtarget"),
                ("user_name", "Troll"),
                ("moderator_id", "UCmod"),
                ("moderator_name", "ModName"),
                ("ban.type", "temporary"),
            ] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String(value.to_owned())),
                    "'{name}'"
                );
            }
            assert_eq!(stack.get("ban.duration_seconds"), Some(&Variant::Int(300)));
        }

        #[test]
        fn defaults_to_permanent_with_empty_actors_when_payload_is_empty() {
            let stack = ChannelUserBannedDescriptor.build_arg_stack(&ban_event(json!({})));
            assert_eq!(
                stack.get("ban.type"),
                Some(&Variant::String("permanent".to_owned()))
            );
            assert_eq!(stack.get("ban.duration_seconds"), Some(&Variant::Int(0)));
            for name in ["user_id", "user_name", "moderator_id", "moderator_name"] {
                assert_eq!(
                    stack.get(name),
                    Some(&Variant::String(String::new())),
                    "'{name}'"
                );
            }
        }
    }

    mod ban_type_filter {
        use super::*;

        #[rstest]
        #[case::permanent_matches_permanent(Some("permanent"), Some("permanent"), true)]
        #[case::permanent_rejects_temporary(Some("permanent"), Some("temporary"), false)]
        #[case::permanent_accepts_missing_type(Some("permanent"), None, true)]
        #[case::temporary_matches_temporary(Some("temporary"), Some("temporary"), true)]
        #[case::temporary_rejects_permanent(Some("temporary"), Some("permanent"), false)]
        #[case::temporary_rejects_missing_type(Some("temporary"), None, false)]
        #[case::any_accepts_permanent(Some("any"), Some("permanent"), true)]
        #[case::any_accepts_temporary(Some("any"), Some("temporary"), true)]
        #[case::any_accepts_missing_type(Some("any"), None, true)]
        #[case::unset_accepts_temporary(None, Some("temporary"), true)]
        #[case::unset_accepts_missing_type(None, None, true)]
        fn admits_matching_type(
            #[case] filter: Option<&str>,
            #[case] wire_type: Option<&str>,
            #[case] expected: bool,
        ) {
            let cfg = filter.map_or_else(TriggerConfig::new, filter_config);
            let event = wire_type.map_or_else(
                || ban_event(json!({})),
                |wire| ban_event(json!({ "type": wire })),
            );
            assert_eq!(
                ChannelUserBannedDescriptor.matches_trigger(&cfg, &event),
                expected
            );
        }
    }
}
