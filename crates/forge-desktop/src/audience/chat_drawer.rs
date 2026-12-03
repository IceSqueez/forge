use crate::integrations::platform_visuals::BadgeKind;
use std::collections::HashMap;

use forge_components::{ForgePalette, fmt_display_relative, hash_accent};
use forge_storage::Viewer;
use forge_types::PlatformId;
use gpui::{Rgba, SharedString};
use time::OffsetDateTime;

use crate::audience::chat_author::AuthorKey;
use crate::audience::chat_feed::{AuthorActivity, AuthorIndex};
use crate::audience::chat_viewer_messages::ViewerMessages;

pub(crate) const DASH: &str = "-";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubStatus {
    Unlimited,
    Subscribed,
    None,
}

#[derive(Clone)]
pub(crate) struct ViewerSummary {
    pub key: AuthorKey,
    pub username: String,
    pub role: Option<BadgeKind>,
    pub message_count: u64,
    pub last_seen_at: OffsetDateTime,
    pub avatar_letter: char,
    pub avatar_color: Rgba,
    pub sub: SubStatus,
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

    pub(crate) fn get(&self, key: &AuthorKey) -> Option<&Viewer> {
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

pub(crate) fn enrich_with_storage(
    mut summary: ViewerSummary,
    viewer: Option<&Viewer>,
) -> ViewerSummary {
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
    use crate::audience::chat_row::ChatBody;
    use crate::integrations::platform_visuals::BadgeKind;
    use forge_components::{
        ClockStyle, DateFormatChoice, DisplayFormats, FORGE_DEFAULT, FirstWeekday,
        install_display_formats,
    };
    use forge_storage::Viewer;
    use forge_types::PlatformId;
    use time::{Duration, OffsetDateTime};

    use super::{
        SubStatus, ViewerDirectory, author_summary, current_name, displayed_viewer, drawer_matches,
        enrich_with_storage, selected_summary, sub_status,
    };
    use crate::audience::chat_author::AuthorKey;
    use crate::audience::chat_feed::{ChatFeed, ChatMessage};
    use crate::audience::chat_viewer_messages::ViewerMessages;

    fn key(name: &str) -> AuthorKey {
        AuthorKey::by_name(PlatformId::Twitch, name)
    }

    fn feed_of(messages: &[ChatMessage]) -> ChatFeed {
        let mut feed = ChatFeed::new();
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
            custom_greeting: false,
        }
    }

    #[test]
    fn drawer_matches_is_empty_or_case_insensitive_substring() {
        let cases = [
            ("Alice", "", true),
            ("Alice", "ali", true),
            ("Alice", "lic", true),
            ("Alice", "bob", false),
            ("Alice", "alicee", false),
        ];
        for (username, search, expected) in cases {
            assert_eq!(
                drawer_matches(username, search),
                expected,
                "username={username:?} search={search:?}"
            );
        }
    }

    #[test]
    fn synthesize_uses_latest_role_and_counts_only_that_author() {
        let messages = [
            msg("alice", vec![BadgeKind::Broadcaster]),
            msg("bob", vec![BadgeKind::Moderator]),
            msg("alice", vec![BadgeKind::Vip, BadgeKind::Subscriber]),
        ];
        let summary = synthesize_from_chat("alice", &messages).unwrap();
        assert_eq!(summary.message_count, 2);
        assert_eq!(summary.role, Some(BadgeKind::Vip));
        assert_eq!(summary.avatar_letter, 'A');
    }

    #[test]
    fn synthesize_role_is_none_when_latest_row_has_no_badges() {
        let messages = [msg("alice", vec![])];
        let summary = synthesize_from_chat("alice", &messages).unwrap();
        assert_eq!(summary.role, None);
    }

    #[test]
    fn synthesize_returns_none_when_author_absent() {
        let messages = [msg("alice", vec![])];
        assert!(synthesize_from_chat("ghost", &messages).is_none());
    }

    #[test]
    fn enrich_overlays_last_seen_and_leaves_count_and_role_untouched() {
        let messages = [msg("alice", vec![BadgeKind::Subscriber])];
        let summary = synthesize_from_chat("alice", &messages).unwrap();
        assert_eq!(summary.message_count, 1);

        let now = OffsetDateTime::now_utc();
        let stored = viewer(
            "alice",
            now - Duration::minutes(120),
            now - Duration::days(2),
        );
        let enriched = enrich_with_storage(summary, Some(&stored));

        assert_eq!(enriched.message_count, 1);
        assert_eq!(enriched.last_seen_label(), "fmt_relative_days");
        assert_eq!(enriched.role, Some(BadgeKind::Subscriber));
        assert!(enriched.sub == SubStatus::Subscribed);
    }

    #[test]
    fn enrich_leaves_synthesized_values_when_no_viewer_matches() {
        let messages = [msg("alice", vec![])];
        let summary = synthesize_from_chat("alice", &messages).unwrap();
        let now = OffsetDateTime::now_utc();
        let other = viewer("someone-else", now, now);
        let enriched = enrich_with_storage(
            summary,
            ViewerDirectory::new(vec![other]).get(&key("alice")),
        );

        assert_eq!(enriched.message_count, 1);
        assert_eq!(enriched.last_seen_label(), "fmt_relative_seconds");
    }

    #[test]
    fn last_seen_label_follows_the_date_format_installed_after_the_summary_was_built() {
        let messages = [msg("alice", vec![])];
        let summary = synthesize_from_chat("alice", &messages).unwrap();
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

    #[test]
    fn sub_status_derives_from_role() {
        let cases = [
            (Some(BadgeKind::Broadcaster), SubStatus::Unlimited),
            (Some(BadgeKind::Subscriber), SubStatus::Subscribed),
            (Some(BadgeKind::Founder), SubStatus::Subscribed),
            (Some(BadgeKind::Moderator), SubStatus::None),
            (Some(BadgeKind::Vip), SubStatus::None),
            (None, SubStatus::None),
        ];
        for (role, expected) in cases {
            assert!(sub_status(role) == expected, "role={role:?}");
        }
    }

    #[test]
    fn the_card_shows_the_selected_viewer_while_in_the_feed_else_the_newest_author() {
        let alice_then_bob = [msg("alice", vec![]), msg("bob", vec![])];
        for (selected, messages, expected) in [
            (Some(key("alice")), &alice_then_bob[..], Some(key("alice"))),
            (Some(key("ghost")), &alice_then_bob[..], Some(key("bob"))),
            (
                Some(AuthorKey::by_name(PlatformId::Kick, "alice")),
                &alice_then_bob[..],
                Some(key("bob")),
            ),
            (None, &alice_then_bob[..], Some(key("bob"))),
            (Some(key("alice")), &[][..], None),
            (None, &[][..], None),
        ] {
            assert_eq!(
                displayed_viewer(selected.as_ref(), feed_of(messages).authors()),
                expected,
                "selected {selected:?}"
            );
        }
    }

    #[test]
    fn selected_summary_uses_the_selected_author() {
        let messages = [msg("alice", vec![]), msg("bob", vec![])];
        let feed = feed_of(&messages);
        let summary = selected_summary(
            Some(&key("alice")),
            feed.authors(),
            &ViewerDirectory::default(),
            &ledger_of(&feed),
            &FORGE_DEFAULT,
        )
        .unwrap();
        assert_eq!(summary.username, "alice");
    }

    #[test]
    fn viewer_directory_resolves_a_shared_username_to_the_first_listed_viewer() {
        let now = OffsetDateTime::now_utc();
        let directory = ViewerDirectory::new(vec![
            viewer("alice", now, now),
            viewer("alice", now - Duration::days(1), now),
        ]);

        assert_eq!(directory.get(&key("alice")).unwrap().first_seen_at, now);
        assert!(directory.get(&key("bob")).is_none());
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

    #[test]
    fn viewer_directory_finds_a_viewer_by_platform_and_id_or_platform_and_username_only() {
        let directory = ViewerDirectory::new(vec![
            stored(PlatformId::Twitch, "t1", "alice"),
            stored(PlatformId::Kick, "k1", "bob"),
        ]);
        for (key, expected) in [
            (
                AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"),
                Some("t1"),
            ),
            (AuthorKey::by_name(PlatformId::Twitch, "alice"), Some("t1")),
            (AuthorKey::by_viewer_id(PlatformId::Kick, "k1"), Some("k1")),
            (AuthorKey::by_name(PlatformId::Kick, "bob"), Some("k1")),
            (AuthorKey::by_viewer_id(PlatformId::Kick, "t1"), None),
            (AuthorKey::by_name(PlatformId::YouTube, "alice"), None),
            (AuthorKey::by_viewer_id(PlatformId::Twitch, "alice"), None),
            (AuthorKey::by_name(PlatformId::Twitch, "t1"), None),
        ] {
            assert_eq!(
                directory.get(&key).map(|viewer| viewer.viewer_id.as_str()),
                expected,
                "{key:?}"
            );
        }
    }

    #[test]
    fn a_renamed_viewer_card_shows_the_chat_name_and_the_message_count_found_by_id() {
        let feed = feed_of(&[spoken(PlatformId::Twitch, "t1", "alice_new")]);
        let directory = ViewerDirectory::new(vec![stored(PlatformId::Twitch, "t1", "alice_old")]);

        let summary = author_summary(
            &AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"),
            feed.authors(),
            &directory,
            &ledger_of(&feed),
            &FORGE_DEFAULT,
        )
        .unwrap();

        assert_eq!(
            (summary.username.as_str(), summary.message_count),
            ("alice_new", 1)
        );
    }

    #[test]
    fn current_name_prefers_the_chat_name_then_the_stored_name_then_the_name_key() {
        let feed = feed_of(&[spoken(PlatformId::Twitch, "t1", "alice_new")]);
        let directory = ViewerDirectory::new(vec![
            stored(PlatformId::Twitch, "t1", "alice_old"),
            stored(PlatformId::Twitch, "t2", "bob"),
        ]);
        for (key, expected) in [
            (
                AuthorKey::by_viewer_id(PlatformId::Twitch, "t1"),
                Some("alice_new"),
            ),
            (
                AuthorKey::by_viewer_id(PlatformId::Twitch, "t2"),
                Some("bob"),
            ),
            (
                AuthorKey::by_name(PlatformId::Twitch, "carol"),
                Some("carol"),
            ),
            (AuthorKey::by_viewer_id(PlatformId::Twitch, "t3"), None),
        ] {
            assert_eq!(
                current_name(&key, feed.authors(), &directory).as_deref(),
                expected,
                "{key:?}"
            );
        }
    }

    fn renamed(mut viewer: Viewer, username: &str) -> Viewer {
        viewer.username = username.to_owned();
        viewer
    }

    #[test]
    fn absorbing_a_new_viewer_reports_a_change_and_answers_by_id_and_by_name() {
        let alice = stored(PlatformId::Twitch, "t1", "alice");
        let mut directory = ViewerDirectory::default();

        let changed = directory.absorb(vec![alice.clone()]);

        assert_eq!(
            (
                changed,
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "t1")),
                directory.get(&AuthorKey::by_name(PlatformId::Twitch, "alice")),
            ),
            (true, Some(&alice), Some(&alice))
        );
    }

    #[test]
    fn absorbing_a_viewer_unchanged_reports_nothing() {
        let alice = stored(PlatformId::Twitch, "t1", "alice");
        let mut directory = ViewerDirectory::default();
        directory.absorb(vec![alice.clone()]);

        assert!(!directory.absorb(vec![alice]));
    }

    #[test]
    fn absorbing_a_newer_row_replaces_the_viewer_under_its_id_and_its_new_name() {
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

    #[test]
    fn absorbing_keeps_a_viewer_met_earlier_and_keeps_platforms_apart() {
        let on_twitch = stored(PlatformId::Twitch, "same-id", "alice");
        let on_kick = stored(PlatformId::Kick, "same-id", "alice");
        let mut directory = ViewerDirectory::default();
        directory.absorb(vec![on_twitch.clone()]);

        directory.absorb(vec![on_kick.clone()]);

        assert_eq!(
            (
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "same-id")),
                directory.get(&AuthorKey::by_name(PlatformId::Twitch, "alice")),
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Kick, "same-id")),
            ),
            (Some(&on_twitch), Some(&on_twitch), Some(&on_kick))
        );
    }

    #[test]
    fn forgetting_a_platform_drops_its_viewers_and_keeps_the_rest_findable_by_id_and_name() {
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

        assert_eq!(
            (
                changed,
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Twitch, "t1")),
                directory.get(&AuthorKey::by_name(PlatformId::Twitch, "carol")),
                directory.get(&AuthorKey::by_viewer_id(PlatformId::Kick, "k1")),
                directory.get(&AuthorKey::by_name(PlatformId::Kick, "dan")),
            ),
            (true, None, None, Some(&bob), Some(&dan))
        );
    }

    #[test]
    fn forgetting_a_platform_with_no_stored_viewer_reports_no_change() {
        let mut directory = ViewerDirectory::default();
        directory.absorb(vec![stored(PlatformId::Kick, "k1", "bob")]);

        assert!(!directory.forget_platform(PlatformId::Twitch));
    }

    #[test]
    fn a_viewer_known_only_by_name_keeps_the_role_chat_gave_them_with_no_stored_row() {
        let badged = msg("alice", vec![BadgeKind::Subscriber]);
        let feed = feed_of(std::slice::from_ref(&badged));

        let summary = author_summary(
            &key("alice"),
            feed.authors(),
            &ViewerDirectory::default(),
            &ledger_of(&feed),
            &FORGE_DEFAULT,
        )
        .unwrap();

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
    fn a_stored_row_changes_only_the_last_seen_time_of_a_chat_author() {
        let badged = msg("alice", vec![BadgeKind::Subscriber]);
        let feed = feed_of(std::slice::from_ref(&badged));
        let earlier = badged.received_at - Duration::days(3);
        let mut row = stored(PlatformId::Twitch, "t1", "alice");
        row.last_seen_at = earlier;
        let mut directory = ViewerDirectory::default();
        directory.absorb(vec![row]);

        let summary = author_summary(
            &key("alice"),
            feed.authors(),
            &directory,
            &ledger_of(&feed),
            &FORGE_DEFAULT,
        )
        .unwrap();

        assert_eq!(
            (summary.role, summary.last_seen_at),
            (Some(BadgeKind::Subscriber), earlier)
        );
    }
}
