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

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource, TypedEvent};
    use forge_platform_core::{BanDuration, UnbanAbility};
    use forge_platform_kick::vocabulary::event_kinds as kick_kinds;
    use forge_platform_twitch::vocabulary::event_kinds as twitch_kinds;
    use forge_platform_twitch::vocabulary::events::moderation::{UserBanned, UserUnbanned};
    use forge_platform_twitch::vocabulary::events::parties::TwitchUser;
    use forge_platform_youtube::vocabulary::event_kinds as youtube_kinds;
    use forge_types::{ChatModerationAction, ChatModerationPayload, PlatformId, UserRemoval};
    use serde_json::json;
    use time::OffsetDateTime;

    use super::{RestrictionSignal, restriction_signals};
    use crate::audience::chat::restrictions::book::Restriction;

    fn user(id: &str) -> TwitchUser {
        TwitchUser {
            id: id.to_owned(),
            login: "viewer".to_owned(),
            display_name: "Viewer".to_owned(),
        }
    }

    fn twitch_ban(viewer_id: &str, is_permanent: bool, ends_at: Option<&str>) -> Event {
        UserBanned {
            user: user(viewer_id),
            moderator: user("mod"),
            reason: String::new(),
            banned_at: "2027-01-15T08:00:00Z".to_owned(),
            ends_at: ends_at.map(str::to_owned),
            is_permanent,
        }
        .into_event(EventSource::Twitch, None)
    }

    fn twitch_unban(viewer_id: &str) -> Event {
        UserUnbanned {
            user: user(viewer_id),
            moderator: user("mod"),
        }
        .into_event(EventSource::Twitch, None)
    }

    fn removal(kind: &str, action: ChatModerationAction) -> Event {
        let mut payload = json!({});
        ChatModerationPayload { action }.attach(&mut payload);
        Event::new(EventSource::Kick, kind, payload)
    }

    fn removed(user_id: Option<&str>) -> ChatModerationAction {
        ChatModerationAction::RemoveUser {
            user_id: user_id.map(str::to_owned),
            user_name: "viewer".to_owned(),
            removal: UserRemoval::Timeout,
        }
    }

    fn twitch_restricted(viewer_id: &str, duration: BanDuration) -> RestrictionSignal {
        RestrictionSignal::Set {
            platform: PlatformId::Twitch,
            viewer_id: viewer_id.to_owned(),
            restriction: Restriction::Restricted {
                duration,
                unban: UnbanAbility::Allowed,
            },
        }
    }

    fn reread(platform: PlatformId, viewer_id: &str) -> RestrictionSignal {
        RestrictionSignal::Reread {
            platform,
            viewer_id: viewer_id.to_owned(),
        }
    }

    fn instant(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).expect("valid instant")
    }

    #[test]
    fn a_twitch_ban_sets_its_duration_directly_or_rereads_when_the_end_is_unreadable() {
        for (event, expected) in [
            (
                twitch_ban("42", true, None),
                twitch_restricted("42", BanDuration::Permanent),
            ),
            (
                twitch_ban("42", true, Some("2027-01-15T08:10:00Z")),
                twitch_restricted("42", BanDuration::Permanent),
            ),
            (
                twitch_ban("42", false, Some("2027-01-15T08:10:00Z")),
                twitch_restricted("42", BanDuration::Until(instant(1_800_000_600))),
            ),
            (
                twitch_ban("42", false, Some("2027-01-15T10:10:00+02:00")),
                twitch_restricted("42", BanDuration::Until(instant(1_800_000_600))),
            ),
            (
                twitch_ban("42", false, Some("in ten minutes")),
                reread(PlatformId::Twitch, "42"),
            ),
            (
                twitch_ban("42", false, None),
                reread(PlatformId::Twitch, "42"),
            ),
        ] {
            assert_eq!(restriction_signals(&[event]), [expected]);
        }
    }

    #[test]
    fn a_twitch_unban_clears_the_viewer() {
        assert_eq!(
            restriction_signals(&[twitch_unban("42")]),
            [RestrictionSignal::Set {
                platform: PlatformId::Twitch,
                viewer_id: "42".to_owned(),
                restriction: Restriction::Clear,
            }]
        );
    }

    #[test]
    fn kick_and_youtube_ban_events_reread_the_removed_viewer() {
        for (kind, platform) in [
            (kick_kinds::MODERATION_BANNED, PlatformId::Kick),
            (youtube_kinds::CHANNEL_USER_BANNED, PlatformId::YouTube),
        ] {
            assert_eq!(
                restriction_signals(&[removal(kind, removed(Some("42")))]),
                [reread(platform, "42")],
                "{kind}"
            );
        }
    }

    #[test]
    fn ban_events_that_name_no_viewer_id_yield_no_signal() {
        let ledger_ban = kick_kinds::MODERATION_BANNED;
        for event in [
            twitch_ban("", true, None),
            twitch_ban("", false, None),
            twitch_unban(""),
            Event::new(
                EventSource::Twitch,
                twitch_kinds::CHANNEL_BAN,
                serde_json::Value::Null,
            ),
            removal(ledger_ban, removed(None)),
            removal(ledger_ban, removed(Some(""))),
            removal(
                ledger_ban,
                ChatModerationAction::DeleteMessage {
                    message_id: "m1".to_owned(),
                },
            ),
            removal(ledger_ban, ChatModerationAction::ClearChat),
            Event::new(EventSource::Kick, ledger_ban, json!({"user_id": "42"})),
        ] {
            assert_eq!(
                restriction_signals(std::slice::from_ref(&event)),
                [],
                "{}",
                event.kind
            );
        }
    }

    #[test]
    fn a_removal_on_an_event_that_is_not_a_ban_change_yields_no_signal() {
        let event = removal(kick_kinds::CHAT_MESSAGE_DELETED, removed(Some("42")));

        assert_eq!(restriction_signals(&[event]), []);
    }

    #[test]
    fn a_batch_maps_its_ban_changes_in_order_and_skips_everything_else() {
        let batch = [
            twitch_ban("1", true, None),
            removal(kick_kinds::CHAT_MESSAGE_DELETED, removed(Some("9"))),
            twitch_unban("1"),
            removal(kick_kinds::MODERATION_BANNED, removed(Some("2"))),
        ];

        assert_eq!(
            restriction_signals(&batch),
            [
                twitch_restricted("1", BanDuration::Permanent),
                RestrictionSignal::Set {
                    platform: PlatformId::Twitch,
                    viewer_id: "1".to_owned(),
                    restriction: Restriction::Clear,
                },
                reread(PlatformId::Kick, "2"),
            ]
        );
    }
}
