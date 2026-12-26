use forge_events::{Event, EventSource, TypedEvent};
use forge_platform_twitch::vocabulary::events::moderation::{UserBanned, UserUnbanned};
use forge_platform_twitch::vocabulary::events::parties::TwitchUser;
use forge_platform_twitch::vocabulary::{FallbackLevel, SenderFallback};
use forge_registry::TriggerRegistry;

pub fn chat_platform_triggers() -> TriggerRegistry {
    let mut registry = TriggerRegistry::new();
    forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
    forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
    forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
    registry
}

fn twitch_user(id: &str) -> TwitchUser {
    TwitchUser {
        id: id.to_owned(),
        login: "viewer".to_owned(),
        display_name: "Viewer".to_owned(),
    }
}

pub fn twitch_permanent_ban(viewer_id: &str) -> Event {
    UserBanned {
        user: twitch_user(viewer_id),
        moderator: twitch_user("mod"),
        reason: String::new(),
        banned_at: "2027-01-15T08:00:00Z".to_owned(),
        ends_at: None,
        is_permanent: true,
    }
    .into_event(EventSource::Twitch, None)
}

pub fn twitch_unban(viewer_id: &str) -> Event {
    UserUnbanned {
        user: twitch_user(viewer_id),
        moderator: twitch_user("mod"),
    }
    .into_event(EventSource::Twitch, None)
}

pub fn twitch_sender_fallback_warning(operation: &str, reason: &str) -> Event {
    SenderFallback {
        level: FallbackLevel::Warning,
        operation: operation.to_owned(),
        reason: reason.to_owned(),
    }
    .into_event(EventSource::Twitch, None)
}
