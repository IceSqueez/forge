use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use sqlx::sqlite::SqliteConnectOptions;

use crate::error::SqliteStorageError;

const SIDECAR_SUFFIXES: [&str; 2] = ["-wal", "-shm"];

pub(crate) fn restrict_database_files(url: &str) -> Result<(), SqliteStorageError> {
    let options = SqliteConnectOptions::from_str(url).map_err(SqliteStorageError::Sqlx)?;
    let database = options.get_filename();
    if let Err(error) = restrict(database) {
        tracing::warn!(%error, "database files could not be restricted to their owner");
    }
    Ok(())
}

fn restrict(database: &Path) -> io::Result<()> {
    match forge_durable::create_private(database) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            forge_durable::restrict_to_owner(database)?;
        }
        Err(error) => return Err(error),
    }
    for suffix in SIDECAR_SUFFIXES {
        forge_durable::restrict_to_owner(&sidecar(database, suffix))?;
    }
    Ok(())
}

fn sidecar(database: &Path, suffix: &str) -> PathBuf {
    let mut path = OsString::from(database);
    path.push(suffix);
    PathBuf::from(path)
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use tempfile::TempDir;

    use super::*;

    const OWNER_ONLY: u32 = 0o600;
    const WIDE: u32 = 0o644;
    const PERMISSION_BITS: u32 = 0o777;

    fn mode_of(path: &Path) -> std::io::Result<u32> {
        Ok(fs::metadata(path)?.permissions().mode() & PERMISSION_BITS)
    }

    fn url_of(path: &Path) -> String {
        format!("sqlite://{}", path.display())
    }

    mod restrict_database_files {
        use rstest::rstest;

        use super::*;

        #[test]
        fn creates_missing_database_owner_only() {
            let home = TempDir::new().unwrap();
            let database = home.path().join("forge.db");

            restrict_database_files(&url_of(&database)).unwrap();

            assert_eq!(mode_of(&database).unwrap(), OWNER_ONLY);
        }

        #[rstest]
        #[case::database(None)]
        #[case::wal(Some("-wal"))]
        #[case::shm(Some("-shm"))]
        fn narrows_existing_file_to_owner(#[case] suffix: Option<&str>) {
            let home = TempDir::new().unwrap();
            let database = home.path().join("forge.db");
            let units = [
                database.clone(),
                sidecar(&database, "-wal"),
                sidecar(&database, "-shm"),
            ];
            for unit in &units {
                fs::write(unit, b"").unwrap();
                fs::set_permissions(unit, fs::Permissions::from_mode(WIDE)).unwrap();
            }

            restrict_database_files(&url_of(&database)).unwrap();

            let checked =
                suffix.map_or_else(|| database.clone(), |suffix| sidecar(&database, suffix));
            assert_eq!(mode_of(&checked).unwrap(), OWNER_ONLY);
        }

        #[test]
        fn succeeds_when_restriction_fails() {
            let home = TempDir::new().unwrap();
            let database = home.path().join("missing").join("forge.db");

            assert!(restrict_database_files(&url_of(&database)).is_ok());
        }
    }
}
