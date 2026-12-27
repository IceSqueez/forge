use std::collections::HashMap;

use forge_storage::{ChatAuthorKey, ChatAuthorTally};
use forge_types::PlatformId;
use time::Duration;

use crate::chat_author::{AuthorHandle, AuthorKey};
use crate::chat_feed::{ChatFeed, ChatMessage};

pub(crate) fn stored_author(key: &AuthorKey) -> Option<ChatAuthorKey> {
    match &key.handle {
        AuthorHandle::ViewerId(id) => Some(ChatAuthorKey {
            source: key.platform,
            author_id: id.to_string(),
        }),
        AuthorHandle::Name(_) => None,
    }
}

fn newer_than_stored(tally: Option<&ChatAuthorTally>, message: &ChatMessage) -> bool {
    match tally.and_then(|tally| tally.newest_at) {
        None => true,
        Some(newest) => newest
            .checked_add(Duration::MILLISECOND)
            .is_some_and(|first_unsaved| message.received_at >= first_unsaved),
    }
}

#[derive(Default)]
pub(crate) struct ViewerMessages {
    stored: HashMap<AuthorKey, ChatAuthorTally>,
    unsaved: HashMap<AuthorKey, Vec<ChatMessage>>,
    scanned_through: u64,
    held: Option<AuthorKey>,
}

impl ViewerMessages {
    pub(crate) fn count(&self, key: &AuthorKey) -> u64 {
        let stored = self.stored.get(key).map_or(0, |tally| tally.messages);
        stored.saturating_add(self.unsaved(key).len() as u64)
    }

    pub(crate) fn stored_tally(&self, key: &AuthorKey) -> Option<ChatAuthorTally> {
        self.stored.get(key).copied()
    }

