use forge_events::{Event, TypedEvent};
use forge_platform_core::{
    ChatLimits, EndpointSurface, IntegrationDeclaration, TimeoutRange, ViewerAction, ViewerRef,
    ViewerStep,
};
use forge_platform_twitch::vocabulary::SenderFallback;
use forge_types::{IntegrationId, MessageCatalog, PlatformId, Variant};

pub const INTEGRATION_MESSAGE_CATALOGS: &[MessageCatalog] = &[
    forge_platform_twitch::vocabulary::messages::TWITCH_MESSAGES,
    forge_platform_youtube::vocabulary::messages::YOUTUBE_MESSAGES,
    forge_platform_kick::vocabulary::messages::KICK_MESSAGES,
    forge_obs::vocabulary::messages::OBS_MESSAGES,
    forge_vtube::vocabulary::messages::VTUBE_MESSAGES,
    forge_midi::vocabulary::messages::MIDI_MESSAGES,
    forge_hotkey::vocabulary::messages::HOTKEY_MESSAGES,
    forge_discord::vocabulary::messages::DISCORD_MESSAGES,
    forge_platform_core::TEST_DONATION_MESSAGES,
    forge_donatello::DONATELLO_MESSAGES,
    forge_monobank::MONOBANK_MESSAGES,
];

pub fn declarations() -> [IntegrationDeclaration; 10] {
    [
        forge_platform_twitch::TWITCH_INTEGRATION,
        forge_platform_youtube::YOUTUBE_INTEGRATION,
        forge_platform_kick::KICK_INTEGRATION,
        forge_donatello::DONATELLO_INTEGRATION,
        forge_monobank::MONOBANK_INTEGRATION,
        forge_obs::OBS_INTEGRATION,
        forge_vtube::VTUBE_INTEGRATION,
        forge_discord::DISCORD_INTEGRATION,
        forge_midi::MIDI_INTEGRATION,
        forge_hotkey::HOTKEY_INTEGRATION,
    ]
}

pub const fn chat_limits(platform: PlatformId) -> ChatLimits {
    match platform {
        PlatformId::Twitch => forge_platform_twitch::TWITCH_CHAT_LIMITS,
        PlatformId::YouTube => forge_platform_youtube::YOUTUBE_CHAT_LIMITS,
        PlatformId::Kick => forge_platform_kick::KICK_CHAT_LIMITS,
    }
}

pub const fn event_relay_consumer(platform: PlatformId) -> &'static str {
    match platform {
        PlatformId::Twitch => "twitch_event_relay",
        PlatformId::YouTube => "youtube_event_relay",
        PlatformId::Kick => "kick_event_relay",
    }
}

pub fn event_relay_platform(consumer: &str) -> Option<PlatformId> {
    PlatformId::ALL
        .into_iter()
        .find(|platform| event_relay_consumer(*platform) == consumer)
}

pub const fn loopback_authorize_endpoint(platform: PlatformId) -> &'static str {
    match platform {
        PlatformId::YouTube => forge_platform_youtube::GOOGLE_AUTHORIZE_ENDPOINT,
        PlatformId::Kick => forge_platform_kick::KICK_AUTHORIZE_ENDPOINT,
        PlatformId::Twitch => "",
    }
}

pub fn viewer_step(
    platform: PlatformId,
    viewer: ViewerRef<'_>,
    action: &ViewerAction,
) -> Option<ViewerStep> {
    match platform {
        PlatformId::Twitch => forge_platform_twitch::viewer_step(viewer, action),
        PlatformId::YouTube => forge_platform_youtube::viewer_step(viewer, action),
        PlatformId::Kick => forge_platform_kick::viewer_step(viewer, action),
    }
}

pub fn reply_step(
    platform: PlatformId,
    parent_message_id: &str,
    message: &str,
) -> Option<ViewerStep> {
    use forge_platform_twitch::vocabulary::{config_keys, sub_action_ids};
    match platform {
        PlatformId::Twitch => Some(ViewerStep::new(
            sub_action_ids::CHAT_REPLY,
            [
                (
                    config_keys::MESSAGE.to_owned(),
                    Variant::String(message.to_owned()),
                ),
                (
                    config_keys::PARENT_MESSAGE_ID.to_owned(),
                    Variant::String(parent_message_id.to_owned()),
                ),
            ],
        )),
        PlatformId::YouTube | PlatformId::Kick => None,
    }
}

pub fn is_sender_fallback(event: &Event) -> bool {
    event.kind == SenderFallback::KIND && SenderFallback::from_event(event).is_some()
}

pub const fn timeout_range(platform: PlatformId) -> TimeoutRange {
    match platform {
        PlatformId::Twitch => forge_platform_twitch::TWITCH_TIMEOUT_RANGE,
        PlatformId::YouTube => forge_platform_youtube::YOUTUBE_TIMEOUT_RANGE,
        PlatformId::Kick => forge_platform_kick::KICK_TIMEOUT_RANGE,
    }
}

