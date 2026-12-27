use forge_integration_presence::BadgeKind;
use std::collections::HashMap;

use forge_components::{ForgePalette, fmt_display_relative, hash_accent};
use forge_storage::Viewer;
use forge_types::PlatformId;
use gpui::{Rgba, SharedString};
use time::OffsetDateTime;

use crate::chat_author::AuthorKey;
use crate::chat_feed::{AuthorActivity, AuthorIndex};
use crate::chat_viewer_messages::ViewerMessages;

pub(crate) const DASH: &str = "-";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubStatus {
    Unlimited,
    Subscribed,
    None,
}

pub(crate) struct ViewerSummary {
    pub(crate) key: AuthorKey,
    pub(crate) username: String,
    pub(crate) role: Option<BadgeKind>,
    pub(crate) message_count: u64,
    last_seen_at: OffsetDateTime,
    pub(crate) avatar_letter: char,
    pub(crate) avatar_color: Rgba,
    pub(crate) sub: SubStatus,
}

impl ViewerSummary {
    pub(crate) fn last_seen_label(&self) -> String {
        fmt_display_relative(Some(self.last_seen_at))
    }
}

pub(crate) fn drawer_matches(username: &str, search: &str) -> bool {
    forge_components::contains_folded(username, search)
}

fn sub_status(role: Option<BadgeKind>) -> SubStatus {
    match role {
        Some(BadgeKind::Broadcaster) => SubStatus::Unlimited,
        Some(BadgeKind::Subscriber | BadgeKind::Founder) => SubStatus::Subscribed,
        _ => SubStatus::None,
    }
}

#[derive(Default)]
pub(crate) struct ViewerDirectory {
    viewers: Vec<Viewer>,
    by_key: HashMap<AuthorKey, usize>,
}

impl ViewerDirectory {
    #[cfg(test)]
    pub(crate) fn new(viewers: Vec<Viewer>) -> Self {
        let mut by_key = HashMap::with_capacity(viewers.len());
        for (ix, viewer) in viewers.iter().enumerate() {
            let platform = viewer.platform;
            by_key
                .entry(AuthorKey::by_viewer_id(platform, &viewer.viewer_id))
                .or_insert(ix);
            by_key
                .entry(AuthorKey::by_name(platform, &viewer.username))
                .or_insert(ix);
        }
        Self { viewers, by_key }
    }

    pub(crate) fn absorb(&mut self, fresh: Vec<Viewer>) -> bool {
        let mut changed = false;
        for viewer in fresh {
            let id_key = AuthorKey::by_viewer_id(viewer.platform, &viewer.viewer_id);
            let name_key = AuthorKey::by_name(viewer.platform, &viewer.username);
            match self.by_key.get(&id_key).copied() {
                Some(ix) if self.viewers.get(ix) == Some(&viewer) => continue,
                Some(ix) => {
                    self.by_key.insert(name_key, ix);
                    if let Some(slot) = self.viewers.get_mut(ix) {
                        *slot = viewer;
                    }
                }
                None => {
                    let ix = self.viewers.len();
                    self.by_key.insert(id_key, ix);
                    self.by_key.insert(name_key, ix);
                    self.viewers.push(viewer);
                }
            }
            changed = true;
        }
        changed
    }

    pub(crate) fn forget_platform(&mut self, platform: PlatformId) -> bool {
        if !self
            .viewers
            .iter()
            .any(|viewer| viewer.platform == platform)
        {
            return false;
        }
        let kept: Vec<Viewer> = std::mem::take(&mut self.viewers)
            .into_iter()
            .filter(|viewer| viewer.platform != platform)
            .collect();
        self.by_key.clear();
        self.absorb(kept);
        true
    }

    fn get(&self, key: &AuthorKey) -> Option<&Viewer> {
        self.by_key.get(key).and_then(|ix| self.viewers.get(*ix))
    }
}

pub(crate) fn summary_from_activity(
    key: &AuthorKey,
    activity: &AuthorActivity,
    message_count: u64,
    palette: &ForgePalette,
) -> ViewerSummary {
    let username = activity.name.as_ref();
    let avatar_letter = username
        .chars()
        .next()
        .map_or('?', |c| c.to_ascii_uppercase());
    ViewerSummary {
        key: key.clone(),
        username: username.to_owned(),
        role: activity.role,
        message_count,
        last_seen_at: activity.last_received_at,
        avatar_letter,
        avatar_color: hash_accent(username, palette),
        sub: sub_status(activity.role),
    }
}

