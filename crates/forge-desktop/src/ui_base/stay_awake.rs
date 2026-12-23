use std::sync::Arc;

use forge_awake::{StatusWatch, StayAwake, StayAwakeConfig};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{Flag, Setting, SettingsRepo, read_setting_or_default, write_setting};
use gpui::Context;

use crate::shared::repo_failure::RepoFailure;
use crate::ui_base::async_bridge::{SnapshotWriter, WriteOutcome};

pub(crate) const ENABLED_BY_DEFAULT: bool = true;

pub(crate) const STAY_AWAKE: Setting<Flag> = Setting::new(
    "app.stay_awake",
    Flag {
        default: ENABLED_BY_DEFAULT,
    },
    MachineLocal,
    Verbatim,
);

pub(crate) const HOLD_REASON_KEY: &str = "stay_awake_hold_reason";

#[derive(Clone)]
pub(crate) struct StayAwakeSetting {
    service: StayAwake,
    settings: Arc<dyn SettingsRepo>,
    writer: Arc<SnapshotWriter>,
}

impl StayAwakeSetting {
    pub(crate) fn watch(&self) -> StatusWatch {
        self.service.watch()
    }

    pub(crate) fn release(&self) {
        self.service.release();
    }

    pub(crate) fn set_enabled<V: 'static>(
        &self,
        enabled: bool,
        on_settled: impl FnOnce(&mut V, WriteOutcome, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) {
        let settings = Arc::clone(&self.settings);
        let service = self.service.clone();
        self.writer.write(
            async move {
                write_setting(settings.as_ref(), &STAY_AWAKE, &enabled)
                    .await
                    .map_err(RepoFailure::from)?;
                service.set_enabled(enabled).map_err(RepoFailure::from)
            },
            on_settled,
            cx,
        );
    }
}

pub(crate) async fn start_stay_awake(
    settings: Arc<dyn SettingsRepo>,
    reason: String,
) -> StayAwakeSetting {
    let enabled = read_setting_or_default(settings.as_ref(), &STAY_AWAKE).await;
    let service = StayAwake::spawn(StayAwakeConfig { enabled, reason });
    StayAwakeSetting {
        service,
        settings,
        writer: Arc::new(SnapshotWriter::new(&tokio::runtime::Handle::current())),
    }
}
