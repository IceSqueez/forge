use forge_events::{Event, EventSource};
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, EventFilter, EventRole,
    KindPlatformContract, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor,
    TriggerVariables,
};
use forge_types::{
    DeclaredVariable, PlatformId, SynthesisHint, TriggerConfig, Variant, VariantKind,
};

use super::payload_read::{self, kick_actor};
use crate::vocabulary::fields::moderation as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

const MAX_BAN_SECONDS: i64 = 1_209_600;

pub(crate) struct BanDescriptor;

impl TriggerCatalogEntry for BanDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Users
    }

    fn label(&self) -> &str {
        "User banned"
    }

    fn summary(&self) -> &str {
        "Fires when a moderator bans a user in Kick chat"
    }

    fn search_text(&self) -> &str {
        "kick ban timeout moderator user removed"
    }

    fn icon_name(&self) -> &str {
        "user-x"
    }
}

impl TriggerKindDescriptor for BanDescriptor {
    fn id(&self) -> &str {
        trigger_ids::MODERATION_BANNED
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::MODERATION_BANNED.to_owned()),
        }
    }

    fn event_role(&self) -> Option<EventRole> {
        Some(EventRole::RestrictionChange)
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .actor(kick_actor(ActorRole::Principal), banned_identity)
                .actor(kick_actor(ActorRole::Moderator), moderator_identity)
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
                .event_specific(
                    DeclaredVariable {
                        name: variables::ban::IS_PERMANENT.to_owned(),
                        kind: VariantKind::Bool,
                        synthesis: None,
                    },
                    |event| Variant::Bool(payload_read::flag(event, fields::IS_PERMANENT)),
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::ban::REASON.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| Variant::String(payload_read::text(event, fields::REASON)),
                )
                .legacy(
                    variables::legacy::BANNED_USER_ID,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
                )
                .legacy(
                    variables::legacy::BANNED_USERNAME,
                    CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
                ),
        )
    }
}

fn banned_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::BANNED_USER))
}

fn moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(event.payload.get(fields::MODERATOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    use rstest::rstest;
    use serde_json::json;

    fn ban_event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::Kick, "kick.moderation.banned", payload)
    }

    fn five_minute_timeout() -> Event {
        ban_event(json!({
            "banned_user": { "id": 77, "username": "bad_actor" },
            "moderator": { "id": 2, "username": "mod" },
            "is_permanent": false,
            "duration_seconds": 300,
            "reason": null
        }))
    }

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::user_id("user_id", "77")]
        #[case::user_login("user_login", "bad_actor")]
        #[case::moderator_id("moderator_id", "2")]
        #[case::moderator_login("moderator_login", "mod")]
        #[case::moderator_platform("moderator_platform", "kick")]
        fn publishes_target_as_principal_beside_moderator_block(
            #[case] name: &str,
            #[case] value: &str,
        ) {
            let stack = BanDescriptor.build_arg_stack(&five_minute_timeout());
            assert_eq!(stack.get(name), Some(&Variant::String(value.to_owned())));
        }

        #[rstest]
        #[case::target("user_name", "bad_actor")]
        #[case::moderator("moderator_name", "mod")]
        fn name_falls_back_to_login_without_display_name(#[case] name: &str, #[case] login: &str) {
            let stack = BanDescriptor.build_arg_stack(&five_minute_timeout());
            assert_eq!(stack.get(name), Some(&Variant::String(login.to_owned())));
        }

        #[rstest]
        #[case::timeout(json!(300), json!("spam"), 300, "spam")]
        #[case::permanent_reads_zero(json!(0), json!(null), 0, "")]
        #[case::two_weeks(json!(1_209_600), json!("raid bot"), 1_209_600, "raid bot")]
        fn publishes_duration_beside_reason(
            #[case] duration: serde_json::Value,
            #[case] reason: serde_json::Value,
            #[case] expected_secs: i64,
            #[case] expected_reason: &str,
        ) {
            let stack = BanDescriptor.build_arg_stack(&ban_event(json!({
                "banned_user": { "id": 77, "username": "bad_actor" },
                "duration_seconds": duration,
                "reason": reason
            })));
            assert_eq!(
                (stack.get("duration_seconds"), stack.get("reason")),
                (
                    Some(&Variant::Int(expected_secs)),
                    Some(&Variant::String(expected_reason.to_owned()))
                )
            );
        }
    }
}
