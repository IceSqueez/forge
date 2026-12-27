use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, FormField, SubActionConfigExt,
    TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, SynthesisHint, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::guest_star as guest_star_fields;

const ANY_STATE: &str = "any";

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert(
        "state_filter".to_owned(),
        Variant::String(ANY_STATE.to_owned()),
    );
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![FormField::Select {
        key: "state_filter",
        label: "Guest state",
        options: &[
            ANY_STATE,
            "invited",
            "accepted",
            "ready",
            "backstage",
            "live",
            "removed",
        ],
    }]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    match config.get("state_filter").and_then(Variant::as_str) {
        None | Some("") | Some(ANY_STATE) => messages::CONDITION_ANY_STATE.into(),
        Some(state) => messages::condition_state(state).into(),
    }
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let filter = config.str("state_filter").unwrap_or("");

    if filter.is_empty() || filter == ANY_STATE {
        return true;
    }

    let event_state = event
        .payload
        .get(guest_star_fields::STATE)
        .and_then(|v| v.as_str())
        .unwrap_or("");

    event_state.eq_ignore_ascii_case(filter.trim())
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), guest_identity)
            .event_specific(
                DeclaredVariable {
                    name: "guest_star.session_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::text(
                        event,
                        guest_star_fields::SESSION_ID_FIELD,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "guest_star.slot_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::text(event, guest_star_fields::SLOT_ID_FIELD))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "guest_star.state".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| Variant::String(payload_read::text(event, guest_star_fields::STATE)),
            )
            .event_specific(
                DeclaredVariable {
                    name: "host.video_enabled".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| {
                    Variant::Bool(payload_read::nested_flag(
                        event,
                        guest_star_fields::HOST,
                        guest_star_fields::HOST_VIDEO_ENABLED,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "host.audio_enabled".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| {
                    Variant::Bool(payload_read::nested_flag(
                        event,
                        guest_star_fields::HOST,
                        guest_star_fields::HOST_AUDIO_ENABLED,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "host.volume".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt { min: 0, max: 100 }),
                },
                |event| {
                    Variant::Int(payload_read::nested_number(
                        event,
                        guest_star_fields::HOST,
                        guest_star_fields::HOST_VOLUME,
                    ))
                },
            )
            .legacy(
                "guest.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "guest.id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::GUEST_STAR_GUEST_UPDATED,
    category: TriggerCategory::Streams,
    label: "Guest Star guest updated",
    summary: "Fires when a Guest Star guest or slot changes state in the session",
    search_text: "twitch guest star guest update state slot invited accepted ready backstage live removed host video audio volume",
    icon: "star",
    kind: event_kinds::CHANNEL_GUEST_STAR_GUEST_UPDATE,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    ..TwitchTriggerSpec::BASE
};

fn guest_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(guest_star_fields::GUEST),
        guest_star_fields::GUEST_ID,
        guest_star_fields::GUEST_LOGIN,
        guest_star_fields::GUEST_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn update_event(state: &str) -> Event {
        twitch_event(
            "twitch.channel.guest_star_guest.update",
            serde_json::json!({
                "session_id": "sess-7",
                "slot_id": "3",
                "state": state,
                "guest": { "id": "guest-42", "login": "guest_login", "display_name": "GuestName" },
            }),
        )
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::empty(Some(""), true)]
        #[case::any(Some("any"), true)]
        #[case::same_state(Some("live"), true)]
        #[case::upper_case(Some("LIVE"), true)]
        #[case::outer_whitespace(Some(" live\t"), true)]
        #[case::other_state(Some("removed"), false)]
        #[case::state_prefix(Some("liv"), false)]
        #[case::unset(None, true)]
        fn state_filter_admits_matching_state(#[case] filter: Option<&str>, #[case] fires: bool) {
            let cfg = filter.map_or_else(TriggerConfig::new, |filter| {
                config(&[("state_filter", text(filter))])
            });
            assert_eq!(SPEC.matches_trigger(&cfg, &update_event("live")), fires);
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_session_slot_with_guest() {
            let stack = SPEC.build_arg_stack(&update_event("live"));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("guest_star.session_id", text("sess-7")),
                    ("guest_star.slot_id", text("3")),
                    ("guest_star.state", text("live")),
                    ("guest.login", text("guest_login")),
                    ("guest.id", text("guest-42")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
