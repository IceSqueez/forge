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

    pub(crate) fn of(restriction: &ViewerRestriction) -> Self {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadTicket {
    pub viewer_ids: Vec<String>,
    pub generation: u64,
    pub revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ListingTicket {
    generation: u64,
    revision: u64,
}

#[derive(Clone, Copy, Debug)]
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

    #[test]
    fn a_shown_viewer_stays_unknown_until_a_read_answers_for_them() {
        let mut book = RestrictionBook::default();

        read(&mut book, TWITCH, &["a"]);

        assert_eq!(book.restriction(TWITCH, "a"), None);
    }

    #[test]
    fn a_read_restricts_the_viewers_it_lists_and_clears_the_rest_of_its_batch() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a", "b"]);

        let applied = book.apply_read(
            TWITCH,
            &ticket,
            answer(vec![entry("a", BanDuration::Permanent)]),
            now(),
        );

        assert!(applied);
        assert_eq!(
            (book.restriction(TWITCH, "a"), book.restriction(TWITCH, "b")),
            (
                Some(restricted(BanDuration::Permanent)),
                Some(Restriction::Clear),
            )
        );
    }

    #[test]
    fn a_viewer_already_known_is_not_read_again_when_shown() {
        let mut book = RestrictionBook::default();
        known(&mut book, "a", Restriction::Clear);

        book.want(TWITCH, ["a"]);

        assert_eq!(batch(&mut book, TWITCH), None);
    }

    #[test]
    fn a_viewer_in_a_pending_read_is_not_queued_for_another() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a"]);

        book.want(TWITCH, ["a"]);
        book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

        assert_eq!(batch(&mut book, TWITCH), None);
    }

    #[test]
    fn viewers_shown_during_a_read_wait_for_it_and_then_form_one_batch() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a"]);
        book.want(TWITCH, ["c", "b"]);
        let during = batch(&mut book, TWITCH);

        book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

        assert_eq!(during, None);
        assert_eq!(
            batch(&mut book, TWITCH),
            Some(vec!["b".to_owned(), "c".to_owned()])
        );
    }

    #[test]
    fn a_pending_read_on_one_platform_does_not_hold_back_another_platform() {
        let mut book = RestrictionBook::default();
        read(&mut book, TWITCH, &["a"]);

        book.want(KICK, ["a"]);

        assert_eq!(batch(&mut book, KICK), Some(vec!["a".to_owned()]));
    }

    #[test]
    fn a_read_does_not_overwrite_a_viewer_unbanned_after_it_began() {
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

    #[derive(Clone, Copy, Debug)]
    enum Started {
        ReadFirst,
        ListingFirst,
    }

    #[derive(Clone, Copy, Debug)]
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

    #[test]
    fn of_a_read_and_a_listing_the_later_started_decides_a_listed_viewer_whichever_lands_first() {
        let banned = Some(restricted(BanDuration::Permanent));
        let timed = BanDuration::Until(now() + Duration::from_secs(600));
        for (started, answered, expected) in [
            (
                Started::ReadFirst,
                Answered::ReadFirst,
                Some(restricted(timed)),
            ),
            (
                Started::ReadFirst,
                Answered::ListingFirst,
                Some(restricted(timed)),
            ),
            (Started::ListingFirst, Answered::ReadFirst, banned),
            (Started::ListingFirst, Answered::ListingFirst, banned),
        ] {
            let outcome = race_read_against_listing(
                started,
                answered,
                vec![entry("a", BanDuration::Permanent)],
                &[entry("a", timed)],
            );

            assert_eq!(outcome, expected, "{started:?} {answered:?}");
        }
    }

    #[test]
    fn of_a_read_and_a_complete_listing_the_later_started_decides_a_viewer_left_off_the_list() {
        let banned = Some(restricted(BanDuration::Permanent));
        for (started, answered, expected) in [
            (
                Started::ReadFirst,
                Answered::ReadFirst,
                Some(Restriction::Clear),
            ),
            (
                Started::ReadFirst,
                Answered::ListingFirst,
                Some(Restriction::Clear),
            ),
            (Started::ListingFirst, Answered::ReadFirst, banned),
            (Started::ListingFirst, Answered::ListingFirst, banned),
        ] {
            let outcome = race_read_against_listing(
                started,
                answered,
                vec![entry("a", BanDuration::Permanent)],
                &[],
            );

            assert_eq!(outcome, expected, "{started:?} {answered:?}");
        }
    }

    #[test]
    fn a_change_made_after_a_listing_began_survives_that_listing() {
        let banned = restricted(BanDuration::Permanent);
        let older_timeout = entry("a", BanDuration::Until(now() + Duration::from_secs(600)));
        for (change, listed, complete) in [
            (banned, Vec::new(), true),
            (banned, vec![older_timeout.clone()], true),
            (banned, vec![older_timeout], false),
            (
                Restriction::Clear,
                vec![entry("a", BanDuration::Permanent)],
                true,
            ),
            (
                Restriction::Clear,
                vec![entry("a", BanDuration::Permanent)],
                false,
            ),
        ] {
            let mut book = RestrictionBook::default();
            let ticket = book.listing_ticket(TWITCH);
            known(&mut book, "a", change);

            book.apply_listing(TWITCH, ticket, &listed, complete, now());

            assert_eq!(
                book.restriction(TWITCH, "a"),
                Some(change),
                "{change:?} complete={complete}"
            );
        }
    }

    #[test]
    fn forgetting_a_platform_drops_a_listing_begun_before() {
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
    fn a_read_begun_after_a_change_replaces_that_change() {
        let mut book = RestrictionBook::default();
        known(&mut book, "a", restricted(BanDuration::Permanent));
        book.reread(TWITCH, "a");
        let ticket = book.take_batch(TWITCH).expect("a read starts");

        book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

        assert_eq!(book.restriction(TWITCH, "a"), Some(Restriction::Clear));
    }

    #[test]
    fn a_reread_of_a_viewer_during_their_read_reads_them_again_afterwards() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a"]);
        book.reread(TWITCH, "a");

        book.apply_read(TWITCH, &ticket, answer(Vec::new()), now());

        assert_eq!(batch(&mut book, TWITCH), Some(vec!["a".to_owned()]));
    }

    #[test]
    fn an_unavailable_read_keeps_what_was_already_known() {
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
    fn an_unavailable_read_stops_asking_for_never_known_viewers() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a"]);
        book.apply_read(TWITCH, &ticket, unavailable(), now());

        book.want(TWITCH, ["a"]);

        assert_eq!(
            (book.restriction(TWITCH, "a"), batch(&mut book, TWITCH)),
            (None, None)
        );
    }

    #[test]
    fn a_complete_listing_clears_known_viewers_missing_from_it() {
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
    fn a_listing_with_more_pages_leaves_unlisted_known_viewers_as_they_were() {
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
    fn a_complete_listing_leaves_other_platforms_alone() {
        let mut book = RestrictionBook::default();
        book.apply_change(KICK, "b", restricted(BanDuration::Permanent), now());

        list(&mut book, TWITCH, &[], true);

        assert_eq!(
            book.restriction(KICK, "b"),
            Some(restricted(BanDuration::Permanent))
        );
    }

    #[test]
    fn a_restriction_that_already_ended_arrives_clear_through_every_path() {
        let ended = BanDuration::Until(now() - Duration::from_secs(1));
        let arrivals: [fn(&mut RestrictionBook, BanDuration); 3] = [
            |book, duration| {
                let ticket = read(book, TWITCH, &["a"]);
                book.apply_read(TWITCH, &ticket, answer(vec![entry("a", duration)]), now());
            },
            |book, duration| {
                list(book, TWITCH, &[entry("a", duration)], false);
            },
            |book, duration| book.apply_change(TWITCH, "a", restricted(duration), now()),
        ];
        for (path, arrive) in arrivals.into_iter().enumerate() {
            let mut book = RestrictionBook::default();

            arrive(&mut book, ended);

            assert_eq!(
                book.restriction(TWITCH, "a"),
                Some(Restriction::Clear),
                "path {path}"
            );
        }
    }

    #[test]
    fn pruning_clears_a_timeout_exactly_at_its_end_and_not_a_moment_before() {
        let end = now() + Duration::from_secs(600);
        let mut book = RestrictionBook::default();
        known(&mut book, "a", restricted(BanDuration::Until(end)));

        book.prune(end - Duration::from_nanos(1));
        let just_before = book.restriction(TWITCH, "a");
        book.prune(end);

        assert_eq!(just_before, Some(restricted(BanDuration::Until(end))));
        assert_eq!(book.restriction(TWITCH, "a"), Some(Restriction::Clear));
    }

    #[test]
    fn pruning_never_lifts_a_permanent_ban() {
        let mut book = RestrictionBook::default();
        known(&mut book, "a", restricted(BanDuration::Permanent));

        book.prune(now() + Duration::from_secs(10 * 365 * 24 * 3600));

        assert_eq!(
            book.restriction(TWITCH, "a"),
            Some(restricted(BanDuration::Permanent))
        );
    }

    #[test]
    fn a_countdown_is_needed_only_while_a_timed_restriction_is_known() {
        let end = now() + Duration::from_secs(60);
        let mut book = RestrictionBook::default();
        let mut needed = vec![book.counts_down()];
        known(&mut book, "a", restricted(BanDuration::Permanent));
        needed.push(book.counts_down());
        book.apply_change(KICK, "b", restricted(BanDuration::Until(end)), now());
        needed.push(book.counts_down());
        book.prune(end);
        needed.push(book.counts_down());

        assert_eq!(needed, [false, false, true, false]);
    }

    #[test]
    fn forgetting_a_platform_drops_the_answer_of_a_read_begun_before() {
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
    fn forgetting_a_platform_lets_its_viewers_be_read_afresh() {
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
    fn forgetting_a_platform_keeps_what_other_platforms_know() {
        let mut book = RestrictionBook::default();
        known(&mut book, "a", restricted(BanDuration::Permanent));
        book.apply_change(KICK, "a", restricted(BanDuration::Permanent), now());

        book.forget(TWITCH);

        assert_eq!(
            (book.restriction(TWITCH, "a"), book.restriction(KICK, "a")),
            (None, Some(restricted(BanDuration::Permanent)))
        );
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

    #[test]
    fn consecutive_transport_failures_wait_longer_each_time_up_to_the_cap() {
        let mut book = RestrictionBook::default();
        let secs = Duration::from_secs;

        let waits: Vec<Option<Duration>> = (0..RETRY_ATTEMPTS)
            .map(|_| {
                fail_transport(&mut book, "a");
                book.retry_wait(TWITCH, now())
            })
            .collect();

        assert_eq!(RETRY_FIRST_WAIT, secs(15));
        assert_eq!(
            waits,
            [15, 30, 60, 120, 240, 300, 300, 300].map(|s| Some(secs(s)))
        );
        assert_eq!(RETRY_LONGEST_WAIT, secs(300));
    }

    #[test]
    fn the_wait_never_overflows_however_many_failures_pile_up() {
        for failures in [32, 33, 64, u32::MAX] {
            assert_eq!(retry_wait(failures), RETRY_LONGEST_WAIT, "{failures}");
        }
        assert_eq!(retry_wait(1), RETRY_FIRST_WAIT);
    }

    #[test]
    fn retrying_stops_after_the_attempt_budget_of_consecutive_failures() {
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
    fn forgetting_a_platform_restarts_the_backoff_from_the_first_wait() {
        let mut book = RestrictionBook::default();
        for _ in 0..=RETRY_ATTEMPTS {
            fail_transport(&mut book, "a");
        }

        book.forget(TWITCH);
        fail_transport(&mut book, "a");

        assert_eq!(book.retry_wait(TWITCH, now()), Some(RETRY_FIRST_WAIT));
    }

    #[test]
    fn a_successful_read_resets_the_failure_count() {
        let mut book = RestrictionBook::default();
        for _ in 0..3 {
            fail_transport(&mut book, "a");
        }
        let ticket = read(&mut book, TWITCH, &["b"]);
        book.apply_read(TWITCH, &ticket, answer(vec![]), now());

        fail_transport(&mut book, "a");

        assert_eq!(book.retry_wait(TWITCH, now()), Some(RETRY_FIRST_WAIT));
    }

    #[test]
    fn only_a_transport_failure_schedules_a_retry() {
        for reason in [
            BanListUnavailable::MissingScope,
            BanListUnavailable::NotConnected,
        ] {
            let mut book = RestrictionBook::default();

            fail_read(&mut book, "a", reason);

            assert_eq!(book.retry_wait(TWITCH, now()), None, "{reason:?}");
        }
    }

    #[test]
    fn a_non_transport_failure_cancels_a_retry_already_scheduled() {
        let mut book = RestrictionBook::default();
        fail_transport(&mut book, "a");

        fail_read(&mut book, "b", BanListUnavailable::MissingScope);

        assert_eq!(book.retry_wait(TWITCH, now()), None);
    }

    #[test]
    fn no_retry_is_waited_for_when_every_failed_viewer_is_already_known() {
        let mut book = RestrictionBook::default();
        known(&mut book, "a", Restriction::Clear);

        fail_transport(&mut book, "a");

        assert_eq!(book.retry_wait(TWITCH, now()), None);
        assert_eq!(book.retry_wait(KICK, now()), None);
    }

    #[test]
    fn the_wait_shrinks_as_time_passes_and_is_zero_once_overdue() {
        let mut book = RestrictionBook::default();
        fail_transport(&mut book, "a");

        let after = |secs| book.retry_wait(TWITCH, now() + Duration::from_secs(secs));

        assert_eq!(after(5), Some(Duration::from_secs(10)));
        assert_eq!(after(15), Some(Duration::ZERO));
        assert_eq!(after(90), Some(Duration::ZERO));
    }

    #[test]
    fn parked_viewers_are_requeued_only_once_the_retry_is_due() {
        let mut book = RestrictionBook::default();
        fail_transport(&mut book, "a");
        let due = now() + RETRY_FIRST_WAIT;

        let early = book.retry_if_due(TWITCH, due - Duration::from_millis(1));
        let queued_early = batch(&mut book, TWITCH);
        let on_time = book.retry_if_due(TWITCH, due);

        assert!(!early);
        assert_eq!(queued_early, None);
        assert!(on_time);
        assert_eq!(batch(&mut book, TWITCH), Some(vec!["a".to_owned()]));
    }

    #[test]
    fn a_due_retry_fires_once_and_not_again_until_another_failure() {
        let mut book = RestrictionBook::default();
        fail_transport(&mut book, "a");
        let later = now() + RETRY_LONGEST_WAIT;
        assert!(book.retry_if_due(TWITCH, later));
        batch(&mut book, TWITCH);

        assert!(!book.retry_if_due(TWITCH, later));
        assert!(!book.retry_if_due(KICK, later));
    }

    #[test]
    fn a_spent_retry_budget_never_comes_due() {
        let mut book = RestrictionBook::default();
        for _ in 0..=RETRY_ATTEMPTS {
            fail_transport(&mut book, "a");
        }

        assert!(!book.retry_if_due(TWITCH, now() + RETRY_LONGEST_WAIT));
    }

    #[test]
    fn an_unavailable_reason_is_reported_once_per_platform_until_it_is_forgotten() {
        let mut book = RestrictionBook::default();
        let scope = BanListUnavailable::MissingScope;

        let first = book.first_report_of(TWITCH, scope);
        let repeat = book.first_report_of(TWITCH, scope);
        let other_reason = book.first_report_of(TWITCH, BanListUnavailable::NotConnected);
        let other_platform = book.first_report_of(KICK, scope);
        book.forget(TWITCH);
        let after_rerun = book.first_report_of(TWITCH, scope);
        let kick_untouched = book.first_report_of(KICK, scope);

        assert_eq!(
            [
                first,
                repeat,
                other_reason,
                other_platform,
                after_rerun,
                kick_untouched
            ],
            [true, false, true, true, true, false]
        );
    }

    #[test]
    fn only_a_ban_or_a_timeout_issues_a_restriction() {
        for (action, expected) in [
            (ViewerAction::Ban, Some(IssuedRestriction::Ban)),
            (
                ViewerAction::Timeout { seconds: 600 },
                Some(IssuedRestriction::Timeout(Duration::from_secs(600))),
            ),
            (
                ViewerAction::Timeout { seconds: -5 },
                Some(IssuedRestriction::Timeout(Duration::ZERO)),
            ),
            (ViewerAction::Unban, None),
            (ViewerAction::Shoutout, None),
            (ViewerAction::Whisper("hi".to_owned()), None),
        ] {
            assert_eq!(IssuedRestriction::of(&action), expected, "{action:?}");
        }
    }

    #[test]
    fn an_issued_ban_is_permanent_and_an_issued_timeout_ends_after_its_length() {
        let length = Duration::from_secs(600);

        assert_eq!(
            [
                Restriction::issued(IssuedRestriction::Ban, now()),
                Restriction::issued(IssuedRestriction::Timeout(length), now()),
            ],
            [
                restricted(BanDuration::Permanent),
                restricted(BanDuration::Until(now() + length)),
            ]
        );
    }

    #[test]
    fn a_queued_viewer_no_longer_wanted_is_left_out_of_the_next_read() {
        let mut book = RestrictionBook::default();
        book.want(TWITCH, ["a", "b"]);

        book.keep_wanted(TWITCH, |viewer_id| viewer_id == "b");

        assert_eq!(batch(&mut book, TWITCH), Some(vec!["b".to_owned()]));
    }

    #[test]
    fn dropping_unwanted_viewers_leaves_a_read_in_flight_to_land() {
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
    fn dropping_unwanted_viewers_on_one_platform_keeps_another_platforms_queue() {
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
    fn a_dropped_viewer_wanted_again_is_queued_again() {
        let mut book = RestrictionBook::default();
        book.want(TWITCH, ["a"]);
        book.keep_wanted(TWITCH, |_| false);

        book.want(TWITCH, ["a"]);

        assert_eq!(batch(&mut book, TWITCH), Some(vec!["a".to_owned()]));
    }

    #[test]
    fn an_unanswered_viewer_no_longer_wanted_is_not_retried() {
        let mut book = RestrictionBook::default();
        let ticket = read(&mut book, TWITCH, &["a", "b"]);
        book.apply_read(TWITCH, &ticket, unavailable(), now());

        book.keep_wanted(TWITCH, |viewer_id| viewer_id == "b");
        book.retry_if_due(TWITCH, now() + RETRY_FIRST_WAIT);

        assert_eq!(batch(&mut book, TWITCH), Some(vec!["b".to_owned()]));
    }
}
