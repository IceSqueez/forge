use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use forge_platform_core::{
    BanDuration, BanListUnavailable, RestrictionStatusOutcome, UnbanAbility, ViewerAction,
    ViewerRestriction,
};
use forge_types::PlatformId;
use time::OffsetDateTime;

const RETRY_FIRST_WAIT: Duration = Duration::from_secs(15);
const RETRY_LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);
const RETRY_ATTEMPTS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Restriction {
    Clear,
    Restricted {
        duration: BanDuration,
        unban: UnbanAbility,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IssuedRestriction {
    Timeout(Duration),
    Ban,
}

impl IssuedRestriction {
    pub(crate) fn of(action: &ViewerAction) -> Option<Self> {
        match action {
            ViewerAction::Ban => Some(Self::Ban),
            ViewerAction::Timeout { seconds } => Some(Self::Timeout(
                u64::try_from(*seconds)
                    .map(Duration::from_secs)
                    .unwrap_or_default(),
            )),
            ViewerAction::Shoutout | ViewerAction::Whisper(_) | ViewerAction::Unban => None,
        }
    }
}

impl Restriction {
    pub(crate) fn issued(issued: IssuedRestriction, now: OffsetDateTime) -> Self {
        let duration = match issued {
            IssuedRestriction::Ban => BanDuration::Permanent,
            IssuedRestriction::Timeout(length) => BanDuration::Until(now + length),
        };
        Self::Restricted {
            duration,
            unban: UnbanAbility::Allowed,
        }
    }

    fn of(restriction: &ViewerRestriction) -> Self {
        Self::Restricted {
            duration: restriction.duration,
            unban: restriction.unban,
        }
    }

    fn lapsed(self, now: OffsetDateTime) -> Self {
        match self {
            Self::Restricted {
                duration: BanDuration::Until(end),
                ..
            } if end <= now => Self::Clear,
            other => other,
        }
    }

    fn counts_down(self) -> bool {
        matches!(
            self,
            Self::Restricted {
                duration: BanDuration::Until(_),
                ..
            }
        )
    }
}

#[derive(Debug)]
pub(crate) struct ReadTicket {
    pub(crate) viewer_ids: Vec<String>,
    generation: u64,
    revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ListingTicket {
    generation: u64,
    revision: u64,
}

#[derive(Debug)]
struct Known {
    restriction: Restriction,
    revision: u64,
}

#[derive(Default)]
struct RetryPlan {
    failures: u32,
    due: Option<OffsetDateTime>,
}

impl RetryPlan {
    fn after_failure(&mut self, now: OffsetDateTime) {
        self.failures += 1;
        self.due = (self.failures <= RETRY_ATTEMPTS).then(|| now + retry_wait(self.failures));
    }
}

fn retry_wait(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1);
    2_u32
        .checked_pow(doublings)
        .and_then(|factor| RETRY_FIRST_WAIT.checked_mul(factor))
        .map_or(RETRY_LONGEST_WAIT, |wait| wait.min(RETRY_LONGEST_WAIT))
}

#[derive(Default)]
struct PlatformBook {
    generation: u64,
    revision: u64,
    known: HashMap<String, Known>,
    queued: BTreeSet<String>,
    in_flight: HashSet<String>,
    unanswered: HashSet<String>,
    retry: RetryPlan,
    reported: Vec<BanListUnavailable>,
}

impl PlatformBook {
    fn awaits_answer(&self, viewer_id: &str) -> bool {
        self.queued.contains(viewer_id)
            || self.in_flight.contains(viewer_id)
            || self.unanswered.contains(viewer_id)
    }

    fn set(&mut self, viewer_id: String, restriction: Restriction, revision: u64) {
        self.known.insert(
            viewer_id,
            Known {
                restriction,
                revision,
            },
        );
    }

    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn change(&mut self, viewer_id: String, restriction: Restriction) {
        let revision = self.next_revision();
        self.set(viewer_id, restriction, revision);
    }

    fn changed_since(&self, viewer_id: &str, revision: u64) -> bool {
        self.known
            .get(viewer_id)
            .is_some_and(|known| known.revision > revision)
    }
}

#[derive(Default)]
pub(crate) struct RestrictionBook {
    platforms: HashMap<PlatformId, PlatformBook>,
}

impl RestrictionBook {
    pub(crate) fn want<'a>(
        &mut self,
        platform: PlatformId,
        viewer_ids: impl IntoIterator<Item = &'a str>,
    ) {
        let book = self.platforms.entry(platform).or_default();
        for viewer_id in viewer_ids {
            if !book.known.contains_key(viewer_id) && !book.awaits_answer(viewer_id) {
                book.queued.insert(viewer_id.to_owned());
            }
        }
    }

    pub(crate) fn reread(&mut self, platform: PlatformId, viewer_id: &str) {
        let book = self.platforms.entry(platform).or_default();
        book.unanswered.remove(viewer_id);
        book.queued.insert(viewer_id.to_owned());
    }

    pub(crate) fn keep_wanted(&mut self, platform: PlatformId, wanted: impl Fn(&str) -> bool) {
        if let Some(book) = self.platforms.get_mut(&platform) {
            book.queued.retain(|viewer_id| wanted(viewer_id));
            book.unanswered.retain(|viewer_id| wanted(viewer_id));
        }
    }

    pub(crate) fn retry_wait(&self, platform: PlatformId, now: OffsetDateTime) -> Option<Duration> {
        let book = self.platforms.get(&platform)?;
        if book.unanswered.is_empty() {
            return None;
        }
        let due = book.retry.due?;
        Some(Duration::try_from(due - now).unwrap_or_default())
    }

    pub(crate) fn retry_if_due(&mut self, platform: PlatformId, now: OffsetDateTime) -> bool {
        let Some(book) = self.platforms.get_mut(&platform) else {
            return false;
        };
        if !book.retry.due.is_some_and(|due| due <= now) {
            return false;
        }
        book.retry.due = None;
        let unanswered = std::mem::take(&mut book.unanswered);
        book.queued.extend(unanswered);
        !book.queued.is_empty()
    }

    pub(crate) fn first_report_of(
        &mut self,
        platform: PlatformId,
        reason: BanListUnavailable,
    ) -> bool {
        let book = self.platforms.entry(platform).or_default();
        if book.reported.contains(&reason) {
            return false;
        }
        book.reported.push(reason);
        true
    }

    pub(crate) fn take_batch(&mut self, platform: PlatformId) -> Option<ReadTicket> {
        let book = self.platforms.get_mut(&platform)?;
        if !book.in_flight.is_empty() || book.queued.is_empty() {
            return None;
        }
        let viewer_ids: Vec<String> = std::mem::take(&mut book.queued).into_iter().collect();
        book.in_flight.extend(viewer_ids.iter().cloned());
        Some(ReadTicket {
            viewer_ids,
            generation: book.generation,
            revision: book.next_revision(),
        })
    }

    pub(crate) fn apply_read(
        &mut self,
        platform: PlatformId,
        ticket: &ReadTicket,
        outcome: RestrictionStatusOutcome,
        now: OffsetDateTime,
    ) -> bool {
        let Some(book) = self.platforms.get_mut(&platform) else {
            return false;
        };
        if book.generation != ticket.generation {
            return false;
        }
        for viewer_id in &ticket.viewer_ids {
            book.in_flight.remove(viewer_id);
        }
        match outcome {
            RestrictionStatusOutcome::Restricted(restricted) => {
                book.retry.failures = 0;
                let mut answered: HashMap<&str, Restriction> = restricted
                    .iter()
                    .map(|entry| (entry.viewer_id.as_str(), Restriction::of(entry)))
                    .collect();
                for viewer_id in &ticket.viewer_ids {
                    if book.changed_since(viewer_id, ticket.revision) {
                        continue;
                    }
                    let restriction = answered
                        .remove(viewer_id.as_str())
                        .unwrap_or(Restriction::Clear)
                        .lapsed(now);
                    book.set(viewer_id.clone(), restriction, ticket.revision);
                }
            }
            RestrictionStatusOutcome::Unavailable(reason) => {
                for viewer_id in &ticket.viewer_ids {
                    if !book.known.contains_key(viewer_id) {
                        book.unanswered.insert(viewer_id.clone());
                    }
                }
                if reason == BanListUnavailable::Transport {
                    book.retry.after_failure(now);
                } else {
                    book.retry.due = None;
                }
            }
        }
        true
    }

    pub(crate) fn apply_change(
        &mut self,
        platform: PlatformId,
        viewer_id: &str,
        restriction: Restriction,
        now: OffsetDateTime,
    ) {
        let book = self.platforms.entry(platform).or_default();
        book.unanswered.remove(viewer_id);
        book.change(viewer_id.to_owned(), restriction.lapsed(now));
    }

    pub(crate) fn listing_ticket(&mut self, platform: PlatformId) -> ListingTicket {
        let book = self.platforms.entry(platform).or_default();
        ListingTicket {
            generation: book.generation,
            revision: book.next_revision(),
        }
    }

    pub(crate) fn apply_listing(
        &mut self,
        platform: PlatformId,
        ticket: ListingTicket,
        listed: &[ViewerRestriction],
        complete: bool,
        now: OffsetDateTime,
    ) -> bool {
        let Some(book) = self.platforms.get_mut(&platform) else {
            return false;
        };
        if book.generation != ticket.generation {
            return false;
        }
        let listed_ids: HashSet<&str> = listed
            .iter()
            .map(|entry| entry.viewer_id.as_str())
            .collect();
        if complete {
            for (viewer_id, known) in &mut book.known {
                if !listed_ids.contains(viewer_id.as_str()) && known.revision <= ticket.revision {
                    known.restriction = Restriction::Clear;
                    known.revision = ticket.revision;
                }
            }
            let awaiting: Vec<String> = book
                .queued
                .iter()
                .chain(&book.in_flight)
                .chain(&book.unanswered)
                .filter(|viewer_id| {
                    !listed_ids.contains(viewer_id.as_str())
                        && !book.changed_since(viewer_id, ticket.revision)
                })
                .cloned()
                .collect();
            for viewer_id in awaiting {
                book.set(viewer_id, Restriction::Clear, ticket.revision);
            }
        }
        for entry in listed {
            if book.changed_since(&entry.viewer_id, ticket.revision) {
                continue;
            }
            book.unanswered.remove(&entry.viewer_id);
            book.set(
                entry.viewer_id.clone(),
                Restriction::of(entry).lapsed(now),
                ticket.revision,
            );
        }
        true
    }

    pub(crate) fn forget(&mut self, platform: PlatformId) {
        let book = self.platforms.entry(platform).or_default();
        *book = PlatformBook {
            generation: book.generation + 1,
            ..PlatformBook::default()
        };
    }

    pub(crate) fn prune(&mut self, now: OffsetDateTime) {
        for known in self
            .platforms
            .values_mut()
            .flat_map(|book| book.known.values_mut())
        {
            known.restriction = known.restriction.lapsed(now);
        }
    }

    pub(crate) fn restriction(&self, platform: PlatformId, viewer_id: &str) -> Option<Restriction> {
        self.platforms
            .get(&platform)?
            .known
            .get(viewer_id)
            .map(|known| known.restriction)
    }

    pub(crate) fn counts_down(&self) -> bool {
        self.platforms
            .values()
            .flat_map(|book| book.known.values())
            .any(|known| known.restriction.counts_down())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_platform_core::{
        BanDuration, BanListUnavailable, RestrictionStatusOutcome, UnbanAbility, ViewerRestriction,
    };
    use forge_types::PlatformId;
    use rstest::rstest;
    use time::OffsetDateTime;

    use forge_platform_core::ViewerAction;

    use super::{
        IssuedRestriction, RETRY_ATTEMPTS, RETRY_FIRST_WAIT, RETRY_LONGEST_WAIT, ReadTicket,
        Restriction, RestrictionBook, retry_wait,
    };

    const TWITCH: PlatformId = PlatformId::Twitch;
    const KICK: PlatformId = PlatformId::Kick;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid instant")
    }

    fn restricted(duration: BanDuration) -> Restriction {
        Restriction::Restricted {
            duration,
            unban: UnbanAbility::Allowed,
        }
    }

    fn entry(viewer_id: &str, duration: BanDuration) -> ViewerRestriction {
        ViewerRestriction {
            viewer_id: viewer_id.to_owned(),
            duration,
            unban: UnbanAbility::Allowed,
        }
    }

    fn answer(entries: Vec<ViewerRestriction>) -> RestrictionStatusOutcome {
        RestrictionStatusOutcome::Restricted(entries)
    }

    fn unavailable() -> RestrictionStatusOutcome {
        RestrictionStatusOutcome::Unavailable(BanListUnavailable::Transport)
    }

    fn batch(book: &mut RestrictionBook, platform: PlatformId) -> Option<Vec<String>> {
        book.take_batch(platform).map(|ticket| ticket.viewer_ids)
    }

    fn read(book: &mut RestrictionBook, platform: PlatformId, viewer_ids: &[&str]) -> ReadTicket {
        book.want(platform, viewer_ids.iter().copied());
        book.take_batch(platform).expect("a read starts")
    }

    fn known(book: &mut RestrictionBook, viewer_id: &str, restriction: Restriction) {
        book.apply_change(TWITCH, viewer_id, restriction, now());
    }

    fn list(
        book: &mut RestrictionBook,
        platform: PlatformId,
        listed: &[ViewerRestriction],
        complete: bool,
    ) -> bool {
        let ticket = book.listing_ticket(platform);
        book.apply_listing(platform, ticket, listed, complete, now())
    }

    fn read_listing_only_a(book: &mut RestrictionBook) -> bool {
        let ticket = read(book, TWITCH, &["a", "b"]);
        book.apply_read(
            TWITCH,
            &ticket,
            answer(vec![entry("a", BanDuration::Permanent)]),
            now(),
        )
    }

    #[derive(Clone, Copy)]
    enum Started {
        ReadFirst,
        ListingFirst,
    }

    #[derive(Clone, Copy)]
    enum Answered {
        ReadFirst,
        ListingFirst,
    }

    fn race_read_against_listing(
        started: Started,
        answered: Answered,
        read_says: Vec<ViewerRestriction>,
        listing_says: &[ViewerRestriction],
    ) -> Option<Restriction> {
        let mut book = RestrictionBook::default();
        let (read_ticket, listing_ticket) = match started {
            Started::ReadFirst => {
                let read_ticket = read(&mut book, TWITCH, &["a"]);
                (read_ticket, book.listing_ticket(TWITCH))
            }
            Started::ListingFirst => {
                let listing_ticket = book.listing_ticket(TWITCH);
                (read(&mut book, TWITCH, &["a"]), listing_ticket)
            }
        };
        let read_outcome = answer(read_says);
        match answered {
            Answered::ReadFirst => {
                book.apply_read(TWITCH, &read_ticket, read_outcome, now());
                book.apply_listing(TWITCH, listing_ticket, listing_says, true, now());
            }
            Answered::ListingFirst => {
                book.apply_listing(TWITCH, listing_ticket, listing_says, true, now());
                book.apply_read(TWITCH, &read_ticket, read_outcome, now());
            }
        }
        book.restriction(TWITCH, "a")
    }

    fn timed() -> BanDuration {
        BanDuration::Until(now() + Duration::from_secs(600))
    }

    #[derive(Clone, Copy)]
    enum Arrival {
        Read,
        Listing,
        Change,
    }

    fn timeout_end() -> OffsetDateTime {
        now() + Duration::from_secs(600)
    }

    #[derive(Clone, Copy)]
    enum Known {
        Nothing,
        PermanentOnly,
        Timed,
        TimedPruned,
    }

    fn fail_read(book: &mut RestrictionBook, viewer_id: &str, reason: BanListUnavailable) {
        book.reread(TWITCH, viewer_id);
        let ticket = book.take_batch(TWITCH).expect("a read starts");
        book.apply_read(
            TWITCH,
            &ticket,
            RestrictionStatusOutcome::Unavailable(reason),
            now(),
        );
    }

    fn fail_transport(book: &mut RestrictionBook, viewer_id: &str) {
        fail_read(book, viewer_id, BanListUnavailable::Transport);
    }

    const SCOPE: BanListUnavailable = BanListUnavailable::MissingScope;

    mod read {
        use super::*;

        #[test]
        fn shown_viewer_unknown_until_read_answers() {
            let mut book = RestrictionBook::default();

            read(&mut book, TWITCH, &["a"]);

            assert_eq!(book.restriction(TWITCH, "a"), None);
        }

        #[test]
        fn restricts_viewers_it_lists() {
            let mut book = RestrictionBook::default();

            let applied = read_listing_only_a(&mut book);

            assert_eq!(
                (applied, book.restriction(TWITCH, "a")),
                (true, Some(restricted(BanDuration::Permanent)))
            );
        }

        #[test]
        fn clears_rest_of_its_batch() {
            let mut book = RestrictionBook::default();

            read_listing_only_a(&mut book);

            assert_eq!(book.restriction(TWITCH, "b"), Some(Restriction::Clear));
        }

        #[test]
        fn begun_after_change_replaces_it() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));
            book.reread(TWITCH, "a");
            let ticket = book.take_batch(TWITCH).expect("a read starts");

            book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

            assert_eq!(book.restriction(TWITCH, "a"), Some(Restriction::Clear));
        }
    }

    mod queue {
        use super::*;

        #[test]
        fn known_viewer_not_read_again() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", Restriction::Clear);

            book.want(TWITCH, ["a"]);

            assert_eq!(batch(&mut book, TWITCH), None);
        }

        #[test]
        fn pending_viewer_not_queued_again() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);

            book.want(TWITCH, ["a"]);
            book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

            assert_eq!(batch(&mut book, TWITCH), None);
        }

        #[test]
        fn viewers_shown_during_read_wait_for_it() {
            let mut book = RestrictionBook::default();
            read(&mut book, TWITCH, &["a"]);

            book.want(TWITCH, ["c", "b"]);

            assert_eq!(batch(&mut book, TWITCH), None);
        }

        #[test]
        fn viewers_shown_during_read_form_one_sorted_batch_after_it() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);
            book.want(TWITCH, ["c", "b"]);

            book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

            assert_eq!(
                batch(&mut book, TWITCH),
                Some(vec!["b".to_owned(), "c".to_owned()])
            );
        }

        #[test]
        fn pending_read_does_not_hold_back_other_platform() {
            let mut book = RestrictionBook::default();
            read(&mut book, TWITCH, &["a"]);

            book.want(KICK, ["a"]);

            assert_eq!(batch(&mut book, KICK), Some(vec!["a".to_owned()]));
        }

        #[test]
        fn reread_during_read_queues_viewer_again_after_it() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);
            book.reread(TWITCH, "a");

            book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

            assert_eq!(batch(&mut book, TWITCH), Some(vec!["a".to_owned()]));
        }
    }

    mod race {
        use super::*;

        #[test]
        fn read_keeps_viewer_unbanned_after_it_began() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a", "b"]);
            known(&mut book, "a", Restriction::Clear);

            book.apply_read(
                TWITCH,
                &ticket,
                answer(vec![
                    entry("a", BanDuration::Permanent),
                    entry("b", BanDuration::Permanent),
                ]),
                now(),
            );

            assert_eq!(
                (book.restriction(TWITCH, "a"), book.restriction(TWITCH, "b")),
                (
                    Some(Restriction::Clear),
                    Some(restricted(BanDuration::Permanent)),
                )
            );
        }

        #[rstest]
        #[case::read_started_first_read_lands_first(
            Started::ReadFirst,
            Answered::ReadFirst,
            restricted(timed())
        )]
        #[case::read_started_first_listing_lands_first(
            Started::ReadFirst,
            Answered::ListingFirst,
            restricted(timed())
        )]
        #[case::listing_started_first_read_lands_first(
            Started::ListingFirst,
            Answered::ReadFirst,
            restricted(BanDuration::Permanent)
        )]
        #[case::listing_started_first_listing_lands_first(
            Started::ListingFirst,
            Answered::ListingFirst,
            restricted(BanDuration::Permanent)
        )]
        fn later_started_decides_listed_viewer(
            #[case] started: Started,
            #[case] answered: Answered,
            #[case] expected: Restriction,
        ) {
            let outcome = race_read_against_listing(
                started,
                answered,
                vec![entry("a", BanDuration::Permanent)],
                &[entry("a", timed())],
            );

            assert_eq!(outcome, Some(expected));
        }

        #[rstest]
        #[case::read_started_first_read_lands_first(
            Started::ReadFirst,
            Answered::ReadFirst,
            Restriction::Clear
        )]
        #[case::read_started_first_listing_lands_first(
            Started::ReadFirst,
            Answered::ListingFirst,
            Restriction::Clear
        )]
        #[case::listing_started_first_read_lands_first(
            Started::ListingFirst,
            Answered::ReadFirst,
            restricted(BanDuration::Permanent)
        )]
        #[case::listing_started_first_listing_lands_first(
            Started::ListingFirst,
            Answered::ListingFirst,
            restricted(BanDuration::Permanent)
        )]
        fn later_started_decides_viewer_left_off_complete_listing(
            #[case] started: Started,
            #[case] answered: Answered,
            #[case] expected: Restriction,
        ) {
            let outcome = race_read_against_listing(
                started,
                answered,
                vec![entry("a", BanDuration::Permanent)],
                &[],
            );

            assert_eq!(outcome, Some(expected));
        }

        #[rstest]
        #[case::ban_over_complete_empty_listing(
            restricted(BanDuration::Permanent),
            Vec::new(),
            true
        )]
        #[case::ban_over_complete_older_timeout(restricted(BanDuration::Permanent), vec![entry("a", timed())], true)]
        #[case::ban_over_partial_older_timeout(restricted(BanDuration::Permanent), vec![entry("a", timed())], false)]
        #[case::unban_over_complete_ban(Restriction::Clear, vec![entry("a", BanDuration::Permanent)], true)]
        #[case::unban_over_partial_ban(Restriction::Clear, vec![entry("a", BanDuration::Permanent)], false)]
        fn change_after_listing_began_survives_it(
            #[case] change: Restriction,
            #[case] listed: Vec<ViewerRestriction>,
            #[case] complete: bool,
        ) {
            let mut book = RestrictionBook::default();
            let ticket = book.listing_ticket(TWITCH);
            known(&mut book, "a", change);

            book.apply_listing(TWITCH, ticket, &listed, complete, now());

            assert_eq!(book.restriction(TWITCH, "a"), Some(change));
        }
    }

    mod unavailable {
        use super::*;

        #[test]
        fn keeps_known_restriction() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));
            book.reread(TWITCH, "a");
            let ticket = book.take_batch(TWITCH).expect("a read starts");

            book.apply_read(TWITCH, &ticket, unavailable(), now());

            assert_eq!(
                book.restriction(TWITCH, "a"),
                Some(restricted(BanDuration::Permanent))
            );
        }

        #[test]
        fn stops_asking_for_never_known_viewers() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);
            book.apply_read(TWITCH, &ticket, unavailable(), now());

            book.want(TWITCH, ["a"]);

            assert_eq!(
                (book.restriction(TWITCH, "a"), batch(&mut book, TWITCH)),
                (None, None)
            );
        }
    }

    mod listing {
        use super::*;

        #[test]
        fn complete_clears_known_viewers_missing_from_it() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));
            known(&mut book, "b", restricted(BanDuration::Permanent));

            list(
                &mut book,
                TWITCH,
                &[entry("a", BanDuration::Permanent)],
                true,
            );

            assert_eq!(
                (book.restriction(TWITCH, "a"), book.restriction(TWITCH, "b")),
                (
                    Some(restricted(BanDuration::Permanent)),
                    Some(Restriction::Clear),
                )
            );
        }

        #[test]
        fn partial_keeps_unlisted_known_viewers() {
            let mut book = RestrictionBook::default();
            known(&mut book, "b", restricted(BanDuration::Permanent));

            list(
                &mut book,
                TWITCH,
                &[entry("a", BanDuration::Permanent)],
                false,
            );

            assert_eq!(
                (book.restriction(TWITCH, "a"), book.restriction(TWITCH, "b")),
                (
                    Some(restricted(BanDuration::Permanent)),
                    Some(restricted(BanDuration::Permanent)),
                )
            );
        }

        #[test]
        fn complete_leaves_other_platforms_alone() {
            let mut book = RestrictionBook::default();
            book.apply_change(KICK, "b", restricted(BanDuration::Permanent), now());

            list(&mut book, TWITCH, &[], true);

            assert_eq!(
                book.restriction(KICK, "b"),
                Some(restricted(BanDuration::Permanent))
            );
        }

        #[rstest]
        #[case::read(Arrival::Read)]
        #[case::listing(Arrival::Listing)]
        #[case::change(Arrival::Change)]
        fn ended_restriction_arrives_clear(#[case] arrival: Arrival) {
            let ended = BanDuration::Until(now() - Duration::from_secs(1));
            let mut book = RestrictionBook::default();

            match arrival {
                Arrival::Read => {
                    let ticket = read(&mut book, TWITCH, &["a"]);
                    book.apply_read(TWITCH, &ticket, answer(vec![entry("a", ended)]), now());
                }
                Arrival::Listing => {
                    list(&mut book, TWITCH, &[entry("a", ended)], false);
                }
                Arrival::Change => book.apply_change(TWITCH, "a", restricted(ended), now()),
            }

            assert_eq!(book.restriction(TWITCH, "a"), Some(Restriction::Clear));
        }
    }

    mod prune {
        use super::*;

        #[rstest]
        #[case::one_nanosecond_before_end_kept(
            Duration::from_nanos(1),
            restricted(BanDuration::Until(timeout_end()))
        )]
        #[case::at_end_cleared(Duration::ZERO, Restriction::Clear)]
        fn clears_timeout_exactly_at_end(
            #[case] before_end: Duration,
            #[case] expected: Restriction,
        ) {
            let mut book = RestrictionBook::default();
            known(
                &mut book,
                "a",
                restricted(BanDuration::Until(timeout_end())),
            );

            book.prune(timeout_end() - before_end);

            assert_eq!(book.restriction(TWITCH, "a"), Some(expected));
        }

        #[test]
        fn never_lifts_permanent_ban() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));

            book.prune(now() + Duration::from_secs(10 * 365 * 24 * 3600));

            assert_eq!(
                book.restriction(TWITCH, "a"),
                Some(restricted(BanDuration::Permanent))
            );
        }

        #[rstest]
        #[case::nothing_known(Known::Nothing, false)]
        #[case::permanent_only(Known::PermanentOnly, false)]
        #[case::timed_known(Known::Timed, true)]
        #[case::timed_pruned(Known::TimedPruned, false)]
        fn countdown_needed_only_while_timed_restriction_is_known(
            #[case] state: Known,
            #[case] needed: bool,
        ) {
            let end = now() + Duration::from_secs(60);
            let mut book = RestrictionBook::default();
            if !matches!(state, Known::Nothing) {
                known(&mut book, "a", restricted(BanDuration::Permanent));
            }
            if matches!(state, Known::Timed | Known::TimedPruned) {
                book.apply_change(KICK, "b", restricted(BanDuration::Until(end)), now());
            }
            if matches!(state, Known::TimedPruned) {
                book.prune(end);
            }

            assert_eq!(book.counts_down(), needed);
        }
    }

    mod forget {
        use super::*;

        #[test]
        fn drops_listing_begun_before() {
            let mut book = RestrictionBook::default();
            let ticket = book.listing_ticket(TWITCH);
            book.forget(TWITCH);

            let applied = book.apply_listing(
                TWITCH,
                ticket,
                &[entry("a", BanDuration::Permanent)],
                false,
                now(),
            );

            assert!(!applied);
            assert_eq!(book.restriction(TWITCH, "a"), None);
        }

        #[test]
        fn drops_answer_of_read_begun_before() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);
            book.forget(TWITCH);

            let applied = book.apply_read(
                TWITCH,
                &ticket,
                answer(vec![entry("a", BanDuration::Permanent)]),
                now(),
            );

            assert!(!applied);
            assert_eq!(book.restriction(TWITCH, "a"), None);
        }

        #[test]
        fn lets_viewers_be_read_afresh() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));
            read(&mut book, TWITCH, &["b"]);
            book.forget(TWITCH);

            let ticket = read(&mut book, TWITCH, &["a", "b"]);
            let applied = book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

            assert_eq!(ticket.viewer_ids, ["a", "b"]);
            assert!(applied);
        }

        #[test]
        fn keeps_other_platforms_knowledge() {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", restricted(BanDuration::Permanent));
            book.apply_change(KICK, "a", restricted(BanDuration::Permanent), now());

            book.forget(TWITCH);

            assert_eq!(
                (book.restriction(TWITCH, "a"), book.restriction(KICK, "a")),
                (None, Some(restricted(BanDuration::Permanent)))
            );
        }

        #[test]
        fn restarts_backoff_from_first_wait() {
            let mut book = RestrictionBook::default();
            for _ in 0..=RETRY_ATTEMPTS {
                fail_transport(&mut book, "a");
            }

            book.forget(TWITCH);
            fail_transport(&mut book, "a");

            assert_eq!(book.retry_wait(TWITCH, now()), Some(RETRY_FIRST_WAIT));
        }

        #[rstest]
        #[case::forgotten_platform(TWITCH, true)]
        #[case::other_platform(KICK, false)]
        fn resets_reports_only_of_its_platform(#[case] platform: PlatformId, #[case] new: bool) {
            let mut book = RestrictionBook::default();
            book.first_report_of(TWITCH, SCOPE);
            book.first_report_of(KICK, SCOPE);

            book.forget(TWITCH);

            assert_eq!(book.first_report_of(platform, SCOPE), new);
        }
    }

    mod backoff {
        use super::*;

        #[test]
        fn consecutive_transport_failures_wait_longer_up_to_cap() {
            let mut book = RestrictionBook::default();

            let waits: Vec<Option<Duration>> = (0..RETRY_ATTEMPTS)
                .map(|_| {
                    fail_transport(&mut book, "a");
                    book.retry_wait(TWITCH, now())
                })
                .collect();

            assert_eq!(
                waits,
                [15, 30, 60, 120, 240, 300, 300, 300].map(|s| Some(Duration::from_secs(s)))
            );
        }

        #[rstest]
        #[case::first_failure(1, RETRY_FIRST_WAIT)]
        #[case::thirty_two(32, RETRY_LONGEST_WAIT)]
        #[case::thirty_three(33, RETRY_LONGEST_WAIT)]
        #[case::sixty_four(64, RETRY_LONGEST_WAIT)]
        #[case::max(u32::MAX, RETRY_LONGEST_WAIT)]
        fn retry_wait_never_overflows(#[case] failures: u32, #[case] expected: Duration) {
            assert_eq!(retry_wait(failures), expected);
        }

        #[test]
        fn stops_after_attempt_budget() {
            let mut book = RestrictionBook::default();
            for _ in 0..RETRY_ATTEMPTS {
                fail_transport(&mut book, "a");
            }
            let last_scheduled = book.retry_wait(TWITCH, now());

            fail_transport(&mut book, "a");

            assert!(last_scheduled.is_some());
            assert_eq!(book.retry_wait(TWITCH, now()), None);
        }

        #[test]
        fn successful_read_resets_failure_count() {
            let mut book = RestrictionBook::default();
            for _ in 0..3 {
                fail_transport(&mut book, "a");
            }
            let ticket = read(&mut book, TWITCH, &["b"]);
            book.apply_read(TWITCH, &ticket, answer(vec![]), now());

            fail_transport(&mut book, "a");

            assert_eq!(book.retry_wait(TWITCH, now()), Some(RETRY_FIRST_WAIT));
        }

        #[rstest]
        #[case::missing_scope(BanListUnavailable::MissingScope)]
        #[case::not_connected(BanListUnavailable::NotConnected)]
        fn non_transport_failure_schedules_no_retry(#[case] reason: BanListUnavailable) {
            let mut book = RestrictionBook::default();

            fail_read(&mut book, "a", reason);

            assert_eq!(book.retry_wait(TWITCH, now()), None);
        }

        #[test]
        fn non_transport_failure_cancels_scheduled_retry() {
            let mut book = RestrictionBook::default();
            fail_transport(&mut book, "a");

            fail_read(&mut book, "b", BanListUnavailable::MissingScope);

            assert_eq!(book.retry_wait(TWITCH, now()), None);
        }

        #[rstest]
        #[case::failed_platform(TWITCH)]
        #[case::other_platform(KICK)]
        fn no_retry_waited_when_every_failed_viewer_is_known(#[case] platform: PlatformId) {
            let mut book = RestrictionBook::default();
            known(&mut book, "a", Restriction::Clear);

            fail_transport(&mut book, "a");

            assert_eq!(book.retry_wait(platform, now()), None);
        }

        #[rstest]
        #[case::partway(5, Duration::from_secs(10))]
        #[case::due(15, Duration::ZERO)]
        #[case::overdue(90, Duration::ZERO)]
        fn wait_shrinks_to_zero_once_due(#[case] elapsed: u64, #[case] remaining: Duration) {
            let mut book = RestrictionBook::default();
            fail_transport(&mut book, "a");

            assert_eq!(
                book.retry_wait(TWITCH, now() + Duration::from_secs(elapsed)),
                Some(remaining)
            );
        }

        #[rstest]
        #[case::one_millisecond_early(Duration::from_millis(1), false, None)]
        #[case::on_time(Duration::ZERO, true, Some(vec!["a".to_owned()]))]
        fn parked_viewers_requeued_only_once_due(
            #[case] early_by: Duration,
            #[case] fired: bool,
            #[case] queued: Option<Vec<String>>,
        ) {
            let mut book = RestrictionBook::default();
            fail_transport(&mut book, "a");

            let retried = book.retry_if_due(TWITCH, now() + RETRY_FIRST_WAIT - early_by);

            assert_eq!((retried, batch(&mut book, TWITCH)), (fired, queued));
        }

        #[rstest]
        #[case::same_platform(TWITCH)]
        #[case::other_platform(KICK)]
        fn fired_retry_not_due_again_without_new_failure(#[case] platform: PlatformId) {
            let mut book = RestrictionBook::default();
            fail_transport(&mut book, "a");
            let later = now() + RETRY_LONGEST_WAIT;
            book.retry_if_due(TWITCH, later);
            batch(&mut book, TWITCH);

            assert!(!book.retry_if_due(platform, later));
        }

        #[test]
        fn spent_budget_never_comes_due() {
            let mut book = RestrictionBook::default();
            for _ in 0..=RETRY_ATTEMPTS {
                fail_transport(&mut book, "a");
            }

            assert!(!book.retry_if_due(TWITCH, now() + RETRY_LONGEST_WAIT));
        }
    }

    mod unavailable_report {
        use super::*;

        #[test]
        fn first_report_is_new() {
            assert!(RestrictionBook::default().first_report_of(TWITCH, SCOPE));
        }

        #[rstest]
        #[case::same_reason_again(TWITCH, SCOPE, false)]
        #[case::other_reason(TWITCH, BanListUnavailable::NotConnected, true)]
        #[case::other_platform(KICK, SCOPE, true)]
        fn reason_reported_once_per_platform(
            #[case] platform: PlatformId,
            #[case] reason: BanListUnavailable,
            #[case] new: bool,
        ) {
            let mut book = RestrictionBook::default();
            book.first_report_of(TWITCH, SCOPE);

            assert_eq!(book.first_report_of(platform, reason), new);
        }
    }

    mod issued {
        use super::*;

        #[rstest]
        #[case::ban(ViewerAction::Ban, Some(IssuedRestriction::Ban))]
        #[case::timeout(
            ViewerAction::Timeout { seconds: 600 },
            Some(IssuedRestriction::Timeout(Duration::from_secs(600)))
        )]
        #[case::negative_timeout(
            ViewerAction::Timeout { seconds: -5 },
            Some(IssuedRestriction::Timeout(Duration::ZERO))
        )]
        #[case::unban(ViewerAction::Unban, None)]
        #[case::shoutout(ViewerAction::Shoutout, None)]
        #[case::whisper(ViewerAction::Whisper("hi".to_owned()), None)]
        fn only_ban_or_timeout_issues_restriction(
            #[case] action: ViewerAction,
            #[case] expected: Option<IssuedRestriction>,
        ) {
            assert_eq!(IssuedRestriction::of(&action), expected);
        }

        #[rstest]
        #[case::ban_is_permanent(IssuedRestriction::Ban, BanDuration::Permanent)]
        #[case::timeout_ends_after_length(
            IssuedRestriction::Timeout(Duration::from_secs(600)),
            BanDuration::Until(now() + Duration::from_secs(600))
        )]
        fn restriction_lasts_its_length(
            #[case] issued: IssuedRestriction,
            #[case] duration: BanDuration,
        ) {
            assert_eq!(Restriction::issued(issued, now()), restricted(duration));
        }
    }

    mod keep_wanted {
        use super::*;

        #[test]
        fn drops_unwanted_queued_viewer() {
            let mut book = RestrictionBook::default();
            book.want(TWITCH, ["a", "b"]);

            book.keep_wanted(TWITCH, |viewer_id| viewer_id == "b");

            assert_eq!(batch(&mut book, TWITCH), Some(vec!["b".to_owned()]));
        }

        #[test]
        fn leaves_read_in_flight_to_land() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a"]);

            book.keep_wanted(TWITCH, |_| false);
            book.apply_read(
                TWITCH,
                &ticket,
                answer(vec![entry("a", BanDuration::Permanent)]),
                now(),
            );

            assert_eq!(
                book.restriction(TWITCH, "a"),
                Some(restricted(BanDuration::Permanent))
            );
        }

        #[test]
        fn keeps_other_platform_queue() {
            let mut book = RestrictionBook::default();
            book.want(TWITCH, ["a"]);
            book.want(KICK, ["a"]);

            book.keep_wanted(TWITCH, |_| false);

            assert_eq!(
                (batch(&mut book, TWITCH), batch(&mut book, KICK)),
                (None, Some(vec!["a".to_owned()]))
            );
        }

        #[test]
        fn rewanted_viewer_queued_again() {
            let mut book = RestrictionBook::default();
            book.want(TWITCH, ["a"]);
            book.keep_wanted(TWITCH, |_| false);

            book.want(TWITCH, ["a"]);

            assert_eq!(batch(&mut book, TWITCH), Some(vec!["a".to_owned()]));
        }

        #[test]
        fn unwanted_parked_viewer_not_retried() {
            let mut book = RestrictionBook::default();
            let ticket = read(&mut book, TWITCH, &["a", "b"]);
            book.apply_read(TWITCH, &ticket, unavailable(), now());

            book.keep_wanted(TWITCH, |viewer_id| viewer_id == "b");
            book.retry_if_due(TWITCH, now() + RETRY_FIRST_WAIT);

            assert_eq!(batch(&mut book, TWITCH), Some(vec!["b".to_owned()]));
        }
    }
}
