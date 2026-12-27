use crate::vocabulary::{RaidDirection, messages};
use forge_platform_core::{CollectionRevisionSignal, CollectionRevisions};
use forge_types::{RecoverRwLock, UserText};
use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubStatus {
    Pending,
    Active,
    Retrying(SubscriptionFailure),
    Failed(SubscriptionFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscriptionFailure {
    Unauthorized,
    MissingScope,
    AlreadyExists,
    Refused(u16),
    UnreadableResponse,
    RateLimited,
    Transport,
    Credentials,
    Revoked(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionRecord {
    pub kind: String,
    pub direction: Option<RaidDirection>,
    pub version: String,
    pub status: SubStatus,
    pub(crate) subscription_id: Option<String>,
}

impl SubscriptionRecord {
    pub fn label(&self) -> UserText {
        messages::subscription_label(&self.kind, self.direction)
    }

    fn matches_wire(&self, kind: &str, direction: Option<RaidDirection>) -> bool {
        self.kind == kind && self.direction == direction
    }
}

#[derive(Debug, Default)]
struct TrackerState {
    records: RwLock<Vec<SubscriptionRecord>>,
    event_counts: RwLock<HashMap<String, u64>>,
    changes: CollectionRevisionSignal,
}

#[derive(Debug, Clone, Default)]
pub struct SubscriptionTracker(Arc<TrackerState>);

impl SubscriptionTracker {
    pub fn snapshot(&self) -> Vec<SubscriptionRecord> {
        self.read().clone()
    }

    pub fn active_count(&self) -> usize {
        self.read()
            .iter()
            .filter(|record| record.status == SubStatus::Active)
            .count()
    }

    pub fn reset(&self, records: Vec<SubscriptionRecord>) {
        let records_changed = {
            let mut current = self.write();
            let changed = *current != records;
            *current = records;
            changed
        };
        let counts_cleared = {
            let mut counts = self.0.event_counts.write_recover();
            let had_counts = !counts.is_empty();
            counts.clear();
            had_counts
        };
        if records_changed || counts_cleared {
            self.0.changes.bump();
        }
    }

    pub(crate) fn revisions(&self) -> CollectionRevisions {
        self.0.changes.subscribe()
    }

    pub(crate) fn is_active(&self, kind: &str) -> bool {
        self.read()
            .iter()
            .any(|record| record.kind == kind && record.status == SubStatus::Active)
    }

    pub(crate) fn lacks_a_scope(&self) -> bool {
        self.read()
            .iter()
            .any(|record| record.status == SubStatus::Failed(SubscriptionFailure::MissingScope))
    }

    pub(crate) fn record_event(&self, subscription_type: &str) {
        {
            let mut counts = self.0.event_counts.write_recover();
            match counts.get_mut(subscription_type) {
                Some(count) => *count = count.saturating_add(1),
                None => {
                    counts.insert(subscription_type.to_owned(), 1);
                }
            }
        }
        self.0.changes.bump();
    }

    pub(crate) fn event_counts(&self) -> HashMap<String, u64> {
        self.0.event_counts.read_recover().clone()
    }

    pub(crate) fn set_status(&self, index: usize, status: SubStatus) {
        self.update_record(index, |record| record.status = status);
    }

    pub(crate) fn mark_active(&self, index: usize, subscription_id: Option<String>) {
        self.update_record(index, |record| {
            record.status = SubStatus::Active;
            record.subscription_id = subscription_id;
        });
    }

    pub(crate) fn retrying_reason(&self, index: usize) -> Option<SubscriptionFailure> {
        match self.read().get(index).map(|record| &record.status) {
            Some(SubStatus::Retrying(reason)) => Some(reason.clone()),
            _ => None,
        }
    }

    pub(crate) fn settle_retrying(&self, index: usize) {
        self.update_record(index, |record| {
            if let SubStatus::Retrying(reason) = &record.status {
                record.status = SubStatus::Failed(reason.clone());
            }
        });
    }

    pub(crate) fn mark_revoked(
        &self,
        subscription_id: &str,
        kind: &str,
        direction: Option<RaidDirection>,
        status: &str,
    ) {
        let index = {
            let records = self.read();
            let by_id = records
                .iter()
                .position(|record| record.subscription_id.as_deref() == Some(subscription_id));
            by_id.or_else(|| {
                records
                    .iter()
                    .position(|record| record.matches_wire(kind, direction))
            })
        };
        if let Some(index) = index {
            self.update_record(index, |record| {
                record.status = SubStatus::Failed(SubscriptionFailure::Revoked(status.to_owned()));
            });
        }
    }

    fn update_record(&self, index: usize, update: impl FnOnce(&mut SubscriptionRecord)) {
        let changed = {
            let mut records = self.write();
            records.get_mut(index).is_some_and(|record| {
                let before = record.clone();
                update(record);
                *record != before
            })
        };
        if changed {
            self.0.changes.bump();
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Vec<SubscriptionRecord>> {
        self.0.records.read_recover()
    }

    fn write(&self) -> RwLockWriteGuard<'_, Vec<SubscriptionRecord>> {
        self.0.records.write_recover()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{SubStatus, SubscriptionFailure, SubscriptionRecord, SubscriptionTracker};
    use crate::vocabulary::RaidDirection;

    const RAID: &str = "channel.raid";
    const FOLLOW: &str = "channel.follow";

    fn active(kind: &str, direction: Option<RaidDirection>) -> SubscriptionRecord {
        SubscriptionRecord {
            kind: kind.to_owned(),
            direction,
            version: "1".to_owned(),
            status: SubStatus::Active,
            subscription_id: None,
        }
    }

    fn revoked() -> SubStatus {
        SubStatus::Failed(SubscriptionFailure::Revoked("user_removed".to_owned()))
    }

    fn statuses_after_revoking(
        records: Vec<SubscriptionRecord>,
        kind: &str,
        direction: Option<RaidDirection>,
    ) -> Vec<SubStatus> {
        let tracker = SubscriptionTracker::default();
        tracker.reset(records);
        tracker.mark_revoked("sub-unlisted", kind, direction, "user_removed");
        tracker
            .snapshot()
            .into_iter()
            .map(|record| record.status)
            .collect()
    }

    fn moved(revisions: &mut forge_platform_core::CollectionRevisions) -> bool {
        futures_util::FutureExt::now_or_never(revisions.changed()).is_some()
    }

    mod revocation_without_known_id {
        use super::*;

        #[rstest]
        #[case::received(Some(RaidDirection::Received), vec![revoked(), SubStatus::Active])]
        #[case::sent(Some(RaidDirection::Sent), vec![SubStatus::Active, revoked()])]
        #[case::undirected(None, vec![SubStatus::Active, SubStatus::Active])]
        fn fails_only_row_of_its_direction(
            #[case] direction: Option<RaidDirection>,
            #[case] expected: Vec<SubStatus>,
        ) {
            let rows = vec![
                active(RAID, Some(RaidDirection::Received)),
                active(RAID, Some(RaidDirection::Sent)),
            ];

            assert_eq!(statuses_after_revoking(rows, RAID, direction), expected);
        }

        #[test]
        fn changes_no_row_of_untracked_kind() {
            assert_eq!(
                statuses_after_revoking(vec![active(FOLLOW, None)], "channel.cheer", None),
                vec![SubStatus::Active]
            );
        }
    }

    mod revision {
        use super::*;

        fn empty(_: &SubscriptionTracker) {}

        fn one_follow(tracker: &SubscriptionTracker) {
            tracker.reset(vec![active(FOLLOW, None)]);
        }

        fn subscribed_follow(tracker: &SubscriptionTracker) {
            one_follow(tracker);
            tracker.mark_active(0, Some("sub-1".to_owned()));
        }

        fn retrying_follow(tracker: &SubscriptionTracker) {
            one_follow(tracker);
            tracker.set_status(0, SubStatus::Retrying(SubscriptionFailure::Transport));
        }

        fn revoke_follow(tracker: &SubscriptionTracker) {
            tracker.mark_revoked("sub-1", FOLLOW, None, "user_removed");
        }

        fn revoked_follow(tracker: &SubscriptionTracker) {
            subscribed_follow(tracker);
            revoke_follow(tracker);
        }

        fn moves_after(
            prepare: fn(&SubscriptionTracker),
            change: fn(&SubscriptionTracker),
        ) -> bool {
            let tracker = SubscriptionTracker::default();
            prepare(&tracker);
            let mut revisions = tracker.revisions();
            change(&tracker);
            moved(&mut revisions)
        }

        #[rstest]
        #[case::new_list(empty, one_follow)]
        #[case::subscription_id_arrives(one_follow, |t: &SubscriptionTracker| {
            t.mark_active(0, Some("sub-1".to_owned()))
        })]
        #[case::retry_starts(one_follow, |t: &SubscriptionTracker| {
            t.set_status(0, SubStatus::Retrying(SubscriptionFailure::Transport))
        })]
        #[case::retry_settles(retrying_follow, |t: &SubscriptionTracker| t.settle_retrying(0))]
        #[case::revoked(subscribed_follow, revoke_follow)]
        #[case::event_recorded(one_follow, |t: &SubscriptionTracker| t.record_event(FOLLOW))]
        fn moves_on_real_change(
            #[case] prepare: fn(&SubscriptionTracker),
            #[case] change: fn(&SubscriptionTracker),
        ) {
            assert!(moves_after(prepare, change));
        }

        #[rstest]
        #[case::same_empty_list(empty, |t: &SubscriptionTracker| t.reset(Vec::new()))]
        #[case::same_list(one_follow, one_follow)]
        #[case::same_status(one_follow, |t: &SubscriptionTracker| t.set_status(0, SubStatus::Active))]
        #[case::missing_row(one_follow, |t: &SubscriptionTracker| t.set_status(1, SubStatus::Pending))]
        #[case::already_active_with_same_id(one_follow, |t: &SubscriptionTracker| {
            t.mark_active(0, None)
        })]
        #[case::nothing_retrying(subscribed_follow, |t: &SubscriptionTracker| t.settle_retrying(0))]
        #[case::revoked_again(revoked_follow, revoke_follow)]
        #[case::unmatched_revocation(subscribed_follow, |t: &SubscriptionTracker| {
            t.mark_revoked("sub-unknown", "channel.unlisted", None, "user_removed")
        })]
        fn stays_on_repeat(
            #[case] prepare: fn(&SubscriptionTracker),
            #[case] change: fn(&SubscriptionTracker),
        ) {
            assert!(!moves_after(prepare, change));
        }

        #[test]
        fn moves_when_reset_clears_event_counts() {
            let tracker = SubscriptionTracker::default();
            one_follow(&tracker);
            tracker.record_event(FOLLOW);
            let mut revisions = tracker.revisions();

            one_follow(&tracker);

            assert!(moved(&mut revisions));
        }
    }

    mod event_counts {
        use super::*;

        #[test]
        fn counts_events_per_subscription_type() {
            let tracker = SubscriptionTracker::default();
            tracker.reset(vec![active(FOLLOW, None)]);

            tracker.record_event(FOLLOW);
            tracker.record_event(FOLLOW);
            tracker.record_event(RAID);

            let counts = tracker.event_counts();
            assert_eq!((counts.get(FOLLOW), counts.get(RAID)), (Some(&2), Some(&1)));
        }

        #[test]
        fn clears_on_resubscribe() {
            let tracker = SubscriptionTracker::default();
            tracker.reset(vec![active(FOLLOW, None)]);
            tracker.record_event(FOLLOW);

            tracker.reset(vec![active(FOLLOW, None)]);

            assert!(tracker.event_counts().is_empty());
        }
    }
}
