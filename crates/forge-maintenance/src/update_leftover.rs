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