fn enrich_with_storage(mut summary: ViewerSummary, viewer: Option<&Viewer>) -> ViewerSummary {
    if let Some(v) = viewer {
        summary.last_seen_at = v.last_seen_at;
    }
    summary
}

pub(crate) fn author_summary(
    key: &AuthorKey,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
    messages: &ViewerMessages,
    palette: &ForgePalette,
) -> Option<ViewerSummary> {
    let activity = authors.get(key)?;
    Some(enrich_with_storage(
        summary_from_activity(key, activity, messages.count(key), palette),
        directory.get(key),
    ))
}

pub(crate) fn selected_summary(
    selected: Option<&AuthorKey>,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
    messages: &ViewerMessages,
    palette: &ForgePalette,
) -> Option<ViewerSummary> {
    let key = displayed_viewer(selected, authors)?;
    author_summary(&key, authors, directory, messages, palette)
}

pub(crate) fn displayed_viewer(
    selected: Option<&AuthorKey>,
    authors: &AuthorIndex,
) -> Option<AuthorKey> {
    selected
        .filter(|key| authors.get(key).is_some())
        .or_else(|| authors.newest().map(|(newest, _)| newest))
        .cloned()
}

pub(crate) fn current_name(
    key: &AuthorKey,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
) -> Option<SharedString> {
    authors
        .get(key)
        .map(|activity| activity.name.clone())
        .or_else(|| {
            directory
                .get(key)
                .map(|viewer| SharedString::from(viewer.username.clone()))
        })
        .or_else(|| key.fallback_name().cloned())
}

#[cfg(test)]
mod tests {
    use crate::chat_row::ChatBody;
    use forge_components::{
        ClockStyle, DateFormatChoice, DisplayFormats, FORGE_DEFAULT, FirstWeekday,
        install_display_formats,
    };
    use forge_integration_presence::BadgeKind;
    use forge_storage::Viewer;
    use forge_types::PlatformId;
    use time::{Duration, OffsetDateTime};

    use rstest::rstest;

    use super::{
        SubStatus, ViewerDirectory, author_summary, current_name, displayed_viewer, drawer_matches,
        enrich_with_storage, sub_status,
    };
    use crate::chat_author::AuthorKey;
    use crate::chat_feed::{ChatFeed, ChatMessage};
    use crate::chat_viewer_messages::ViewerMessages;

    fn key(name: &str) -> AuthorKey {
        AuthorKey::by_name(PlatformId::Twitch, name)
    }

    fn feed_of(messages: &[ChatMessage]) -> ChatFeed {
        let mut feed = ChatFeed::default();
        feed.seed(messages.to_vec());
        feed
    }

    fn ledger_of(feed: &ChatFeed) -> ViewerMessages {
        let mut ledger = ViewerMessages::default();
        ledger.absorb(feed);
        ledger
    }

    fn synthesize_from_chat(
        username: &str,
        messages: &[ChatMessage],
    ) -> Option<super::ViewerSummary> {
        let feed = feed_of(messages);
        author_summary(
            &key(username),
            feed.authors(),
            &ViewerDirectory::default(),
            &ledger_of(&feed),
            &FORGE_DEFAULT,
        )
    }

    fn msg(username: &str, badges: Vec<BadgeKind>) -> ChatMessage {
        ChatMessage {
            id: "".into(),
            event_id: forge_types::EventId::new(),
            received_at: OffsetDateTime::now_utc(),
            platform: PlatformId::Twitch,
            badges,
            username: username.into(),
            author_id: None,
            author_color: None,
            body: ChatBody::Message("".into()),
            is_event: false,
            is_bot: false,
            moderated: false,
            reply: None,
        }
    }

    fn viewer(
        username: &str,
        first_seen_at: OffsetDateTime,
        last_seen_at: OffsetDateTime,
    ) -> Viewer {
        Viewer {
            viewer_id: "id".into(),
            platform: PlatformId::Twitch,
            username: username.into(),
            first_seen_at,
            last_seen_at,
        }
    }

    #[rstest]
    #[case::empty_search("", true)]
    #[case::prefix("ali", true)]
    #[case::infix("lic", true)]
    #[case::other_name("bob", false)]
    #[case::longer_than_name("alicee", false)]
    fn drawer_matches_empty_or_case_insensitive_substring(
        #[case] search: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(drawer_matches("Alice", search), expected);
    }

    fn stored(platform: PlatformId, viewer_id: &str, username: &str) -> Viewer {
        Viewer {
            viewer_id: viewer_id.into(),
            platform,
            ..viewer(
                username,
                OffsetDateTime::now_utc(),
                OffsetDateTime::now_utc(),
            )
        }
    }

