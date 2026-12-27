use std::sync::{Arc, RwLock};

use forge_types::RecoverRwLock;

use crate::collections::{CollectionRevisionSignal, CollectionRevisions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialState {
    Valid,
    ReauthRequired,
    Rejected,
}

#[derive(Debug, Clone)]
pub struct CredentialStateTracker {
    state: Arc<RwLock<CredentialState>>,
    status_signal: Arc<CollectionRevisionSignal>,
}

impl CredentialStateTracker {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(CredentialState::Valid)),
            status_signal: Arc::new(CollectionRevisionSignal::new()),
        }
    }

    pub fn current(&self) -> CredentialState {
        *self.state.read_recover()
    }

    pub fn report(&self, state: CredentialState) {
        let previous = std::mem::replace(&mut *self.state.write_recover(), state);
        if previous != state {
            self.status_signal.bump();
        }
    }

    pub fn status_signal(&self) -> Arc<CollectionRevisionSignal> {
        Arc::clone(&self.status_signal)
    }

    pub fn revisions(&self) -> CollectionRevisions {
        self.status_signal.subscribe()
    }
}

impl Default for CredentialStateTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod report {
        use super::*;

        #[test]
        fn same_state_as_initial_keeps_revision() {
            let tracker = CredentialStateTracker::new();
            let mut revisions = tracker.revisions();

            tracker.report(CredentialState::Valid);

            assert!(!revisions.moved());
        }

        #[rstest]
        fn new_state_bumps_revision(
            #[values(CredentialState::ReauthRequired, CredentialState::Rejected)]
            state: CredentialState,
        ) {
            let tracker = CredentialStateTracker::new();
            let mut revisions = tracker.revisions();

            tracker.report(state);

            assert!(revisions.moved());
        }

        #[rstest]
        fn new_state_becomes_current(
            #[values(CredentialState::ReauthRequired, CredentialState::Rejected)]
            state: CredentialState,
        ) {
            let tracker = CredentialStateTracker::new();

            tracker.report(state);

            assert_eq!(tracker.current(), state);
        }

        #[rstest]
        fn repeated_state_keeps_revision(
            #[values(CredentialState::ReauthRequired, CredentialState::Rejected)]
            state: CredentialState,
        ) {
            let tracker = CredentialStateTracker::new();
            tracker.report(state);
            let mut revisions = tracker.revisions();

            tracker.report(state);

            assert!(!revisions.moved());
        }

        #[test]
        fn return_to_valid_bumps_revision() {
            let tracker = CredentialStateTracker::new();
            tracker.report(CredentialState::Rejected);
            let mut revisions = tracker.revisions();

            tracker.report(CredentialState::Valid);

            assert!(revisions.moved());
        }
    }

    mod clone {
        use super::*;

        #[test]
        fn report_through_clone_updates_shared_state() {
            let tracker = CredentialStateTracker::new();

            tracker.clone().report(CredentialState::Rejected);

            assert_eq!(tracker.current(), CredentialState::Rejected);
        }

        #[test]
        fn report_through_clone_bumps_shared_revisions() {
            let tracker = CredentialStateTracker::new();
            let mut revisions = tracker.clone().revisions();

            tracker.clone().report(CredentialState::Rejected);

            assert!(revisions.moved());
        }
    }
}
