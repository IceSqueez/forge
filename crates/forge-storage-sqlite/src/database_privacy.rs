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
