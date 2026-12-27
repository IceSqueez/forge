use std::collections::HashSet;

use forge_platform_core::ConnectionAffordance;
use forge_types::IntegrationId;

use forge_integration_lifecycle::{IntegrationStartError, LifecycleState, LifecycleStates};

#[derive(Debug, Clone, PartialEq)]
pub enum CardStatus {
    Disabled,
    Starting,
    Stopping,
    Failed(IntegrationStartError),
    Active,
    Connected,
    NotConnected,
}

impl CardStatus {
    pub fn resolve(
        state: &LifecycleState,
        connection: ConnectionAffordance,
        connected: bool,
    ) -> Self {
        match state {
            LifecycleState::Disabled => Self::Disabled,
            LifecycleState::Starting => Self::Starting,
            LifecycleState::Stopping => Self::Stopping,
            LifecycleState::Failed(reason) => Self::Failed(reason.clone()),
            LifecycleState::Running => match (connection, connected) {
                (ConnectionAffordance::Connectionless, _) => Self::Active,
                (ConnectionAffordance::Connectable | ConnectionAffordance::Configured, true) => {
                    Self::Connected
                }
                (ConnectionAffordance::Connectable | ConnectionAffordance::Configured, false) => {
                    Self::NotConnected
                }
            },
        }
    }
}

pub struct IntegrationLifecycle {
    states: LifecycleStates,
}

impl IntegrationLifecycle {
    pub fn new(states: LifecycleStates) -> Self {
        Self { states }
    }

    pub fn replace(&mut self, states: LifecycleStates) -> bool {
        if self.states == states {
            return false;
        }
        self.states = states;
        true
    }

    pub fn state_of(&self, id: &IntegrationId) -> LifecycleState {
        self.states
            .get(id)
            .cloned()
            .unwrap_or(LifecycleState::Disabled)
    }

    pub fn is_known(&self, id: &IntegrationId) -> bool {
        self.states.contains_key(id)
    }

    pub fn is_on(&self, id: &IntegrationId) -> bool {
        is_desired_on(&self.state_of(id))
    }

    pub fn is_switched_off(&self, id: &IntegrationId) -> bool {
        self.is_known(id) && !self.is_on(id)
    }

