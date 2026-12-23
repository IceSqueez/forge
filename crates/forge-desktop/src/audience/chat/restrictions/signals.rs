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
    use forge_platform_core::{BanDuration, RestrictionChange, RestrictionTerm, UnbanAbility};
    use forge_platform_kick::vocabulary::event_kinds as kick_kinds;
    use forge_platform_twitch::vocabulary::events::moderation::{UserBanned, UserUnbanned};
    use forge_platform_twitch::vocabulary::events::parties::TwitchUser;
    use forge_platform_youtube::vocabulary::event_kinds as youtube_kinds;
    use forge_types::{DataOrigin, PlatformId};
    use serde_json::json;
    use time::OffsetDateTime;

    use super::{RestrictionSignal, restriction_platform, restriction_signals};
    use crate::audience::chat::restrictions::book::Restriction;
    use crate::test_support::platform_event_catalog;

    fn user(id: &str) -> TwitchUser {
        TwitchUser {
            id: id.to_owned(),
            login: "viewer".to_owned(),
            display_name: "Viewer".to_owned(),
        }
    }

    fn with_change(mut event: Event, viewer_id: &str, term: RestrictionTerm) -> Event {
        RestrictionChange {
            viewer_id: viewer_id.to_owned(),
            term,
        }
        .attach(&mut event.payload);
        event
    }

    fn twitch_ban_event() -> Event {
        UserBanned {
            user: user("42"),
            moderator: user("mod"),
            reason: String::new(),
            banned_at: "2027-01-15T08:00:00Z".to_owned(),
            ends_at: None,
            is_permanent: true,
        }
        .into_event(EventSource::Twitch, None)
    }

    fn twitch_ban(viewer_id: &str, term: RestrictionTerm) -> Event {
        with_change(twitch_ban_event(), viewer_id, term)
    }

    fn twitch_unban(viewer_id: &str) -> Event {
        let event = UserUnbanned {
            user: user(viewer_id),
            moderator: user("mod"),
        }
        .into_event(EventSource::Twitch, None);
        with_change(event, viewer_id, RestrictionTerm::Lifted)
    }

    fn platform_ban(source: EventSource, kind: &str, viewer_id: &str) -> Event {
        with_change(
            Event::new(source, kind, json!({})),
            viewer_id,
            RestrictionTerm::Unknown,
        )
    }

    fn set(platform: PlatformId, viewer_id: &str, restriction: Restriction) -> RestrictionSignal {
        RestrictionSignal::Set {
            platform,
            viewer_id: viewer_id.to_owned(),
            restriction,
        }
    }

    fn restricted(duration: BanDuration) -> Restriction {
        Restriction::Restricted {
            duration,
            unban: UnbanAbility::Allowed,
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
    fn each_restriction_term_maps_to_the_restriction_it_announces() {
        let ends_at = instant(1_800_000_600);
        for (event, expected) in [
            (
                twitch_ban("42", RestrictionTerm::Permanent),
                set(PlatformId::Twitch, "42", restricted(BanDuration::Permanent)),
            ),
            (
                twitch_ban("42", RestrictionTerm::Until { ends_at }),
                set(
                    PlatformId::Twitch,
                    "42",
                    restricted(BanDuration::Until(ends_at)),
                ),
            ),
            (
                twitch_ban("42", RestrictionTerm::Unknown),
                reread(PlatformId::Twitch, "42"),
            ),
            (
                twitch_unban("42"),
                set(PlatformId::Twitch, "42", Restriction::Clear),
            ),
        ] {
            assert_eq!(
                restriction_signals(std::slice::from_ref(&event), &platform_event_catalog()),
                [expected],
                "{}",
                event.payload
            );
        }
    }

    #[test]
    fn kick_and_youtube_ban_events_reread_the_removed_viewer() {
        for (source, kind, platform) in [
            (
                EventSource::Kick,
                kick_kinds::MODERATION_BANNED,
                PlatformId::Kick,
            ),
            (
                EventSource::YouTube,
                youtube_kinds::CHANNEL_USER_BANNED,
                PlatformId::YouTube,
            ),
        ] {
            assert_eq!(
                restriction_signals(
                    &[platform_ban(source, kind, "42")],
                    &platform_event_catalog()
                ),
                [reread(platform, "42")],
                "{kind}"
            );
        }
    }

    #[test]
    fn a_ban_event_without_a_readable_restriction_yields_no_signal() {
        for event in [
            twitch_ban_event(),
            twitch_ban("", RestrictionTerm::Permanent),
            Event::new(
                EventSource::Kick,
                kick_kinds::MODERATION_BANNED,
                json!({"user_id": "42"}),
            ),
        ] {
            assert_eq!(
                restriction_signals(std::slice::from_ref(&event), &platform_event_catalog()),
                [],
                "{}",
                event.payload
            );
        }
    }

    #[test]
    fn a_restriction_on_an_event_that_is_not_a_ban_change_yields_no_signal() {
        let event = platform_ban(EventSource::Kick, kick_kinds::CHAT_MESSAGE_DELETED, "42");

        assert_eq!(restriction_signals(&[event], &platform_event_catalog()), []);
    }

    #[test]
    fn a_ban_kind_published_by_another_source_names_no_platform() {
        let event = platform_ban(EventSource::Twitch, kick_kinds::MODERATION_BANNED, "42");

        assert_eq!(
            restriction_platform(&event, &platform_event_catalog()),
            None
        );
    }

    #[test]
    fn a_ban_change_names_its_platform_only_when_the_data_came_from_that_platform() {
        let catalog = platform_event_catalog();
        let origin_platform = |origin: DataOrigin| {
            let mut event = twitch_ban("42", RestrictionTerm::Permanent);
            event.data_origin = origin;
            restriction_platform(&event, &catalog)
        };

        assert_eq!(
            [
                DataOrigin::Platform(PlatformId::Kick),
                DataOrigin::Local,
                DataOrigin::Unattributed,
            ]
            .map(origin_platform),
            [Some(PlatformId::Kick), None, None]
        );
    }

    #[test]
    fn a_batch_maps_its_ban_changes_in_order_and_skips_everything_else() {
        let batch = [
            twitch_ban("1", RestrictionTerm::Permanent),
            platform_ban(EventSource::Kick, kick_kinds::CHAT_MESSAGE_DELETED, "9"),
            twitch_unban("1"),
            platform_ban(EventSource::Kick, kick_kinds::MODERATION_BANNED, "2"),
        ];

        assert_eq!(
            restriction_signals(&batch, &platform_event_catalog()),
            [
                set(PlatformId::Twitch, "1", restricted(BanDuration::Permanent)),
                set(PlatformId::Twitch, "1", Restriction::Clear),
                reread(PlatformId::Kick, "2"),
            ]
        );
    }
}
