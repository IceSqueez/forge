use std::sync::Arc;

use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{
    Flag, Setting, SettingsRepo, StorageError, read_stored_setting, write_setting,
};

use forge_integration_lifecycle::LifecycleStates;
use forge_integration_presence::is_desired_on;
use forge_ui_base::Screen;

pub(crate) const FIRST_RUN_COMPLETED: Setting<Flag> = Setting::new(
    "integrations.first_run_completed",
    Flag { default: false },
    MachineLocal,
    Verbatim,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstRun {
    Welcome,
    Completed,
}

impl FirstRun {
    fn decide(completed: bool, any_enabled: bool) -> (Self, bool) {
        match (completed, any_enabled) {
            (true, _) => (FirstRun::Completed, false),
            (false, true) => (FirstRun::Completed, true),
            (false, false) => (FirstRun::Welcome, false),
        }
    }

    pub(crate) fn opening_screen(self, requested: Screen) -> Screen {
        match (self, &requested) {
            (FirstRun::Welcome, Screen::Home) => Screen::Welcome,
            _ => requested,
        }
    }
}

fn any_enabled(states: &LifecycleStates) -> bool {
    states.values().any(is_desired_on)
}

pub(crate) async fn resolve_first_run(
    settings: &dyn SettingsRepo,
    states: &LifecycleStates,
) -> FirstRun {
    let completed = match read_stored_setting(settings, &FIRST_RUN_COMPLETED).await {
        Ok(stored) => stored.is_some(),
        Err(e) => {
            tracing::warn!(error = %e, "could not read whether first run was completed");
            true
        }
    };
    let (first_run, record) = FirstRun::decide(completed, any_enabled(states));
    if record && let Err(e) = record_completed(settings).await {
        tracing::warn!(error = %e, "could not record that first run was completed");
    }
    first_run
}

pub(crate) async fn record_completed(settings: &dyn SettingsRepo) -> Result<(), StorageError> {
    write_setting(settings, &FIRST_RUN_COMPLETED, &true).await
}

pub(crate) fn spawn_record_completed(
    settings: Arc<dyn SettingsRepo>,
    rt_handle: &tokio::runtime::Handle,
) {
    rt_handle.spawn(async move {
        if let Err(e) = record_completed(settings.as_ref()).await {
            tracing::warn!(error = %e, "could not record that first run was completed");
        }
    });
}

#[cfg(test)]
mod tests {
    use forge_storage::test_support::MemorySettings;
    use forge_types::IntegrationId;
    use rstest::rstest;

    use super::*;
    use crate::test_support::{SettingWrite, runtime, test_backend};
    use forge_integration_lifecycle::LifecycleState;

    fn states(state: LifecycleState) -> LifecycleStates {
        LifecycleStates::from([
            (IntegrationId::new("twitch"), LifecycleState::Disabled),
            (IntegrationId::new("obs"), state),
        ])
    }

    fn obs_detail() -> Screen {
        Screen::BuiltinDetail(IntegrationId::new("obs"))
    }

    #[rstest]
    #[case::fresh_install(false, false, (FirstRun::Welcome, false))]
    #[case::upgrade_with_integrations_on(false, true, (FirstRun::Completed, true))]
    #[case::user_switched_all_off_later(true, false, (FirstRun::Completed, false))]
    #[case::returning_user(true, true, (FirstRun::Completed, false))]
    fn welcome_shows_only_before_first_run_with_everything_off(
        #[case] completed: bool,
        #[case] any_enabled: bool,
        #[case] expected: (FirstRun, bool),
    ) {
        assert_eq!(FirstRun::decide(completed, any_enabled), expected);
    }

    #[rstest]
    #[case::welcome_home(FirstRun::Welcome, Screen::Home, Screen::Welcome)]
    #[case::welcome_chat(FirstRun::Welcome, Screen::Chat, Screen::Chat)]
    #[case::welcome_detail(FirstRun::Welcome, obs_detail(), obs_detail())]
    #[case::completed_home(FirstRun::Completed, Screen::Home, Screen::Home)]
    fn welcome_replaces_only_home_screen(
        #[case] first_run: FirstRun,
        #[case] requested: Screen,
        #[case] expected: Screen,
    ) {
        assert_eq!(first_run.opening_screen(requested), expected);
    }

    mod resolve_first_run {
        use super::*;

        fn completion_flag() -> Vec<SettingWrite> {
            vec![(FIRST_RUN_COMPLETED.name().to_owned(), "true".to_owned())]
        }

        #[rstest]
        #[case::integrations_on_without_flag(
            None,
            LifecycleState::Running,
            FirstRun::Completed,
            completion_flag()
        )]
        #[case::flag_already_stored(
            Some("true"),
            LifecycleState::Disabled,
            FirstRun::Completed,
            Vec::new()
        )]
        #[case::fresh_install(None, LifecycleState::Disabled, FirstRun::Welcome, Vec::new())]
        fn records_completion_only_for_install_already_using_integrations(
            #[case] stored: Option<&str>,
            #[case] state: LifecycleState,
            #[case] expected: FirstRun,
            #[case] writes: Vec<SettingWrite>,
        ) {
            let rt = runtime();
            let (settings, mut rx) = test_backend();
            if let Some(value) = stored {
                settings.seed_raw(&FIRST_RUN_COMPLETED, value);
            }

            let resolved = rt.block_on(super::super::resolve_first_run(
                settings.settings_repo().as_ref(),
                &states(state),
            ));

            let written: Vec<SettingWrite> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert_eq!((resolved, written), (expected, writes));
        }

        #[test]
        fn skips_welcome_without_writing_when_flag_is_unreadable() {
            let rt = runtime();
            let settings = MemorySettings::new();
            settings.fail_reads(true);

            let resolved = rt.block_on(super::super::resolve_first_run(
                &settings,
                &states(LifecycleState::Disabled),
            ));

            assert_eq!(
                (resolved, settings.write_log()),
                (FirstRun::Completed, Vec::new())
            );
        }
    }
}
