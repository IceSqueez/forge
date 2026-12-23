use forge_events::Event;
use forge_platform_core::{BanDuration, RestrictionChange, RestrictionTerm, UnbanAbility};
use forge_registry::EventRole;
use forge_types::{DataOrigin, PlatformId};

use super::book::Restriction;
use crate::audience::event_categories::EventCategories;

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

pub(crate) fn restriction_signals(
    events: &[Event],
    catalog: &EventCategories,
) -> Vec<RestrictionSignal> {
    events
        .iter()
        .filter_map(|event| restriction_signal(event, catalog))
        .collect()
}

pub(crate) fn restriction_platform(event: &Event, catalog: &EventCategories) -> Option<PlatformId> {
    if catalog.role_of(event) != Some(EventRole::RestrictionChange) {
        return None;
    }
    match event.data_origin {
        DataOrigin::Platform(platform) => Some(platform),
        DataOrigin::Local | DataOrigin::Unattributed => None,
    }
}

fn restriction_signal(event: &Event, catalog: &EventCategories) -> Option<RestrictionSignal> {
    let platform = restriction_platform(event, catalog)?;
    let RestrictionChange { viewer_id, term } = RestrictionChange::read(&event.payload)?;
    let restricted = |duration| Restriction::Restricted {
        duration,
        unban: UnbanAbility::Allowed,
    };
    let restriction = match term {
        RestrictionTerm::Lifted => Restriction::Clear,
        RestrictionTerm::Until { ends_at } => restricted(BanDuration::Until(ends_at)),
        RestrictionTerm::Permanent => restricted(BanDuration::Permanent),
        RestrictionTerm::Unknown => {
            return Some(RestrictionSignal::Reread {
                platform,
                viewer_id,
            });
        }
    };
    Some(RestrictionSignal::Set {
        platform,
        viewer_id,
        restriction,
    })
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
    use crate::audience::event_categories::EventCategories;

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
            assert_eq!(
                restriction_signals(&[event], &EventCategories::default()),
                [expected]
            );
        }
    }

    #[test]
    fn a_twitch_unban_clears_the_viewer() {
        assert_eq!(
            restriction_signals(&[twitch_unban("42")], &EventCategories::default()),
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
                restriction_signals(
                    &[removal(kind, removed(Some("42")))],
                    &EventCategories::default()
                ),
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
                restriction_signals(std::slice::from_ref(&event), &EventCategories::default()),
                [],
                "{}",
                event.kind
            );
        }
    }

    #[test]
    fn a_removal_on_an_event_that_is_not_a_ban_change_yields_no_signal() {
        let event = removal(kick_kinds::CHAT_MESSAGE_DELETED, removed(Some("42")));

        assert_eq!(
            restriction_signals(&[event], &EventCategories::default()),
            []
        );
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
            restriction_signals(&batch, &EventCategories::default()),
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
