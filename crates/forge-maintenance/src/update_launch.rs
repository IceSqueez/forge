use std::ffi::OsString;
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::{Arc, Mutex};

use forge_storage::{DATABASE_FILE_NAME, DatabaseFileSchema, database_unit_file_names};
use forge_update::exit_code;
use forge_update::{
    DatabaseUnit, LaunchRole, SchemaProbe, StartAction, SupervisorContext, SupervisorOutcome,
    SupervisorSettings, SystemProcessHost, UpdateError, launch_role, launch_supervisor,
    pending_start_action, run_supervisor,
};

use crate::update_check::CURRENT_VERSION;

const SUPERVISOR_LOG_FILE: &str = "update-supervisor.log";
const SUPERVISOR_LOG_LIMIT_BYTES: u64 = 5 * 1024 * 1024;
const RETIRED_LOG_EXTENSION: &str = "log.1";

pub enum StartDecision {
    Boot { deferred_error: Option<UpdateError> },
    Exit(i32),
}

pub fn decide_start(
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
        LaunchRole::Regular => regular_start(&forge_ui_base::app_paths().data_dir()),
    }
}

fn regular_start(data_dir: &Path) -> StartDecision {
    match pending_start_action(
        data_dir,
        CURRENT_VERSION,
        &forge_types::SystemMonotonicClock,
        SupervisorSettings::default(),
    ) {
        Ok(StartAction::Continue) => StartDecision::Boot {
            deferred_error: None,
        },
        Ok(StartAction::SupervisorRunning) => StartDecision::Exit(exit_code::SUCCESS),
        Ok(StartAction::HandOff) => match launch_supervisor(data_dir) {
            Ok(_) => StartDecision::Exit(exit_code::SUCCESS),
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
        return exit_code::SUPERVISOR_ERROR;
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
            exit_code::SUPERVISOR_ERROR
        }
    }
}

fn supervisor_exit_code(outcome: SupervisorOutcome) -> i32 {
    match outcome {
        SupervisorOutcome::NothingPending
        | SupervisorOutcome::Updated
        | SupervisorOutcome::AwaitingFirstStart => exit_code::SUCCESS,
        SupervisorOutcome::RolledBack | SupervisorOutcome::NotApplied => exit_code::UPDATE_NOT_KEPT,
        SupervisorOutcome::RollbackFailed => exit_code::ROLLBACK_FAILED,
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
    use forge_storage::{DATABASE_FILE_NAME, EXPECTED_SCHEMA_VERSION};
    use forge_update::exit_code::{SUCCESS, SUPERVISOR_ERROR, USAGE_ERROR};
    use forge_update::{SchemaProbe, SupervisorOutcome};

    use super::{StoredSchemaVersion, supervisor_exit_code};
    use forge_host::test_support::pack_fixture::Store;
    use forge_host::test_support::sqlite_database_schema;

    mod supervisor_exit_code {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::nothing_pending(SupervisorOutcome::NothingPending)]
        #[case::updated(SupervisorOutcome::Updated)]
        #[case::awaiting_first_start(SupervisorOutcome::AwaitingFirstStart)]
        fn zero_when_new_version_kept_or_nothing_due(#[case] outcome: SupervisorOutcome) {
            assert_eq!(supervisor_exit_code(outcome), SUCCESS);
        }

        #[rstest]
        #[case::rolled_back(SupervisorOutcome::RolledBack)]
        #[case::not_applied(SupervisorOutcome::NotApplied)]
        #[case::rollback_failed(SupervisorOutcome::RollbackFailed)]
        fn distinct_from_success_usage_and_supervisor_error(#[case] outcome: SupervisorOutcome) {
            let code = supervisor_exit_code(outcome);

            assert!(
                code != 0 && code != USAGE_ERROR && code != SUPERVISOR_ERROR,
                "exits {code}"
            );
        }

        #[test]
        fn rollback_failed_differs_from_rolled_back() {
            assert_ne!(
                supervisor_exit_code(SupervisorOutcome::RollbackFailed),
                supervisor_exit_code(SupervisorOutcome::RolledBack),
            );
        }
    }

    mod current_schema_version {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::missing(None)]
        #[case::empty(Some(&b""[..]))]
        #[case::text(Some(&b"this is not a sqlite database, only some bytes on disk"[..]))]
        #[case::garbage(Some(&[0xff_u8; 4096][..]))]
        fn none_when_database_missing_or_unreadable(#[case] contents: Option<&[u8]>) {
            let dir = tempfile::tempdir().unwrap();
            if let Some(bytes) = contents {
                std::fs::write(dir.path().join(DATABASE_FILE_NAME), bytes).unwrap();
            }

            assert_eq!(
                StoredSchemaVersion(sqlite_database_schema()).current_schema_version(dir.path()),
                None
            );
        }

        #[test]
        fn reads_migrated_database_in_data_dir() {
            let store = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let store = Store::open().await;
                    store.provider.shutdown().await;
                    store
                });

            assert_eq!(
                StoredSchemaVersion(sqlite_database_schema())
                    .current_schema_version(store.data_dir()),
                Some(EXPECTED_SCHEMA_VERSION)
            );
        }
    }
}
