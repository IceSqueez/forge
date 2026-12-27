use forge_components::STICKY_TOAST;
use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{ToastAction, ToastKind, tr};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{
    DataProvider, Flag, Setting, SettingsRepo, read_setting_or_default, write_setting,
};
use forge_update::{InstallEnvironment, leftover_machine_install};
use gpui::{App, AsyncApp};
use tokio::runtime::Handle;

use forge_components::PushToast;
use forge_ui_base::DesktopError;
use forge_ui_base::{detached, open_path};

const INSTALLED_APPS_SETTINGS: &str = "ms-settings:appsfeatures";

pub const LEFTOVER_INSTALL_NOTICED: Setting<Flag> = Setting::new(
    "updates.leftover_install_noticed",
    Flag { default: false },
    MachineLocal,
    Verbatim,
);

#[derive(Debug, Clone, PartialEq, Eq)]
struct LeftoverNotice {
    install_dir: PathBuf,
}

fn leftover_notice(leftover: Option<PathBuf>, noticed: bool) -> Option<LeftoverNotice> {
    let install_dir = leftover?;
    (!noticed).then_some(LeftoverNotice { install_dir })
}

async fn unnoticed_leftover(backend: Arc<dyn DataProvider>) -> Option<LeftoverNotice> {
    let leftover = tokio::task::spawn_blocking(|| {
        InstallEnvironment::current().and_then(|env| leftover_machine_install(&env))
    })
    .await
    .ok()
    .flatten()?;
    let repo = backend.settings_repo();
    let noticed = read_setting_or_default(repo.as_ref(), &LEFTOVER_INSTALL_NOTICED).await;
    leftover_notice(Some(leftover), noticed)
}

pub fn start_leftover_install_notice(
    cx: &mut AsyncApp,
    backend: Arc<dyn DataProvider>,
    rt_handle: Handle,
) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let detection_backend = Arc::clone(&backend);
    let reply = forge_ui_base::on_runtime(&rt_handle, async move {
        unnoticed_leftover(detection_backend).await
    });
    cx.spawn(async move |cx| {
        let Ok(Some(notice)) = reply.await else {
            return;
        };
        tracing::info!(path = %notice.install_dir.display(), "leftover all-users install found");
        cx.update(|cx| raise_leftover_toast(backend, rt_handle, cx));
    })
    .detach();
}

async fn remember_leftover_noticed(repo: &dyn SettingsRepo) {
    if let Err(error) = write_setting(repo, &LEFTOVER_INSTALL_NOTICED, &true).await {
        tracing::warn!(error = %error, "leftover install notice could not be remembered");
    }
}

async fn open_installed_apps(repo: Arc<dyn SettingsRepo>) -> Result<(), DesktopError> {
    remember_leftover_noticed(repo.as_ref()).await;
    open_path(INSTALLED_APPS_SETTINGS).await
}

fn raise_leftover_toast(backend: Arc<dyn DataProvider>, rt_handle: Handle, cx: &mut App) {
    cx.push_toast_full(
        ToastKind::Warn,
        tr!("update_leftover_install"),
        None,
        Some(ToastAction::new(
            tr!("update_leftover_open_action"),
            move |_window, _app: &mut App| {
                detached(
                    &rt_handle,
                    "open the installed apps settings",
                    open_installed_apps(backend.settings_repo()),
                );
            },
        )),
        STICKY_TOAST,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestBackend, pump, runtime, test_backend, writes_to};

    const INSTALL_DIR: &str = "C:\\Program Files\\forge";
    const NOTICED_KEY: &str = "updates.leftover_install_noticed";

    fn leftover() -> Option<PathBuf> {
        Some(PathBuf::from(INSTALL_DIR))
    }

    mod leftover_notice {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::no_leftover_unnoticed(None, false)]
        #[case::no_leftover_noticed(None, true)]
        #[case::leftover_noticed(leftover(), true)]
        fn absent_unless_leftover_unnoticed(
            #[case] leftover: Option<PathBuf>,
            #[case] noticed: bool,
        ) {
            assert_eq!(leftover_notice(leftover, noticed), None);
        }

        #[test]
        fn names_install_dir_when_leftover_unnoticed() {
            assert_eq!(
                leftover_notice(leftover(), false),
                Some(LeftoverNotice {
                    install_dir: PathBuf::from(INSTALL_DIR),
                })
            );
        }
    }

    mod raise_leftover_toast {
        use super::*;

        #[gpui::test]
        fn records_nothing_until_user_acts(cx: &mut gpui::TestAppContext) {
            cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let provider = Arc::clone(&backend) as Arc<dyn DataProvider>;

            cx.update(|cx| raise_leftover_toast(provider, rt.handle().clone(), cx));
            pump(&rt);
            cx.run_until_parked();

            let shown = cx.update(|cx| cx.global::<forge_components::Toasts>().items().len());
            assert_eq!(
                (shown, writes_to(&mut writes, NOTICED_KEY)),
                (1, Vec::<String>::new())
            );
        }
    }

    mod remember_leftover_noticed {
        use super::*;

        fn noticed_after_remember(backend: &TestBackend) -> bool {
            let rt = runtime();
            rt.block_on(remember_leftover_noticed(backend.settings_repo().as_ref()));
            rt.block_on(read_setting_or_default(
                backend.settings_repo().as_ref(),
                &LEFTOVER_INSTALL_NOTICED,
            ))
        }

        #[test]
        fn silences_next_launch() {
            let (backend, _writes) = test_backend();

            let noticed = noticed_after_remember(&backend);

            assert_eq!(leftover_notice(leftover(), noticed), None);
        }

        #[test]
        fn keeps_notice_when_write_fails() {
            let (backend, _writes) = test_backend();
            backend.fail_writes(NOTICED_KEY);

            let noticed = noticed_after_remember(&backend);

            assert!(leftover_notice(leftover(), noticed).is_some());
        }
    }
}
