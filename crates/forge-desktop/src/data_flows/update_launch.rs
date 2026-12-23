use std::ffi::OsString;
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::{Arc, Mutex};

use forge_storage::{DATABASE_FILE_NAME, DatabaseFileSchema, database_unit_file_names};
use forge_update::{
    DatabaseUnit, LaunchRole, SchemaProbe, StartAction, SupervisorContext, SupervisorOutcome,
    SupervisorSettings, SystemProcessHost, UpdateError, launch_role, launch_supervisor,
    pending_start_action, run_supervisor,
};

use crate::data_flows::update_check::CURRENT_VERSION;

const EXIT_SUCCESS: i32 = 0;
const EXIT_SUPERVISOR_ERROR: i32 = 1;
const EXIT_UPDATE_NOT_KEPT: i32 = 3;
const EXIT_ROLLBACK_FAILED: i32 = 4;

const SUPERVISOR_LOG_FILE: &str = "update-supervisor.log";
const SUPERVISOR_LOG_LIMIT_BYTES: u64 = 5 * 1024 * 1024;
const RETIRED_LOG_EXTENSION: &str = "log.1";

pub(crate) enum StartDecision {
    Boot { deferred_error: Option<UpdateError> },
    Exit(i32),
}

pub(crate) fn decide_start(
    args: impl IntoIterator<Item = OsString>,
    database_schema: Arc<dyn DatabaseFileSchema>,
) -> StartDecision {
    match launch_role(args) {
        LaunchRole::Supervisor { data_dir } => {
            StartDecision::Exit(supervise(&data_dir, database_schema))
        }
        LaunchRole::Candidate => StartDecision::Boot {
            deferred_error: None,
        },
        LaunchRole::Regular => regular_start(&crate::ui_base::app_paths::app_paths().data_dir()),
    }
}

fn regular_start(data_dir: &Path) -> StartDecision {
    match pending_start_action(data_dir, CURRENT_VERSION) {
        Ok(StartAction::Continue) => StartDecision::Boot {
            deferred_error: None,
        },
        Ok(StartAction::SupervisorRunning) => StartDecision::Exit(EXIT_SUCCESS),
        Ok(StartAction::HandOff) => match launch_supervisor(data_dir) {
            Ok(_) => StartDecision::Exit(EXIT_SUCCESS),
            Err(error) => StartDecision::Boot {
                deferred_error: Some(error),
            },
        },
        Err(error) => StartDecision::Boot {
            deferred_error: Some(error),
        },
    }
}

struct StoredSchemaVersion(Arc<dyn DatabaseFileSchema>);

impl SchemaProbe for StoredSchemaVersion {
    fn current_schema_version(&self, data_dir: &Path) -> Option<u32> {
        self.0
            .applied_schema_version(&data_dir.join(DATABASE_FILE_NAME))
            .ok()
            .flatten()
    }
}

fn supervise(data_dir: &Path, database_schema: Arc<dyn DatabaseFileSchema>) -> i32 {
    init_supervisor_logging(data_dir);
    let Some(database) = DatabaseUnit::from_file_names(database_unit_file_names()) else {
        tracing::error!("update supervisor has no database file names; nothing was changed");
        return EXIT_SUPERVISOR_ERROR;
    };
    let mut host = SystemProcessHost::new();
    let outcome = run_supervisor(SupervisorContext {
        data_dir,
        database: &database,
        settings: SupervisorSettings::default(),
        host: &mut host,
        clock: &forge_types::SystemMonotonicClock,
        schema: &StoredSchemaVersion(database_schema),
    });
    match outcome {
        Ok(outcome) => {
            tracing::info!(?outcome, "update supervisor finished");
            supervisor_exit_code(outcome)
        }
        Err(error) => {
            tracing::error!(error = %error, "update supervisor failed");
            EXIT_SUPERVISOR_ERROR
        }
    }
}

fn supervisor_exit_code(outcome: SupervisorOutcome) -> i32 {
    match outcome {
        SupervisorOutcome::NothingPending
        | SupervisorOutcome::Updated
        | SupervisorOutcome::AwaitingFirstStart => EXIT_SUCCESS,
        SupervisorOutcome::RolledBack | SupervisorOutcome::NotApplied => EXIT_UPDATE_NOT_KEPT,
        SupervisorOutcome::RollbackFailed => EXIT_ROLLBACK_FAILED,
    }
}

