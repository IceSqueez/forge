use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, FormField, SubActionConfigExt, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::automod as automod_fields;

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert(
        "status_filter".to_owned(),
        Variant::String("any".to_owned()),
    );
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![FormField::Select {
        key: "status_filter",
        label: "Decision status",
        options: &["any", "approved", "denied", "expired"],
    }]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    match config.get("status_filter").and_then(Variant::as_str) {
        None | Some("any") => messages::CONDITION_ANY_STATUS.into(),
        Some(status) => messages::condition_status(status).into(),
    }
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let filter = config.str("status_filter").unwrap_or("any");

    if filter == "any" {
        return true;
    }

    let event_status = event
        .payload
        .get(automod_fields::AUTOMOD)
        .and_then(|a| a.get(automod_fields::STATUS))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    event_status.to_lowercase() == filter
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), updated_author_identity)
            .actor(
                twitch_actor(ActorRole::Moderator),
                automod_moderator_identity,
            )
            .message_text(|event| payload_read::text(event, automod_fields::MESSAGE_TEXT))
            .event_specific(
                DeclaredVariable {
                    name: "automod.message_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::MESSAGE_ID,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.status".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        automod_fields::AUTOMOD,
                        automod_fields::STATUS,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.reason".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, automod_fields::REASON)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "automod.terms_found".to_owned(),
                    kind: VariantKind::Array,
                    synthesis: None,
                },
                |event| {
                    payload_read::nested_text_list(
                        event,
                        automod_fields::BLOCKED_TERM,
                        automod_fields::TERMS_FOUND,
                    )
                },
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::AUTOMOD_MESSAGE_UPDATED,
    category: TriggerCategory::Moderation,
    label: "AutoMod message decision updated",
    summary: "Fires when a moderator approves, denies, or allows a held AutoMod message to expire",
    search_text: "twitch automod message approved denied expired moderator held decision status",
    icon: "shield",
    kind: event_kinds::AUTOMOD_MESSAGE_UPDATE,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    ..TwitchTriggerSpec::BASE
};

fn updated_author_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(automod_fields::USER),
        automod_fields::USER_ID,
        automod_fields::USER_LOGIN,
        automod_fields::USER_DISPLAY_NAME,
    )
}

fn automod_moderator_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(automod_fields::MODERATOR),
        automod_fields::MODERATOR_ID,
        automod_fields::MODERATOR_LOGIN,
        automod_fields::MODERATOR_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn message_event(status: &str) -> Event {
        twitch_event(
            "twitch.automod.message.update",
            serde_json::json!({
                "automod": { "message_id": "msg-77", "status": status },
                "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
                "moderator": { "login": "mod_login" },
            }),
        )
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::any(Some("any"), true)]
        #[case::same_status_lowercase(Some("approved"), true)]
        #[case::denied(Some("denied"), false)]
        #[case::expired(Some("expired"), false)]
        #[case::unset(None, true)]
        fn status_filter_ignores_case(#[case] filter: Option<&str>, #[case] fires: bool) {
            let cfg = filter.map_or_else(TriggerConfig::new, |filter| {
                config(&[("status_filter", text(filter))])
            });
            assert_eq!(
                SPEC.matches_trigger(&cfg, &message_event("Approved")),
                fires
            );
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_status_with_message_id_and_moderator() {
            let stack = SPEC.build_arg_stack(&message_event("Approved"));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("automod.message_id", text("msg-77")),
                    ("automod.status", text("Approved")),
                    ("user_login", text("viewer_one")),
                    ("moderator_login", text("mod_login")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
