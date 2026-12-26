#![expect(clippy::unwrap_used, reason = "test fixtures fail loudly by design")]

use std::path::Path;
use std::sync::Arc;

use forge_components::Toasts;
use forge_host::test_support::runtime;
use forge_storage::DataProvider;
use forge_storage::settings::core_settings::{
    BACKUP_SCHEDULE_DESTINATION, BACKUP_SCHEDULE_ENABLED, BACKUP_SCHEDULE_KEY,
    BACKUP_SCHEDULE_LAST_SUCCESS_AT,
};
use forge_storage::write_setting;
use forge_transfer::{
    Passphrase, ScheduleKey, ScheduledBackupHandle, ScheduledBackupParts, SystemBackupClock,
    TransferExclusivity, create_schedule_key, spawn_scheduled_backups,
};
use forge_ui_base::test_support::{install_presentation, settle_until};
use gpui::{AppContext as _, Entity, TestAppContext};
use tempfile::TempDir;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::BackupScheduleView;
use crate::test_support::pack_flow::{PackWorld, pack_world};

pub(crate) const SCHEDULED_PREFIX: &str = "forge-scheduled-";

pub struct ScheduleRig {
    pub rt: tokio::runtime::Runtime,
    pub world: PackWorld,
    pub destination: TempDir,
    pub view: Entity<BackupScheduleView>,
    pub(crate) _service: ScheduledBackupHandle,
}

pub fn key_for(passphrase: &str) -> ScheduleKey {
    create_schedule_key(&Passphrase::new(passphrase.to_owned())).unwrap()
}

#[derive(Clone)]
pub enum ScheduleSeed {
    Enabled(bool),
    Key(String),
    LastSuccessAt(String),
}

impl ScheduleSeed {
    async fn apply(&self, provider: &dyn DataProvider) {
        match self {
            Self::Enabled(enabled) => {
                write_setting(
                    provider.settings_repo().as_ref(),
                    &BACKUP_SCHEDULE_ENABLED,
                    enabled,
                )
                .await
            }
            Self::Key(encoded) => {
                write_setting(
                    provider.settings_repo().as_ref(),
                    &BACKUP_SCHEDULE_KEY,
                    &Some(encoded.clone()),
                )
                .await
            }
            Self::LastSuccessAt(at) => {
                write_setting(
                    provider.settings_repo().as_ref(),
                    &BACKUP_SCHEDULE_LAST_SUCCESS_AT,
                    &Some(at.clone()),
                )
                .await
            }
        }
        .unwrap();
    }
}

pub fn unattended_seeds(key: &ScheduleKey) -> Vec<ScheduleSeed> {
    vec![
        ScheduleSeed::Enabled(true),
        ScheduleSeed::Key(key.encode().unwrap()),
        ScheduleSeed::LastSuccessAt(just_now().format(&Rfc3339).unwrap()),
    ]
}

pub(crate) fn just_now() -> OffsetDateTime {
    OffsetDateTime::now_utc().replace_nanosecond(0).unwrap()
}

pub fn schedule_rig(cx: &mut TestAppContext, seeds: &[ScheduleSeed]) -> ScheduleRig {
    install_presentation(cx);
    cx.update(|cx| cx.set_global(Toasts::new()));
    let rt = runtime();
    let world = pack_world(&rt);
    let destination = tempfile::tempdir().unwrap();
    let shown_destination = destination.path().to_string_lossy().into_owned();
    let exclusivity = TransferExclusivity::new();
    let provider = Arc::clone(world.provider());
    let service = rt.block_on(async {
        write_setting(
            provider.settings_repo().as_ref(),
            &BACKUP_SCHEDULE_DESTINATION,
            &Some(shown_destination.clone()),
        )
        .await
        .unwrap();
        for seed in seeds {
            seed.apply(provider.as_ref()).await;
        }
        spawn_scheduled_backups(ScheduledBackupParts {
            provider: Arc::clone(&provider),
            data_dir: world.data_dir(),
            exclusivity: exclusivity.clone(),
            clock: Arc::new(SystemBackupClock),
        })
    });
    let handle = rt.handle().clone();
    let data_dir = world.data_dir();
    let (view_service, view_exclusivity) = (service.clone(), exclusivity.clone());
    let view = cx.update(|cx| {
        cx.new(|cx| {
            BackupScheduleView::new(
                provider as Arc<dyn DataProvider>,
                handle,
                view_service,
                view_exclusivity,
                data_dir,
                cx,
            )
        })
    });
    let rig = ScheduleRig {
        rt,
        world,
        destination,
        view,
        _service: service,
    };
    settle_until(cx, &rig.rt, |cx| {
        rig.view.read_with(cx, |view, _| {
            view.settings
                .loaded()
                .and_then(|settings| settings.destination.as_deref())
                == Some(shown_destination.as_str())
        })
    });
    rig
}

impl ScheduleRig {
    pub fn scheduled_bundles(&self) -> Vec<String> {
        bundles_in(self.destination.path())
    }
}

pub(crate) fn bundles_in(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(SCHEDULED_PREFIX))
                .collect()
        })
        .unwrap_or_default()
}
