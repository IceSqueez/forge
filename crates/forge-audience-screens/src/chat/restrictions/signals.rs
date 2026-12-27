use forge_events::Event;
use forge_platform_core::{BanDuration, RestrictionChange, RestrictionTerm, UnbanAbility};
use forge_registry::EventRole;
use forge_types::{DataOrigin, PlatformId};

use super::book::Restriction;
use crate::event_categories::EventCategories;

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
    use forge_events::{Event, EventSource};
    use forge_host::test_support::{twitch_permanent_ban, twitch_unban as twitch_unban_event};
    use forge_platform_core::{BanDuration, RestrictionChange, RestrictionTerm, UnbanAbility};
    use forge_types::{DataOrigin, PlatformId};
    use rstest::rstest;
    use serde_json::json;
    use time::OffsetDateTime;

    use super::{RestrictionSignal, restriction_platform, restriction_signals};

    use crate::chat::restrictions::book::Restriction;
    use crate::test_support::platform_event_catalog;

    const KICK_MODERATION_BANNED: &str = "kick.moderation.banned";
    const KICK_CHAT_MESSAGE_DELETED: &str = "kick.chat.message.deleted";
    const YOUTUBE_CHANNEL_USER_BANNED: &str = "youtube.channel.user_banned";

    fn with_change(mut event: Event, viewer_id: &str, term: RestrictionTerm) -> Event {
        RestrictionChange {
            viewer_id: viewer_id.to_owned(),
            term,
        }
        .attach(&mut event.payload);
        event
    }

    fn twitch_ban_event() -> Event {
        twitch_permanent_ban("42")
    }

    fn twitch_ban(viewer_id: &str, term: RestrictionTerm) -> Event {
        with_change(twitch_ban_event(), viewer_id, term)
    }

    fn twitch_unban(viewer_id: &str) -> Event {
        with_change(
            twitch_unban_event(viewer_id),
            viewer_id,
            RestrictionTerm::Lifted,
        )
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

    fn ends_at() -> OffsetDateTime {
        instant(1_800_000_600)
    }

    mod restriction_signals {
        use super::*;

        #[rstest]
        #[case::permanent(
            twitch_ban("42", RestrictionTerm::Permanent),
            set(PlatformId::Twitch, "42", restricted(BanDuration::Permanent))
        )]
        #[case::until(
            twitch_ban("42", RestrictionTerm::Until { ends_at: ends_at() }),
            set(PlatformId::Twitch, "42", restricted(BanDuration::Until(ends_at())))
        )]
        #[case::unknown_rereads(
            twitch_ban("42", RestrictionTerm::Unknown),
            reread(PlatformId::Twitch, "42")
        )]
        #[case::lifted_clears(
            twitch_unban("42"),
            set(PlatformId::Twitch, "42", Restriction::Clear)
        )]
        fn term_maps_to_announced_signal(
            #[case] event: Event,
            #[case] expected: RestrictionSignal,
        ) {
            assert_eq!(
                restriction_signals(&[event], &platform_event_catalog()),
                [expected]
            );
        }

        #[rstest]
        #[case::kick(EventSource::Kick, KICK_MODERATION_BANNED, PlatformId::Kick)]
        #[case::youtube(EventSource::YouTube, YOUTUBE_CHANNEL_USER_BANNED, PlatformId::YouTube)]
        fn ban_event_rereads_removed_viewer(
            #[case] source: EventSource,
            #[case] kind: &str,
            #[case] platform: PlatformId,
        ) {
            assert_eq!(
                restriction_signals(
                    &[platform_ban(source, kind, "42")],
                    &platform_event_catalog()
                ),
                [reread(platform, "42")]
            );
        }

        #[rstest]
        #[case::no_change(twitch_ban_event())]
        #[case::empty_viewer_id(twitch_ban("", RestrictionTerm::Permanent))]
        #[case::raw_kick_payload(Event::new(
            EventSource::Kick,
            KICK_MODERATION_BANNED,
            json!({"user_id": "42"}),
        ))]
        fn unreadable_ban_yields_nothing(#[case] event: Event) {
            assert_eq!(restriction_signals(&[event], &platform_event_catalog()), []);
        }

        #[test]
        fn non_ban_event_yields_nothing() {
            let event = platform_ban(EventSource::Kick, KICK_CHAT_MESSAGE_DELETED, "42");

            assert_eq!(restriction_signals(&[event], &platform_event_catalog()), []);
        }

        #[test]
        fn batch_keeps_ban_changes_in_order() {
            let batch = [
                twitch_ban("1", RestrictionTerm::Permanent),
                platform_ban(EventSource::Kick, KICK_CHAT_MESSAGE_DELETED, "9"),
                twitch_unban("1"),
                platform_ban(EventSource::Kick, KICK_MODERATION_BANNED, "2"),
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

    mod restriction_platform {
        use super::*;

        #[rstest]
        #[case::platform(DataOrigin::Platform(PlatformId::Kick), Some(PlatformId::Kick))]
        #[case::local(DataOrigin::Local, None)]
        #[case::unattributed(DataOrigin::Unattributed, None)]
        fn follows_data_origin(#[case] origin: DataOrigin, #[case] expected: Option<PlatformId>) {
            let mut event = twitch_ban("42", RestrictionTerm::Permanent);
            event.data_origin = origin;

            assert_eq!(
                restriction_platform(&event, &platform_event_catalog()),
                expected
            );
        }
    }
}
