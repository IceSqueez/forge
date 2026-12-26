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