    fn spoken(platform: PlatformId, viewer_id: &str, username: &str) -> ChatMessage {
        ChatMessage {
            platform,
            author_id: Some(viewer_id.to_owned().into()),
            ..msg(username, vec![])
        }
    }

    fn renamed(mut viewer: Viewer, username: &str) -> Viewer {
        viewer.username = username.to_owned();
        viewer
    }

    fn summary_of(
        key: &AuthorKey,
        feed: &ChatFeed,
        directory: &ViewerDirectory,
    ) -> super::ViewerSummary {
        author_summary(
            key,
            feed.authors(),
            directory,
            &ledger_of(feed),
            &FORGE_DEFAULT,
        )
        .expect("author is in the feed")
    }

    mod summary {
        use super::*;

        fn alice_bob_alice() -> super::super::ViewerSummary {
            synthesize_from_chat(
                "alice",
                &[
                    msg("alice", vec![BadgeKind::Broadcaster]),
                    msg("bob", vec![BadgeKind::Moderator]),
                    msg("alice", vec![BadgeKind::Vip, BadgeKind::Subscriber]),
                ],
            )
            .unwrap()
        }

        #[test]
        fn uses_latest_role() {
            assert_eq!(alice_bob_alice().role, Some(BadgeKind::Vip));
        }

        #[test]
        fn counts_only_that_author() {
            assert_eq!(alice_bob_alice().message_count, 2);
        }

        #[test]
        fn avatar_letter_is_uppercase_initial() {
            assert_eq!(alice_bob_alice().avatar_letter, 'A');
        }

        #[test]
        fn role_none_when_latest_row_has_no_badges() {
            let summary = synthesize_from_chat("alice", &[msg("alice", vec![])]).unwrap();

            assert_eq!(summary.role, None);
        }

        #[test]
        fn none_for_absent_author() {
            assert!(synthesize_from_chat("ghost", &[msg("alice", vec![])]).is_none());
        }

        #[test]
        fn renamed_viewer_shows_chat_name_with_count_found_by_id() {
            let feed = feed_of(&[spoken(PlatformId::Twitch, "t1", "alice_new")]);
            let directory =
                ViewerDirectory::new(vec![stored(PlatformId::Twitch, "t1", "alice_old")]);

            let summary = summary_of(
                &AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"),
                &feed,
                &directory,
            );

            assert_eq!(
                (summary.username.as_str(), summary.message_count),
                ("alice_new", 1)
            );
        }

        #[test]
        fn name_only_viewer_keeps_chat_role_without_stored_row() {
            let badged = msg("alice", vec![BadgeKind::Subscriber]);
            let feed = feed_of(std::slice::from_ref(&badged));

            let summary = summary_of(&key("alice"), &feed, &ViewerDirectory::default());

            assert_eq!(
                (
                    summary.role,
                    summary.sub == SubStatus::Subscribed,
                    summary.last_seen_at
                ),
                (Some(BadgeKind::Subscriber), true, badged.received_at)
            );
        }

        #[test]
        fn stored_row_changes_only_last_seen_time() {
            let badged = msg("alice", vec![BadgeKind::Subscriber]);
            let feed = feed_of(std::slice::from_ref(&badged));
            let earlier = badged.received_at - Duration::days(3);
            let mut row = stored(PlatformId::Twitch, "t1", "alice");
            row.last_seen_at = earlier;
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![row]);

            let summary = summary_of(&key("alice"), &feed, &directory);

            assert_eq!(
                (summary.role, summary.message_count, summary.last_seen_at),
                (Some(BadgeKind::Subscriber), 1, earlier)
            );
        }

        #[test]
        fn unmatched_stored_viewer_keeps_chat_values() {
            let summary = synthesize_from_chat("alice", &[msg("alice", vec![])]).unwrap();
            let now = OffsetDateTime::now_utc();
            let other = viewer("someone-else", now, now);

            let enriched = enrich_with_storage(
                summary,
                ViewerDirectory::new(vec![other]).get(&key("alice")),
            );

            assert_eq!(
                (enriched.message_count, enriched.last_seen_label()),
                (1, "fmt_relative_seconds".to_owned())
            );
        }