    pub(crate) fn unsaved(&self, key: &AuthorKey) -> &[ChatMessage] {
        self.unsaved.get(key).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn absorb(&mut self, feed: &ChatFeed) -> bool {
        let from = self.scanned_through.max(feed.start_seq());
        self.scanned_through = feed.end_seq();
        let mut changed = false;
        for message in (from..feed.end_seq()).filter_map(|seq| feed.get(seq)) {
            changed |= self.note(message, None);
        }
        changed
    }

    pub(crate) fn replace_tallies(
        &mut self,
        tallies: impl IntoIterator<Item = (AuthorKey, ChatAuthorTally)>,
        feed: &ChatFeed,
    ) {
        let mut stored: HashMap<AuthorKey, ChatAuthorTally> = tallies.into_iter().collect();
        let mut unsaved = HashMap::new();
        if let Some(held) = &self.held {
            match self.stored.remove(held) {
                Some(tally) => stored.insert(held.clone(), tally),
                None => stored.remove(held),
            };
            if let Some(rows) = self.unsaved.remove(held) {
                unsaved.insert(held.clone(), rows);
            }
        }
        self.stored = stored;
        self.unsaved = unsaved;
        let held = self.held.clone();
        for message in (feed.start_seq()..feed.end_seq()).filter_map(|seq| feed.get(seq)) {
            self.note(message, held.as_ref());
        }
        self.scanned_through = feed.end_seq();
    }

    pub(crate) fn adopt(&mut self, key: &AuthorKey, tally: ChatAuthorTally, feed: &ChatFeed) {
        self.unsaved.remove(key);
        self.stored.insert(key.clone(), tally);
        for message in (feed.start_seq()..feed.end_seq()).filter_map(|seq| feed.get(seq)) {
            if message.author_key().as_ref() == Some(key) {
                self.note(message, None);
            }
        }
    }

    pub(crate) fn forget_platform(&mut self, platform: PlatformId, feed: &ChatFeed) -> bool {
        let before = (self.stored.len(), self.unsaved.len());
        self.stored.retain(|key, _| key.platform != platform);
        self.unsaved.retain(|key, _| key.platform != platform);
        if self
            .held
            .as_ref()
            .is_some_and(|key| key.platform == platform)
        {
            self.held = None;
        }
        self.scanned_through = feed.end_seq();
        before != (self.stored.len(), self.unsaved.len())
    }

    pub(crate) fn hold(&mut self, key: AuthorKey) {
        self.held = Some(key);
    }

    pub(crate) fn release(&mut self) {
        self.held = None;
    }

    fn note(&mut self, message: &ChatMessage, skip: Option<&AuthorKey>) -> bool {
        if message.is_event {
            return false;
        }
        let Some(key) = message.author_key() else {
            return false;
        };
        if skip == Some(&key) || !newer_than_stored(self.stored.get(&key), message) {
            return false;
        }
        let rows = self.unsaved.entry(key).or_default();
        if !message.id.is_empty() && rows.iter().any(|row| row.id == message.id) {
            return false;
        }
        rows.push(message.clone());
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::chat_row::ChatBody;
    use forge_storage::{ChatAuthorKey, ChatAuthorTally};
    use forge_types::{EventId, PlatformId};
    use rstest::rstest;
    use time::{Duration, OffsetDateTime};

    use super::{ViewerMessages, stored_author};
    use crate::chat_author::AuthorKey;
    use crate::chat_feed::{ChatFeed, ChatMessage};

    type Author = (PlatformId, Option<&'static str>, &'static str);

    const ANN: Author = (PlatformId::Twitch, Some("42"), "ann");
    const BOB: Author = (PlatformId::Twitch, Some("7"), "bob");
    const ANN_BY_NAME: Author = (PlatformId::Kick, None, "ann");

    fn base() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()
    }

    fn secs(at: i64) -> OffsetDateTime {
        base() + Duration::seconds(at)
    }

    fn key_of((platform, id, name): Author) -> AuthorKey {
        match id {
            Some(id) => AuthorKey::by_viewer_id(platform, id),
            None => AuthorKey::by_name(platform, name),
        }
    }

    fn line_at(id: &str, at: OffsetDateTime, (platform, author_id, name): Author) -> ChatMessage {
        ChatMessage {
            id: id.to_owned().into(),
            event_id: EventId::new(),
            received_at: at,
            platform,
            badges: vec![],
            username: name.into(),
            author_id: author_id.map(Into::into),
            author_color: None,
            body: ChatBody::Message("hi".into()),
            is_event: false,
            is_bot: false,
            moderated: false,
            reply: None,
        }
    }

    fn line(id: &str, at: i64, author: Author) -> ChatMessage {
        line_at(id, secs(at), author)
    }

    fn tally(messages: u64, newest: Option<i64>) -> ChatAuthorTally {
        ChatAuthorTally {
            messages,
            newest_at: newest.map(secs),
        }
    }

    fn feed_of(messages: Vec<ChatMessage>) -> ChatFeed {
        let mut feed = ChatFeed::default();
        for message in messages {
            feed.push(message);
        }
        feed
    }

    fn absorbed(feed: &ChatFeed) -> ViewerMessages {
        let mut ledger = ViewerMessages::default();
        ledger.absorb(feed);
        ledger
    }

    fn refresh(
        ledger: &mut ViewerMessages,
        feed: &ChatFeed,
        tallies: Vec<(Author, ChatAuthorTally)>,
    ) {
        ledger.replace_tallies(
            tallies
                .into_iter()
                .map(|(author, tally)| (key_of(author), tally)),
            feed,
        );
    }

    fn unsaved_ids(ledger: &ViewerMessages, author: Author) -> Vec<String> {
        ledger
            .unsaved(&key_of(author))
            .iter()
            .map(|message| message.id.to_string())
            .collect()
    }

    #[rstest]
    #[case::twitch(AuthorKey::by_viewer_id(PlatformId::Twitch, "42"), Some((PlatformId::Twitch, "42")))]
    #[case::youtube(AuthorKey::by_viewer_id(PlatformId::YouTube, "UCx"), Some((PlatformId::YouTube, "UCx")))]
    #[case::kick(AuthorKey::by_viewer_id(PlatformId::Kick, "9"), Some((PlatformId::Kick, "9")))]
    #[case::name_only_skipped(AuthorKey::by_name(PlatformId::Kick, "ann"), None)]
    fn stored_author_asks_by_viewer_id_on_viewer_platform(
        #[case] key: AuthorKey,
        #[case] expected: Option<(PlatformId, &str)>,
    ) {
        let expected = expected.map(|(source, id)| ChatAuthorKey {
            source,
            author_id: id.to_owned(),
        });

        assert_eq!(stored_author(&key), expected);
    }

    fn event_line() -> ChatMessage {
        let mut event = line("e1", 20, ANN);
        event.is_event = true;
        event
    }

    fn absorb_steps() -> Vec<(bool, u64)> {
        let mut feed = feed_of(vec![line("m1", 10, ANN)]);
        let mut ledger = ViewerMessages::default();
        let mut steps = Vec::new();

        steps.push((ledger.absorb(&feed), ledger.count(&key_of(ANN))));
        steps.push((ledger.absorb(&feed), ledger.count(&key_of(ANN))));
        feed.push(line("b1", 20, BOB));
        steps.push((ledger.absorb(&feed), ledger.count(&key_of(ANN))));
        feed.push(line("m2", 30, ANN));
        steps.push((ledger.absorb(&feed), ledger.count(&key_of(ANN))));
        steps
    }

    fn ann_held_then_refreshed() -> ViewerMessages {
        let feed = feed_of(vec![
            line("m1", 10, ANN),
            line("m2", 20, ANN),
            line("b1", 10, BOB),
        ]);
        let mut ledger = absorbed(&feed);
        refresh(
            &mut ledger,
            &feed,
            vec![(ANN, tally(5, Some(10))), (BOB, tally(3, Some(10)))],
        );
        ledger.hold(key_of(ANN));
        refresh(
            &mut ledger,
            &feed,
            vec![(ANN, tally(9, Some(20))), (BOB, tally(8, Some(10)))],
        );
        ledger
    }

    fn erase(ledger: &mut ViewerMessages, feed: &mut ChatFeed, platform: PlatformId) -> bool {
        feed.forget_platform(platform);
        ledger.forget_platform(platform, feed)
    }

    fn twitch_erased() -> (bool, ViewerMessages) {
        let mut feed = feed_of(vec![line("m1", 10, ANN), line("k1", 10, ANN_BY_NAME)]);
        let mut ledger = absorbed(&feed);
        let changed = erase(&mut ledger, &mut feed, PlatformId::Twitch);
        (changed, ledger)
    }

    mod count {
        use super::*;

        #[test]
        fn adds_feed_lines_newer_than_newest_stored_row_to_tally() {
            let feed = feed_of(vec![
                line("m1", 10, ANN),
                line("m2", 20, ANN),
                line("m3", 30, ANN),
                line("m4", 40, ANN),
            ]);
            let mut ledger = absorbed(&feed);

            refresh(&mut ledger, &feed, vec![(ANN, tally(5, Some(20)))]);

            assert_eq!(
                (ledger.count(&key_of(ANN)), unsaved_ids(&ledger, ANN)),
                (7, vec!["m3".to_owned(), "m4".to_owned()])
            );
        }

        #[rstest]
        #[case::before(-1_000_000, 1)]
        #[case::equal(0, 1)]
        #[case::sub_millisecond(999_999, 1)]
        #[case::one_millisecond(1_000_000, 2)]
        #[case::past_millisecond(1_000_001, 2)]
        fn line_unsaved_only_from_one_millisecond_after_newest_stored_row(
            #[case] offset_nanos: i64,
            #[case] expected: u64,
        ) {
            let at = base() + Duration::nanoseconds(offset_nanos);
            let feed = feed_of(vec![line_at("m1", at, ANN)]);
            let mut ledger = absorbed(&feed);

            refresh(&mut ledger, &feed, vec![(ANN, tally(1, Some(0)))]);

            assert_eq!(ledger.count(&key_of(ANN)), expected);
        }

        #[rstest]
        #[case::no_tally(vec![])]
        #[case::empty_tally(vec![(ANN, tally(0, None))])]
        fn viewer_without_stored_rows_counts_every_feed_line(
            #[case] tallies: Vec<(Author, ChatAuthorTally)>,
        ) {
            let feed = feed_of(vec![line("m1", 10, ANN), line("m2", 20, ANN)]);
            let mut ledger = absorbed(&feed);

            refresh(&mut ledger, &feed, tallies);

            assert_eq!(ledger.count(&key_of(ANN)), 2);
        }

        #[rstest]
        #[case::event_line(event_line())]
        #[case::other_viewer(line("b1", 30, BOB))]
        #[case::same_id_other_platform(line("y1", 40, (PlatformId::YouTube, Some("42"), "ann")))]
        fn skips_foreign_line(#[case] foreign: ChatMessage) {
            let feed = feed_of(vec![line("m1", 10, ANN), foreign]);

            assert_eq!(absorbed(&feed).count(&key_of(ANN)), 1);
        }

        #[rstest]
        #[case::repeated_id("m1", 1)]
        #[case::without_id("", 2)]
        fn dedups_only_lines_with_id(#[case] id: &str, #[case] expected: u64) {
            let feed = feed_of(vec![line(id, 10, ANN), line(id, 10, ANN)]);

            assert_eq!(absorbed(&feed).count(&key_of(ANN)), expected);
        }
    }

    mod absorb {
        use super::*;

        #[test]
        fn counts_each_feed_line_once() {
            let counts: Vec<u64> = absorb_steps().into_iter().map(|(_, count)| count).collect();

            assert_eq!(counts, [1, 1, 1, 2]);
        }

        #[test]
        fn reports_change_only_for_new_lines() {
            let changes: Vec<bool> = absorb_steps()
                .into_iter()
                .map(|(changed, _)| changed)
                .collect();

            assert_eq!(changes, [true, false, true, true]);
        }

        #[test]
        fn evicted_line_stays_counted() {
            let mut feed = ChatFeed::default();
            feed.set_capacity(2);
            let mut ledger = ViewerMessages::default();

            for (ix, at) in [10, 20, 30].into_iter().enumerate() {
                feed.push(line(&format!("m{ix}"), at, ANN));
                ledger.absorb(&feed);
            }

            assert_eq!(ledger.count(&key_of(ANN)), 3);
        }
    }

    mod refresh {
        use super::*;

        #[test]
        fn name_only_viewer_keeps_feed_count() {
            let feed = feed_of(vec![
                line("n1", 10, ANN_BY_NAME),
                line("n2", 20, ANN_BY_NAME),
            ]);
            let mut ledger = absorbed(&feed);

            refresh(&mut ledger, &feed, vec![(ANN, tally(9, Some(30)))]);

            assert_eq!(ledger.count(&key_of(ANN_BY_NAME)), 2);
        }

        #[test]
        fn flushed_lines_not_counted_twice() {
            let feed = feed_of(vec![
                line("m1", 10, ANN),
                line("m2", 20, ANN),
                line("m3", 30, ANN),
                line("m4", 40, ANN),
            ]);
            let mut ledger = absorbed(&feed);
            refresh(&mut ledger, &feed, vec![(ANN, tally(2, Some(20)))]);
            let before_flush = ledger.count(&key_of(ANN));

            refresh(&mut ledger, &feed, vec![(ANN, tally(4, Some(40)))]);

            assert_eq!((before_flush, ledger.count(&key_of(ANN))), (4, 4));
        }

        #[test]
        fn retention_prune_lowers_count_to_stored() {
            let feed = feed_of(vec![line("m1", 10, ANN), line("m2", 20, ANN)]);
            let mut ledger = absorbed(&feed);
            refresh(&mut ledger, &feed, vec![(ANN, tally(250, Some(20)))]);

            refresh(&mut ledger, &feed, vec![(ANN, tally(100, Some(20)))]);

            assert_eq!(ledger.count(&key_of(ANN)), 100);
        }
    }

    mod hold {
        use super::*;

        #[test]
        fn keeps_held_count_through_refresh() {
            assert_eq!(ann_held_then_refreshed().count(&key_of(ANN)), 6);
        }

        #[test]
        fn others_follow_storage() {
            assert_eq!(ann_held_then_refreshed().count(&key_of(BOB)), 8);
        }

        #[test]
        fn without_stored_tally_stays_feed_only() {
            let feed = feed_of(vec![line("m1", 10, ANN), line("m2", 20, ANN)]);
            let mut ledger = absorbed(&feed);
            ledger.hold(key_of(ANN));

            refresh(&mut ledger, &feed, vec![(ANN, tally(9, Some(20)))]);

            assert_eq!(ledger.count(&key_of(ANN)), 2);
        }

        #[test]
        fn counts_lines_sent_while_held() {
            let mut feed = feed_of(vec![line("m1", 10, ANN)]);
            let mut ledger = absorbed(&feed);
            refresh(&mut ledger, &feed, vec![(ANN, tally(5, Some(10)))]);
            ledger.hold(key_of(ANN));

            feed.push(line("m2", 20, ANN));
            ledger.absorb(&feed);
            refresh(&mut ledger, &feed, vec![(ANN, tally(6, Some(20)))]);

            assert_eq!(
                (ledger.count(&key_of(ANN)), unsaved_ids(&ledger, ANN)),
                (6, vec!["m2".to_owned()])
            );
        }

        #[test]
        fn release_lets_next_refresh_move_count() {
            let feed = feed_of(vec![line("m1", 10, ANN)]);
            let mut ledger = absorbed(&feed);
            refresh(&mut ledger, &feed, vec![(ANN, tally(5, Some(10)))]);
            ledger.hold(key_of(ANN));
            refresh(&mut ledger, &feed, vec![(ANN, tally(9, Some(10)))]);

            ledger.release();
            refresh(&mut ledger, &feed, vec![(ANN, tally(9, Some(10)))]);

            assert_eq!(ledger.count(&key_of(ANN)), 9);
        }

        #[test]
        fn keeps_adopted_tally_through_refresh() {
            let feed = feed_of(vec![line("m1", 10, ANN)]);
            let mut ledger = absorbed(&feed);
            ledger.hold(key_of(ANN));
            ledger.adopt(&key_of(ANN), tally(130, Some(10)), &feed);

            refresh(&mut ledger, &feed, vec![(ANN, tally(100, Some(10)))]);

            assert_eq!(
                ledger.stored_tally(&key_of(ANN)),
                Some(tally(130, Some(10)))
            );
        }
    }

    mod adopt {
        use super::*;

        #[test]
        fn recounts_feed_lines_newer_than_page() {
            let feed = feed_of(vec![
                line("m1", 10, ANN),
                line("m2", 20, ANN),
                line("m3", 30, ANN),
            ]);
            let mut ledger = absorbed(&feed);
            ledger.hold(key_of(ANN));

            ledger.adopt(&key_of(ANN), tally(5, Some(20)), &feed);

            assert_eq!(
                (ledger.count(&key_of(ANN)), unsaved_ids(&ledger, ANN)),
                (6, vec!["m3".to_owned()])
            );
        }

        #[test]
        fn leaves_other_viewers_alone() {
            let feed = feed_of(vec![line("m1", 10, ANN), line("b1", 10, BOB)]);
            let mut ledger = absorbed(&feed);
            refresh(&mut ledger, &feed, vec![(BOB, tally(4, Some(10)))]);

            ledger.adopt(&key_of(ANN), tally(5, Some(10)), &feed);

            assert_eq!(ledger.count(&key_of(BOB)), 4);
        }
    }

    mod erase {
        use super::*;

        #[test]
        fn zeroes_platform_viewers() {
            let (changed, ledger) = twitch_erased();

            assert_eq!((changed, ledger.count(&key_of(ANN))), (true, 0));
        }

        #[test]
        fn keeps_other_platforms_counting() {
            let (_, ledger) = twitch_erased();

            assert_eq!(ledger.count(&key_of(ANN_BY_NAME)), 1);
        }

        #[test]
        fn renumbered_line_not_recounted() {
            let mut feed = feed_of(vec![line("", 10, ANN_BY_NAME), line("", 20, ANN)]);
            let mut ledger = absorbed(&feed);
            erase(&mut ledger, &mut feed, PlatformId::Twitch);

            ledger.absorb(&feed);

            assert_eq!(ledger.count(&key_of(ANN_BY_NAME)), 1);
        }

        #[test]
        fn releases_hold_on_platform() {
            let mut feed = feed_of(vec![line("m1", 10, ANN)]);
            let mut ledger = absorbed(&feed);
            ledger.hold(key_of(ANN));
            erase(&mut ledger, &mut feed, PlatformId::Twitch);

            refresh(&mut ledger, &feed, vec![(ANN, tally(9, Some(20)))]);

            assert_eq!(ledger.count(&key_of(ANN)), 9);
        }

        #[test]
        fn uncounted_platform_is_no_change() {
            let mut feed = feed_of(vec![line("k1", 10, ANN_BY_NAME)]);
            let mut ledger = absorbed(&feed);

            assert!(!erase(&mut ledger, &mut feed, PlatformId::YouTube));
        }
    }
}