    pub(crate) fn switched_off(&self) -> HashSet<IntegrationId> {
        self.states
            .iter()
            .filter(|(_, state)| !is_desired_on(state))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(crate) fn failed(&self) -> HashSet<IntegrationId> {
        self.states
            .iter()
            .filter(|(_, state)| matches!(state, LifecycleState::Failed(_)))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn on_count<'a>(&self, ids: impl Iterator<Item = &'a IntegrationId>) -> usize {
        ids.filter(|id| self.is_on(id)).count()
    }
}

pub fn is_desired_on(state: &LifecycleState) -> bool {
    matches!(
        state,
        LifecycleState::Starting | LifecycleState::Running | LifecycleState::Failed(_)
    )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const FAILURE: &str = "the token was revoked";

    fn failed() -> LifecycleState {
        LifecycleState::Failed(crate::test_support::start_failure(FAILURE))
    }

    fn lifecycle_of(states: &[(&'static str, LifecycleState)]) -> IntegrationLifecycle {
        IntegrationLifecycle::new(
            states
                .iter()
                .map(|(id, state)| (IntegrationId::new(*id), state.clone()))
                .collect::<LifecycleStates>(),
        )
    }

    fn every_state() -> IntegrationLifecycle {
        lifecycle_of(&[
            ("disabled", LifecycleState::Disabled),
            ("stopping", LifecycleState::Stopping),
            ("starting", LifecycleState::Starting),
            ("running", LifecycleState::Running),
            ("failed", failed()),
        ])
    }

    mod card_status {
        use super::*;

        #[rstest]
        #[case::connectable_connected(
            ConnectionAffordance::Connectable,
            true,
            CardStatus::Connected
        )]
        #[case::connectable_disconnected(
            ConnectionAffordance::Connectable,
            false,
            CardStatus::NotConnected
        )]
        #[case::configured_connected(ConnectionAffordance::Configured, true, CardStatus::Connected)]
        #[case::configured_disconnected(
            ConnectionAffordance::Configured,
            false,
            CardStatus::NotConnected
        )]
        #[case::connectionless_connected(
            ConnectionAffordance::Connectionless,
            true,
            CardStatus::Active
        )]
        #[case::connectionless_disconnected(
            ConnectionAffordance::Connectionless,
            false,
            CardStatus::Active
        )]
        fn running_resolves_by_connection(
            #[case] connection: ConnectionAffordance,
            #[case] connected: bool,
            #[case] expected: CardStatus,
        ) {
            assert_eq!(
                CardStatus::resolve(&LifecycleState::Running, connection, connected),
                expected
            );
        }

        #[rstest]
        #[case::disabled(LifecycleState::Disabled, CardStatus::Disabled)]
        #[case::starting(LifecycleState::Starting, CardStatus::Starting)]
        #[case::stopping(LifecycleState::Stopping, CardStatus::Stopping)]
        #[case::failed(
            failed(),
            CardStatus::Failed(crate::test_support::start_failure(FAILURE))
        )]
        fn non_running_state_overrides_live_connection(
            #[case] state: LifecycleState,
            #[case] expected: CardStatus,
        ) {
            assert_eq!(
                CardStatus::resolve(&state, ConnectionAffordance::Connectable, true),
                expected
            );
        }
    }

    #[rstest]
    #[case::disabled(LifecycleState::Disabled, false)]
    #[case::starting(LifecycleState::Starting, true)]
    #[case::running(LifecycleState::Running, true)]
    #[case::stopping(LifecycleState::Stopping, false)]
    #[case::failed(failed(), true)]
    fn is_desired_on_follows_user_wish(#[case] state: LifecycleState, #[case] on: bool) {
        assert_eq!(is_desired_on(&state), on);
    }

    mod absent_integration {
        use super::*;

        fn twitch_running_kick_off() -> IntegrationLifecycle {
            lifecycle_of(&[
                ("twitch", LifecycleState::Running),
                ("kick", LifecycleState::Disabled),
            ])
        }

        #[test]
        fn is_not_counted_on() {
            let ids = ["twitch", "kick", "obs"].map(IntegrationId::new);

            assert_eq!(twitch_running_kick_off().on_count(ids.iter()), 1);
        }

        #[test]
        fn reads_as_disabled() {
            assert_eq!(
                twitch_running_kick_off().state_of(&IntegrationId::new("obs")),
                LifecycleState::Disabled
            );
        }
    }

    #[rstest]
    #[case::disabled("disabled", true)]
    #[case::stopping("stopping", true)]
    #[case::starting("starting", false)]
    #[case::running("running", false)]
    #[case::failed("failed", false)]
    #[case::unknown("unknown", false)]
    fn is_switched_off_only_when_user_turned_it_off(#[case] id: &'static str, #[case] off: bool) {
        assert_eq!(every_state().is_switched_off(&IntegrationId::new(id)), off);
    }

    #[test]
    fn switched_off_set_holds_disabled_with_stopping() {
        assert_eq!(
            every_state().switched_off(),
            HashSet::from([
                IntegrationId::new("disabled"),
                IntegrationId::new("stopping")
            ])
        );
    }

    #[test]
    fn failed_set_holds_only_failed_state() {
        assert_eq!(
            every_state().failed(),
            HashSet::from([IntegrationId::new("failed")])
        );
    }

    mod replace {
        use super::*;

        fn twitch_running() -> LifecycleStates {
            LifecycleStates::from([(IntegrationId::new("twitch"), LifecycleState::Running)])
        }

        #[test]
        fn reports_no_change_for_same_states() {
            let mut lifecycle = IntegrationLifecycle::new(twitch_running());

            assert!(!lifecycle.replace(twitch_running()));
        }

        #[test]
        fn reports_change_for_different_states() {
            let mut lifecycle = IntegrationLifecycle::new(twitch_running());

            assert!(lifecycle.replace(LifecycleStates::from([(
                IntegrationId::new("twitch"),
                failed()
            )])));
        }

        #[test]
        fn stores_new_states() {
            let twitch = IntegrationId::new("twitch");
            let mut lifecycle = IntegrationLifecycle::new(twitch_running());

            lifecycle.replace(LifecycleStates::from([(twitch.clone(), failed())]));

            assert_eq!(lifecycle.state_of(&twitch), failed());
        }
    }
}
