use forge_types::IntegrationId;

use forge_integration_lifecycle::LifecycleState;
use forge_integration_presence::IntegrationLifecycle;
use forge_ui_base::Screen;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailRoute {
    Disabled,
    Failed,
    Live,
}

impl DetailRoute {
    pub fn resolve(lifecycle: &IntegrationLifecycle, id: &IntegrationId) -> Self {
        if lifecycle.is_switched_off(id) {
            Self::Disabled
        } else if matches!(lifecycle.state_of(id), LifecycleState::Failed(_)) {
            Self::Failed
        } else {
            Self::Live
        }
    }
}

pub fn is_detail_of(current: &Screen, id: &IntegrationId) -> bool {
    matches!(current, Screen::BuiltinDetail(shown) if shown == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_integration_lifecycle::LifecycleStates;
    use rstest::rstest;

    mod resolve {
        use super::*;

        #[rstest]
        #[case::disabled(LifecycleState::Disabled, DetailRoute::Disabled)]
        #[case::stopping(LifecycleState::Stopping, DetailRoute::Disabled)]
        #[case::failed(
            LifecycleState::Failed(crate::test_support::start_failure("token revoked")),
            DetailRoute::Failed
        )]
        #[case::starting(LifecycleState::Starting, DetailRoute::Live)]
        #[case::running(LifecycleState::Running, DetailRoute::Live)]
        fn follows_lifecycle_state(#[case] state: LifecycleState, #[case] expected: DetailRoute) {
            let id = IntegrationId::new("obs");
            let lifecycle = IntegrationLifecycle::new(
                [(id.clone(), state)]
                    .into_iter()
                    .collect::<LifecycleStates>(),
            );

            assert_eq!(DetailRoute::resolve(&lifecycle, &id), expected);
        }

        #[test]
        fn routes_unknown_integration_to_live_detail() {
            let lifecycle = IntegrationLifecycle::new(LifecycleStates::new());

            assert_eq!(
                DetailRoute::resolve(&lifecycle, &IntegrationId::new("plugin")),
                DetailRoute::Live
            );
        }
    }

    mod is_detail_of {
        use super::*;

        #[rstest]
        #[case::same_integration(Screen::BuiltinDetail(IntegrationId::new("obs")), true)]
        #[case::other_integration(Screen::BuiltinDetail(IntegrationId::new("kick")), false)]
        #[case::hub(Screen::Integrations(None), false)]
        fn matches_only_same_integration_detail(#[case] current: Screen, #[case] expected: bool) {
            assert_eq!(is_detail_of(&current, &IntegrationId::new("obs")), expected);
        }
    }
}
