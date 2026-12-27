use std::sync::Arc;

use forge_storage::{Language, StorageError};
use forge_types::MessageCatalog;

pub(crate) use forge_host::test_support::{
    GatedSchedule, LiveAliases, ReadFault, SETTINGS_READ_FAILED, SettingWrite, TestBackend,
    alive_tasks, gated_running_schedule, gated_running_schedule_sharing, keyless_enabled_schedule,
    live_alias, neutral_pipeline_config, paused_runtime, pump, pump_until, runtime,
    spawn_speak_queue, test_backend, test_backend_with_gated_export, test_backend_with_late_export,
    test_backend_with_stalling_export, wait_until_worker_drains_to, within_hang_guard,
    worker_runtime, writes_to, yield_until,
};
pub(crate) use forge_ui_base::test_support::{
    FORMAT_ISOLATES, click_selector, error_toasts, in_test_app, install_presentation,
    open_under_root, settle_paused_runtime_work, settle_runtime_work, settle_until,
};

use crate::locale_fragment;

const PRODUCER_CATALOGS: [MessageCatalog; 4] = [
    forge_types::COMMON_MESSAGES,
    forge_ui_base::REPO_MESSAGES,
    forge_transfer::TRANSFER_MESSAGES,
    forge_overlay_delivery::OVERLAY_DELIVERY_MESSAGES,
];

fn own_catalogs(lang: Language) -> Vec<&'static str> {
    [
        locale_fragment(lang),
        forge_ui_base::locale_fragment(lang),
        forge_form_kit::locale_fragment(lang),
    ]
    .into_iter()
    .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
        Language::En => catalog.en_ftl,
        Language::Uk => catalog.uk_ftl,
    }))
    .collect()
}

pub(crate) fn install_language(lang: Language) {
    forge_components::install_thread_language(
        forge_ui_base::catalog_language(lang),
        &own_catalogs(lang),
    );
}

pub(crate) fn shown_in_english<F>(failure: F) -> String
where
    F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
{
    forge_ui_base::test_support::shown_in_english(install_language, failure)
}

pub(crate) struct StalledDownloader;

#[async_trait::async_trait]
impl crate::ArtifactDownloader for StalledDownloader {
    async fn download(
        &self,
        _artifact: &forge_update::Artifact,
        _staging_dir: &std::path::Path,
        _progress: &forge_update::ProgressSender,
        _cancel: &forge_update::CancelSignal,
    ) -> Result<forge_update::StagedArtifact, forge_update::UpdateError> {
        std::future::pending().await
    }
}

struct CurrentSchemaDatabase;

impl forge_storage::DatabaseFileSchema for CurrentSchemaDatabase {
    fn applied_schema_version(&self, _: &std::path::Path) -> Result<Option<u32>, StorageError> {
        Ok(None)
    }

    fn inspect(
        &self,
        _: &std::path::Path,
    ) -> Result<Option<forge_storage::StoredDatabase>, StorageError> {
        Ok(Some(forge_storage::StoredDatabase {
            schema: forge_storage::StoredSchema::Current {
                version: forge_storage::EXPECTED_SCHEMA_VERSION,
            },
            holds_credentials: false,
        }))
    }
}

fn legacy_backup_bundle(dir: &std::path::Path) -> std::path::PathBuf {
    use std::io::Write;

    let database = b"restored database";
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(database.len() as u64);
    header.set_mode(0o600);
    builder
        .append_data(
            &mut header,
            format!(
                "{}/{}",
                forge_transfer::ARCHIVE_ROOT,
                forge_storage::DATABASE_FILE_NAME
            ),
            &database[..],
        )
        .unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&builder.into_inner().unwrap()).unwrap();
    let bundle = dir.join("legacy.tar.gz");
    std::fs::write(&bundle, gz.finish().unwrap()).unwrap();
    bundle
}

pub(crate) fn staged_restore_in(
    rt: &tokio::runtime::Runtime,
    data_dir: &std::path::Path,
) -> forge_transfer::StagedRestore {
    let bundles = tempfile::TempDir::new().unwrap();
    rt.block_on(forge_transfer::stage_full_restore(
        forge_transfer::StageRequest {
            bundle: legacy_backup_bundle(bundles.path()),
            data_dir: data_dir.to_path_buf(),
            passphrase: None,
            database_schema: Arc::new(CurrentSchemaDatabase),
        },
    ))
    .unwrap()
}
