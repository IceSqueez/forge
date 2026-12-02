use forge_events::{Event, TypedEvent};
use forge_platform_core::{BanDuration, UnbanAbility};
use forge_platform_twitch::vocabulary::events::moderation::{UserBanned, UserUnbanned};
use forge_types::{ChatModerationAction, ChatModerationPayload, PlatformId};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::book::Restriction;
use crate::app::runtime_event;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RestrictionSignal {
    Set {
        platform: PlatformId,
        viewer_id: String,
        restriction: Restriction,
    },
    Reread {
        platform: PlatformId,
        viewer_id: String,
    },
}

pub(crate) fn restriction_signals(events: &[Event]) -> Vec<RestrictionSignal> {
    events.iter().filter_map(restriction_signal).collect()
}

fn restriction_signal(event: &Event) -> Option<RestrictionSignal> {
    let platform = runtime_event::viewer_ban_platform(event)?;
    if platform == PlatformId::Twitch {
        return twitch_signal(event);
    }
    Some(RestrictionSignal::Reread {
        platform,
        viewer_id: removed_viewer_id(event)?,
    })
}

fn twitch_signal(event: &Event) -> Option<RestrictionSignal> {
    if let Some(unbanned) = UserUnbanned::from_event(event) {
        return Some(RestrictionSignal::Set {
            platform: PlatformId::Twitch,
            viewer_id: non_empty(unbanned.user.id)?,
            restriction: Restriction::Clear,
        });
    }
    let banned = UserBanned::from_event(event)?;
    let viewer_id = non_empty(banned.user.id)?;
    let duration = if banned.is_permanent {
        Some(BanDuration::Permanent)
    } else {
        banned
            .ends_at
            .as_deref()
            .and_then(|ends_at| OffsetDateTime::parse(ends_at, &Rfc3339).ok())
            .map(BanDuration::Until)
    };
    Some(match duration {
        Some(duration) => RestrictionSignal::Set {
            platform: PlatformId::Twitch,
            viewer_id,
            restriction: Restriction::Restricted {
                duration,
                unban: UnbanAbility::Allowed,
            },
        },
        None => RestrictionSignal::Reread {
            platform: PlatformId::Twitch,
            viewer_id,
        },
    })
}

fn removed_viewer_id(event: &Event) -> Option<String> {
    let value = event.payload.get(ChatModerationPayload::KEY)?;
    let payload = serde_json::from_value::<ChatModerationPayload>(value.clone()).ok()?;
    match payload.action {
        ChatModerationAction::RemoveUser { user_id, .. } => non_empty(user_id?),
        ChatModerationAction::DeleteMessage { .. } | ChatModerationAction::ClearChat => None,
    }
}

fn non_empty(viewer_id: String) -> Option<String> {
    (!viewer_id.is_empty()).then_some(viewer_id)
}
