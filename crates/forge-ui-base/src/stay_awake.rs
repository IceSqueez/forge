use std::sync::Arc;

use forge_awake::{StatusWatch, StayAwake, StayAwakeConfig};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{Flag, Setting, SettingsRepo, read_setting_or_default, write_setting};
use gpui::Context;

use crate::async_bridge::{SnapshotWriter, WriteOutcome};
use crate::repo_failure::RepoFailure;

pub const ENABLED_BY_DEFAULT: bool = true;

pub const STAY_AWAKE: Setting<Flag> = Setting::new(
    "app.stay_awake",
    Flag {
        default: ENABLED_BY_DEFAULT,
    },
    MachineLocal,
    Verbatim,
);

pub const HOLD_REASON_KEY: &str = "stay_awake_hold_reason";

#[derive(Clone)]
pub struct StayAwakeSetting {
    service: StayAwake,
    settings: Arc<dyn SettingsRepo>,
    writer: Arc<SnapshotWriter>,
}

impl StayAwakeSetting {
    pub fn watch(&self) -> StatusWatch {
        self.service.watch()
    }

    pub fn release(&self) {
        self.service.release();
    }

    pub fn set_enabled<V: 'static>(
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

pub async fn start_stay_awake(settings: Arc<dyn SettingsRepo>, reason: String) -> StayAwakeSetting {
    let enabled = read_setting_or_default(settings.as_ref(), &STAY_AWAKE).await;
    let service = StayAwake::spawn(StayAwakeConfig { enabled, reason });
    StayAwakeSetting {
        service,
        settings,
        writer: Arc::new(SnapshotWriter::new(&tokio::runtime::Handle::current())),
    }
}