        #[test]
        fn last_seen_label_follows_date_format_installed_later() {
            let summary = synthesize_from_chat("alice", &[msg("alice", vec![])]).unwrap();
            let last_seen_at = OffsetDateTime::now_utc() - Duration::days(30);
            let enriched =
                enrich_with_storage(summary, Some(&viewer("alice", last_seen_at, last_seen_at)));
            let label_in = |date_format| {
                install_display_formats(DisplayFormats {
                    date_format,
                    clock: ClockStyle::TwentyFourHour,
                    first_day: FirstWeekday::Monday,
                });
                enriched.last_seen_label()
            };

            assert_ne!(
                label_in(DateFormatChoice::DayMonthYearDot),
                label_in(DateFormatChoice::YearMonthDay)
            );
        }
    }

    #[rstest]
    #[case::broadcaster(Some(BadgeKind::Broadcaster), SubStatus::Unlimited)]
    #[case::subscriber(Some(BadgeKind::Subscriber), SubStatus::Subscribed)]
    #[case::founder(Some(BadgeKind::Founder), SubStatus::Subscribed)]
    #[case::moderator(Some(BadgeKind::Moderator), SubStatus::None)]
    #[case::vip(Some(BadgeKind::Vip), SubStatus::None)]
    #[case::no_role(None, SubStatus::None)]
    fn sub_status_follows_role(#[case] role: Option<BadgeKind>, #[case] expected: SubStatus) {
        assert!(sub_status(role) == expected);
    }

    #[rstest]
    #[case::selected_in_feed(Some(key("alice")), true, Some(key("alice")))]
    #[case::selected_absent(Some(key("ghost")), true, Some(key("bob")))]
    #[case::selected_other_platform(
        Some(AuthorKey::by_name(PlatformId::Kick, "alice")),
        true,
        Some(key("bob"))
    )]
    #[case::none_selected(None, true, Some(key("bob")))]
    #[case::empty_feed_selected(Some(key("alice")), false, None)]
    #[case::empty_feed(None, false, None)]
    fn displayed_viewer_is_selected_author_in_feed_else_newest(
        #[case] selected: Option<AuthorKey>,
        #[case] feed_has_rows: bool,
        #[case] expected: Option<AuthorKey>,
    ) {
        let rows = if feed_has_rows {
            vec![msg("alice", vec![]), msg("bob", vec![])]
        } else {
            Vec::new()
        };

        assert_eq!(
            displayed_viewer(selected.as_ref(), feed_of(&rows).authors()),
            expected
        );
    }

    #[rstest]
    #[case::chat_name(AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"), Some("alice_new"))]
    #[case::stored_name(AuthorKey::by_viewer_id(PlatformId::Twitch, "t2"), Some("bob"))]
    #[case::name_key(AuthorKey::by_name(PlatformId::Twitch, "carol"), Some("carol"))]
    #[case::unknown(AuthorKey::by_viewer_id(PlatformId::Twitch, "t3"), None)]
    fn current_name_prefers_chat_then_stored_then_name_key(
        #[case] key: AuthorKey,
        #[case] expected: Option<&str>,
    ) {
        let feed = feed_of(&[spoken(PlatformId::Twitch, "t1", "alice_new")]);
        let directory = ViewerDirectory::new(vec![
            stored(PlatformId::Twitch, "t1", "alice_old"),
            stored(PlatformId::Twitch, "t2", "bob"),
        ]);

        assert_eq!(
            current_name(&key, feed.authors(), &directory).as_deref(),
            expected
        );
    }

    mod directory {
        use super::*;

        #[test]
        fn shared_username_resolves_to_first_listed_viewer() {
            let now = OffsetDateTime::now_utc();
            let directory = ViewerDirectory::new(vec![
                viewer("alice", now, now),
                viewer("alice", now - Duration::days(1), now),
            ]);

            assert_eq!(directory.get(&key("alice")).unwrap().first_seen_at, now);
        }

        #[rstest]
        #[case::twitch_id(AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"), Some("t1"))]
        #[case::twitch_name(AuthorKey::by_name(PlatformId::Twitch, "alice"), Some("t1"))]
        #[case::kick_id(AuthorKey::by_viewer_id(PlatformId::Kick, "k1"), Some("k1"))]
        #[case::kick_name(AuthorKey::by_name(PlatformId::Kick, "bob"), Some("k1"))]
        #[case::id_on_other_platform(AuthorKey::by_viewer_id(PlatformId::Kick, "t1"), None)]
        #[case::name_on_other_platform(AuthorKey::by_name(PlatformId::YouTube, "alice"), None)]
        #[case::name_as_id(AuthorKey::by_viewer_id(PlatformId::Twitch, "alice"), None)]
        #[case::id_as_name(AuthorKey::by_name(PlatformId::Twitch, "t1"), None)]
        #[case::unknown_name(AuthorKey::by_name(PlatformId::Twitch, "bob"), None)]
        fn get_matches_platform_with_id_or_username(
            #[case] key: AuthorKey,
            #[case] expected: Option<&str>,
        ) {
            let directory = ViewerDirectory::new(vec![
                stored(PlatformId::Twitch, "t1", "alice"),
                stored(PlatformId::Kick, "k1", "bob"),
            ]);

            assert_eq!(
                directory.get(&key).map(|viewer| viewer.viewer_id.as_str()),
                expected
            );
        }

        #[rstest]
        #[case::by_id(AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"))]
        #[case::by_name(AuthorKey::by_name(PlatformId::Twitch, "alice"))]
        fn absorb_new_viewer_indexes_it(#[case] key: AuthorKey) {
            let alice = stored(PlatformId::Twitch, "t1", "alice");
            let mut directory = ViewerDirectory::default();

            directory.absorb(vec![alice.clone()]);

            assert_eq!(directory.get(&key), Some(&alice));
        }

        #[test]
        fn absorb_new_viewer_reports_change() {
            let mut directory = ViewerDirectory::default();

            assert!(directory.absorb(vec![stored(PlatformId::Twitch, "t1", "alice")]));
        }

        #[test]
        fn absorb_unchanged_viewer_reports_nothing() {
            let alice = stored(PlatformId::Twitch, "t1", "alice");
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![alice.clone()]);

            assert!(!directory.absorb(vec![alice]));
        }

        #[test]
        fn absorb_newer_row_reindexes_viewer_under_id_with_new_name() {
            let alice = stored(PlatformId::Twitch, "t1", "alice");
            let fresh = renamed(alice.clone(), "alice_new");
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![alice]);

            let changed = directory.absorb(vec![fresh.clone()]);

            assert_eq!(
                (
                    changed,
                    directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "t1")),
                    directory.get(&AuthorKey::by_name(PlatformId::Twitch, "alice_new")),
                ),
                (true, Some(&fresh), Some(&fresh))
            );
        }

        fn same_id_on_two_platforms() -> (Viewer, Viewer, ViewerDirectory) {
            let on_twitch = stored(PlatformId::Twitch, "same-id", "alice");
            let on_kick = stored(PlatformId::Kick, "same-id", "alice");
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![on_twitch.clone()]);
            directory.absorb(vec![on_kick.clone()]);
            (on_twitch, on_kick, directory)
        }

        #[test]
        fn absorb_keeps_viewer_met_earlier() {
            let (on_twitch, _, directory) = same_id_on_two_platforms();

            assert_eq!(
                (
                    directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "same-id")),
                    directory.get(&AuthorKey::by_name(PlatformId::Twitch, "alice")),
                ),
                (Some(&on_twitch), Some(&on_twitch))
            );
        }

        #[test]
        fn absorb_keeps_platforms_apart() {
            let (_, on_kick, directory) = same_id_on_two_platforms();

            assert_eq!(
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Kick, "same-id")),
                Some(&on_kick)
            );
        }

        fn forgotten_twitch() -> (bool, Viewer, Viewer, ViewerDirectory) {
            let bob = stored(PlatformId::Kick, "k1", "bob");
            let dan = stored(PlatformId::Kick, "k2", "dan");
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![
                stored(PlatformId::Twitch, "t1", "alice"),
                bob.clone(),
                stored(PlatformId::Twitch, "t2", "carol"),
                dan.clone(),
            ]);
            let changed = directory.forget_platform(PlatformId::Twitch);
            (changed, bob, dan, directory)
        }

        #[test]
        fn forget_platform_drops_its_viewers() {
            let (changed, _, _, directory) = forgotten_twitch();

            assert_eq!(
                (
                    changed,
                    directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "t1")),
                    directory.get(&AuthorKey::by_name(PlatformId::Twitch, "carol")),
                ),
                (true, None, None)
            );
        }

        #[test]
        fn forget_platform_keeps_others_findable_by_either_key() {
            let (_, bob, dan, directory) = forgotten_twitch();

            assert_eq!(
                (
                    directory.get(&AuthorKey::by_viewer_id(PlatformId::Kick, "k1")),
                    directory.get(&AuthorKey::by_name(PlatformId::Kick, "dan")),
                ),
                (Some(&bob), Some(&dan))
            );
        }

        #[test]
        fn forget_platform_without_stored_viewer_reports_no_change() {
            let mut directory = ViewerDirectory::default();
            directory.absorb(vec![stored(PlatformId::Kick, "k1", "bob")]);

            assert!(!directory.forget_platform(PlatformId::Twitch));
        }
    }
}
