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

pub const fn chat_declaration(platform: PlatformId) -> IntegrationDeclaration {
    match platform {
        PlatformId::Twitch => forge_platform_twitch::TWITCH_INTEGRATION,
        PlatformId::YouTube => forge_platform_youtube::YOUTUBE_INTEGRATION,
        PlatformId::Kick => forge_platform_kick::KICK_INTEGRATION,
    }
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
mod endpoint_tests {
    use std::collections::BTreeSet;

    use forge_platform_core::{EndpointRefusal, PlatformEndpoints, PlatformError};

    use super::endpoint_surfaces;

    const PRODUCTION: [(&str, &str); 18] = [
        ("FORGE_TWITCH_API_BASE_URL", "https://api.twitch.tv"),
        (
            "FORGE_TWITCH_EVENTSUB_WS_URL",
            "wss://eventsub.wss.twitch.tv/ws",
        ),
        ("FORGE_TWITCH_OAUTH_BASE_URL", "https://id.twitch.tv/oauth2"),
        ("FORGE_KICK_API_BASE_URL", "https://api.kick.com/public/v1"),
        ("FORGE_KICK_CHANNEL_API_BASE_URL", "https://kick.com/api/v2"),
        (
            "FORGE_KICK_REALTIME_API_BASE_URL",
            "https://web.kick.com/api/v1",
        ),
        (
            "FORGE_KICK_CHAT_WS_BASE_URL",
            "wss://ws-{cluster}.pusher.com/app",
        ),
        ("FORGE_KICK_OAUTH_BASE_URL", "https://id.kick.com/oauth"),
        (
            "FORGE_YOUTUBE_API_BASE_URL",
            "https://www.googleapis.com/youtube/v3",
        ),
        (
            "FORGE_YOUTUBE_UPLOAD_BASE_URL",
            "https://www.googleapis.com/upload/youtube/v3",
        ),
        (
            "FORGE_YOUTUBE_OAUTH_BASE_URL",
            "https://oauth2.googleapis.com",
        ),
        (
            "FORGE_YOUTUBE_GRPC_BASE_URL",
            "https://youtube.googleapis.com",
        ),
        (
            "FORGE_DONATELLO_API_BASE_URL",
            "https://donatello.to/api/v1",
        ),
        ("FORGE_MONOBANK_API_BASE_URL", "https://api.monobank.ua"),
        ("FORGE_DISCORD_API_BASE_URL", "https://discord.com/api"),
        ("FORGE_SEVEN_TV_API_BASE_URL", "https://7tv.io/v3"),
        (
            "FORGE_BETTER_TTV_API_BASE_URL",
            "https://api.betterttv.net/3",
        ),
        (
            "FORGE_FRANKER_FACE_Z_API_BASE_URL",
            "https://api.frankerfacez.com/v1",
        ),
    ];

    #[test]
    fn every_surface_keeps_its_variable_and_production_url_in_roster_order() {
        let endpoints = PlatformEndpoints::default();
        let declared: Vec<(&str, &str)> = endpoint_surfaces()
            .into_iter()
            .map(|surface| (surface.env_var(), endpoints.base_url(surface)))
            .collect::<Vec<_>>();
        assert_eq!(declared, PRODUCTION);
    }

    #[test]
    fn each_surface_reads_a_distinct_variable() {
        let surfaces = endpoint_surfaces();
        let variables: BTreeSet<&str> = surfaces.iter().map(|s| s.env_var()).collect();
        assert_eq!(variables.len(), surfaces.len());
    }

    #[test]
    fn the_socket_surfaces_refuse_an_http_override_and_the_rest_a_socket_one() {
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

#[cfg(test)]
mod timeout_tests {
    use forge_platform_core::{ViewerAction, ViewerRef};
    use forge_types::PlatformId;

    use super::{timeout_range, viewer_step};

    #[test]
    fn each_platform_reports_its_own_longest_timeout_and_step() {
        let ranges: Vec<(PlatformId, i64, i64)> =
            [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick]
                .into_iter()
                .map(|platform| {
                    let range = timeout_range(platform);
                    (platform, range.max_seconds(), range.granularity_seconds())
                })
                .collect();

        assert_eq!(
            ranges,
            [
                (PlatformId::Twitch, 1_209_600, 1),
                (PlatformId::YouTube, 86_400, 1),
                (PlatformId::Kick, 604_800, 60),
            ]
        );
    }

    #[test]
    fn each_platform_builds_a_timeout_step_at_its_reported_max_and_not_beyond() {
        let viewer = ViewerRef {
            name: "Alice",
            viewer_id: Some("555"),
        };
        for platform in [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick] {
            let max = timeout_range(platform).max_seconds();
            let builds = |seconds| {
                viewer_step(platform, viewer, &ViewerAction::Timeout { seconds }).is_some()
            };

            assert_eq!(
                (builds(max), builds(max + 1)),
                (true, false),
                "{platform:?}"
            );
        }
    }
}

#[cfg(test)]
mod reply_tests {
    use forge_platform_core::ViewerStep;
    use forge_platform_twitch::vocabulary::{config_keys, sub_action_ids};
    use forge_types::{PlatformId, Variant};

    use super::{chat_limits, reply_step};

    #[test]
    fn a_twitch_reply_step_sends_the_message_to_its_parent() {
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

    #[test]
    fn a_reply_step_exists_exactly_where_the_chat_offers_replies() {
        for platform in [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick] {
            assert_eq!(
                reply_step(platform, "parent", "hi").is_some(),
                chat_limits(platform).replies_to_messages,
                "{platform:?}"
            );
        }
    }
}

#[cfg(test)]
mod sender_fallback_tests {
    use forge_events::{Event, EventSource, TypedEvent};
    use forge_platform_twitch::vocabulary::{FallbackLevel, SenderFallback};
    use serde_json::json;

    use super::is_sender_fallback;

    fn fallback() -> Event {
        SenderFallback {
            level: FallbackLevel::Warning,
            operation: "chat.send".to_owned(),
            reason: "bot is not connected".to_owned(),
        }
        .into_event(EventSource::Twitch, None)
    }

    #[test]
    fn only_a_decodable_payload_under_the_fallback_kind_is_a_sender_fallback() {
        let emitted = fallback();
        let under = |kind: &str, payload| Event::new(EventSource::Twitch, kind, payload);
        let kind = SenderFallback::KIND;
        let cases = [
            ("emitted", emitted.clone(), true),
            ("other kind", under("chat.send", emitted.payload), false),
            ("empty payload", under(kind, json!({})), false),
            (
                "missing reason",
                under(kind, json!({"level": "warning", "operation": "chat.send"})),
                false,
            ),
            (
                "unknown level",
                under(
                    kind,
                    json!({"level": "fatal", "operation": "chat.send", "reason": "x"}),
                ),
                false,
            ),
        ];

        for (case, event, expected) in cases {
            assert_eq!(is_sender_fallback(&event), expected, "{case}");
        }
    }
}
