use std::collections::{BTreeSet, HashMap, HashSet};

use forge_platform_core::{BanDuration, RestrictionStatusOutcome, UnbanAbility, ViewerRestriction};
use forge_types::PlatformId;
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Restriction {
    Clear,
    Restricted {
        duration: BanDuration,
        unban: UnbanAbility,
    },
}

impl Restriction {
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

#[derive(Clone, Copy, Debug)]
struct Known {
    restriction: Restriction,
    revision: u64,
}

#[derive(Default)]
struct PlatformBook {
    generation: u64,
    revision: u64,
    known: HashMap<String, Known>,
    queued: BTreeSet<String>,
    in_flight: HashSet<String>,
    unanswered: HashSet<String>,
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

    fn change(&mut self, viewer_id: String, restriction: Restriction) {
        self.revision += 1;
        let revision = self.revision;
        self.set(viewer_id, restriction, revision);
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

    pub(crate) fn retry_unanswered(&mut self, platform: PlatformId) {
        if let Some(book) = self.platforms.get_mut(&platform) {
            let unanswered = std::mem::take(&mut book.unanswered);
            book.queued.extend(unanswered);
        }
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
            revision: book.revision,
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
                let mut answered: HashMap<&str, Restriction> = restricted
                    .iter()
                    .map(|entry| (entry.viewer_id.as_str(), Restriction::of(entry)))
                    .collect();
                for viewer_id in &ticket.viewer_ids {
                    let changed_since = book
                        .known
                        .get(viewer_id)
                        .is_some_and(|known| known.revision > ticket.revision);
                    if changed_since {
                        continue;
                    }
                    let restriction = answered
                        .remove(viewer_id.as_str())
                        .unwrap_or(Restriction::Clear)
                        .lapsed(now);
                    book.set(viewer_id.clone(), restriction, ticket.revision);
                }
            }
            RestrictionStatusOutcome::Unavailable(_) => {
                for viewer_id in &ticket.viewer_ids {
                    if !book.known.contains_key(viewer_id) {
                        book.unanswered.insert(viewer_id.clone());
                    }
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

    pub(crate) fn apply_listing(
        &mut self,
        platform: PlatformId,
        listed: &[ViewerRestriction],
        complete: bool,
        now: OffsetDateTime,
    ) {
        let book = self.platforms.entry(platform).or_default();
        book.revision += 1;
        let revision = book.revision;
        let listed_ids: HashSet<&str> = listed
            .iter()
            .map(|entry| entry.viewer_id.as_str())
            .collect();
        if complete {
            for (viewer_id, known) in &mut book.known {
                if !listed_ids.contains(viewer_id.as_str()) {
                    known.restriction = Restriction::Clear;
                    known.revision = revision;
                }
            }
        }
        for entry in listed {
            book.unanswered.remove(&entry.viewer_id);
            book.set(
                entry.viewer_id.clone(),
                Restriction::of(entry).lapsed(now),
                revision,
            );
        }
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

    pub(crate) fn counts_down(&self) -> bool {
        self.platforms
            .values()
            .flat_map(|book| book.known.values())
            .any(|known| known.restriction.counts_down())
    }
}