fn retire_oversized_log(path: &Path) -> std::io::Result<()> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.len() > SUPERVISOR_LOG_LIMIT_BYTES => {
            std::fs::rename(path, path.with_extension(RETIRED_LOG_EXTENSION))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn init_supervisor_logging(data_dir: &Path) {
    let log_dir = data_dir.join(forge_paths::LOGS_DIR_NAME);
    let log_path = log_dir.join(SUPERVISOR_LOG_FILE);
    let file = forge_durable::create_private_dir_all(&log_dir).and_then(|()| {
        retire_oversized_log(&log_path)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        forge_durable::restrict_to_owner(&log_path)?;
        Ok(file)
    });
    let builder = tracing_subscriber::fmt()
        .with_target(false)
        .with_ansi(false);
    match file {
        Ok(file) => builder.with_writer(Mutex::new(file)).init(),
        Err(_) => builder.with_writer(std::io::stderr).init(),
    }
}

#[cfg(test)]
mod tests {

    use forge_storage::{DATABASE_FILE_NAME, DataProvider, EXPECTED_SCHEMA_VERSION};
    use forge_update::{SchemaProbe, SupervisorOutcome};

    use super::{EXIT_SUPERVISOR_ERROR, StoredSchemaVersion, supervisor_exit_code};
    use crate::EXIT_USAGE_ERROR;
    use forge_storage_sqlite::SqliteDatabaseFileSchema;
    use std::sync::Arc;

    const TEST_KEY: [u8; 32] = [0x5a; 32];

    #[test]
    fn supervisor_exits_zero_only_when_the_new_version_is_kept_or_nothing_was_due() {
        for outcome in [
            SupervisorOutcome::NothingPending,
            SupervisorOutcome::Updated,
            SupervisorOutcome::AwaitingFirstStart,
        ] {
            assert_eq!(supervisor_exit_code(outcome), 0, "for {outcome:?}");
        }
        for outcome in [
            SupervisorOutcome::RolledBack,
            SupervisorOutcome::NotApplied,
            SupervisorOutcome::RollbackFailed,
        ] {
            let code = supervisor_exit_code(outcome);
            assert!(
                code != 0 && code != EXIT_USAGE_ERROR && code != EXIT_SUPERVISOR_ERROR,
                "{outcome:?} exits {code}, indistinguishable from success, usage or supervisor error"
            );
        }
    }

    #[test]
    fn a_failed_rollback_exits_differently_from_a_completed_one() {
        assert_ne!(
            supervisor_exit_code(SupervisorOutcome::RollbackFailed),
            supervisor_exit_code(SupervisorOutcome::RolledBack),
        );
    }

    #[test]
    fn schema_probe_reports_no_version_for_a_missing_or_unreadable_database() {
        for contents in [
            None,
            Some(&b""[..]),
            Some(&b"this is not a sqlite database, only some bytes on disk"[..]),
            Some(&[0xff_u8; 4096][..]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            if let Some(bytes) = contents {
                std::fs::write(dir.path().join(DATABASE_FILE_NAME), bytes).unwrap();
            }
            assert_eq!(
                StoredSchemaVersion(Arc::new(SqliteDatabaseFileSchema))
                    .current_schema_version(dir.path()),
                None,
                "for {contents:?}"
            );
        }
    }

    #[test]
    fn schema_probe_reads_the_version_of_the_migrated_database_in_the_data_dir() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join(DATABASE_FILE_NAME).display());
        let media = dir.path().join("media");
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let backend = forge_storage_sqlite::SqliteBackend::open(
                    forge_storage_sqlite::OpenConfig::fixed_key(&url, TEST_KEY, media),
                )
                .await
                .unwrap();
                backend.shutdown().await;
            });

        assert_eq!(
            StoredSchemaVersion(Arc::new(SqliteDatabaseFileSchema))
                .current_schema_version(dir.path()),
            Some(EXPECTED_SCHEMA_VERSION)
        );
    }
}