pub fn endpoint_surfaces() -> Vec<EndpointSurface> {
    [
        forge_platform_twitch::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_platform_kick::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_platform_youtube::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_donatello::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_monobank::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_discord::endpoint_surfaces::ENDPOINT_SURFACES,
        forge_emotes::endpoint_surfaces::ENDPOINT_SURFACES,
    ]
    .concat()
}

pub fn declaration_of(id: &IntegrationId) -> Option<IntegrationDeclaration> {
    declarations()
        .into_iter()
        .find(|declaration| &declaration.id == id)
}

#[cfg(test)]
mod tests {
    use forge_types::PlatformId;
    use rstest::rstest;

    mod endpoint_surfaces {
        use std::collections::BTreeSet;

        use forge_platform_core::{EndpointRefusal, PlatformEndpoints, PlatformError};

        use super::super::endpoint_surfaces;

        #[test]
        fn env_vars_are_distinct() {
            let surfaces = endpoint_surfaces();
            let variables: BTreeSet<&str> = surfaces.iter().map(|s| s.env_var()).collect();
            assert_eq!(variables.len(), surfaces.len());
        }

        #[test]
        fn refuses_override_of_other_scheme() {
            for surface in endpoint_surfaces() {
                let is_socket = surface.env_var().contains("_WS_");
                let wrong_scheme = if is_socket {
                    "http://127.0.0.1"
                } else {
                    "ws://127.0.0.1"
                };
                let result = PlatformEndpoints::resolve(&[surface], |_| Some(wrong_scheme.into()));
                assert!(
                    matches!(
                        result,
                        Err(PlatformError::EndpointOverrideRefused {
                            reason: EndpointRefusal::SchemeMismatch,
                            ..
                        })
                    ),
                    "{}",
                    surface.env_var()
                );
            }
        }
    }

    mod viewer_step_timeout {
        use forge_platform_core::{ViewerAction, ViewerRef};

        use super::super::{timeout_range, viewer_step};
        use super::*;

        fn builds(platform: PlatformId, seconds: i64) -> bool {
            let viewer = ViewerRef {
                name: "Alice",
                viewer_id: Some("555"),
            };
            viewer_step(platform, viewer, &ViewerAction::Timeout { seconds }).is_some()
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        fn builds_at_reported_max(#[case] platform: PlatformId) {
            assert!(builds(platform, timeout_range(platform).max_seconds()));
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        fn refused_one_past_reported_max(#[case] platform: PlatformId) {
            assert!(!builds(platform, timeout_range(platform).max_seconds() + 1));
        }
    }

    mod reply_step {
        use forge_platform_core::ViewerStep;
        use forge_platform_twitch::vocabulary::{config_keys, sub_action_ids};
        use forge_types::Variant;

        use super::super::{chat_limits, reply_step};
        use super::*;

        #[test]
        fn twitch_sends_message_to_parent() {
            assert_eq!(
                reply_step(PlatformId::Twitch, "parent-7", "hello there"),
                Some(ViewerStep::new(
                    sub_action_ids::CHAT_REPLY,
                    [
                        (
                            config_keys::MESSAGE.to_owned(),
                            Variant::String("hello there".to_owned()),
                        ),
                        (
                            config_keys::PARENT_MESSAGE_ID.to_owned(),
                            Variant::String("parent-7".to_owned()),
                        ),
                    ],
                ))
            );
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        fn exists_where_chat_offers_replies(#[case] platform: PlatformId) {
            assert_eq!(
                reply_step(platform, "parent", "hi").is_some(),
                chat_limits(platform).replies_to_messages
            );
        }
    }

    mod is_sender_fallback {
        use forge_events::{Event, EventSource, TypedEvent};
        use forge_platform_twitch::vocabulary::{FallbackLevel, SenderFallback};
        use serde_json::{Value, json};

        use super::super::is_sender_fallback;
        use super::*;

        fn fallback() -> Event {
            SenderFallback {
                level: FallbackLevel::Warning,
                operation: "chat.send".to_owned(),
                reason: "bot is not connected".to_owned(),
            }
            .into_event(EventSource::Twitch, None)
        }

        #[test]
        fn accepts_emitted_fallback() {
            assert!(is_sender_fallback(&fallback()));
        }

        #[rstest]
        #[case::other_kind("chat.send", fallback().payload)]
        #[case::empty_payload(SenderFallback::KIND, json!({}))]
        #[case::missing_reason(
            SenderFallback::KIND,
            json!({"level": "warning", "operation": "chat.send"})
        )]
        #[case::unknown_level(
            SenderFallback::KIND,
            json!({"level": "fatal", "operation": "chat.send", "reason": "x"})
        )]
        fn rejects_event(#[case] kind: &str, #[case] payload: Value) {
            let event = Event::new(EventSource::Twitch, kind, payload);

            assert!(!is_sender_fallback(&event));
        }
    }
}
