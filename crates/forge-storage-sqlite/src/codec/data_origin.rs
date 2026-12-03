use forge_types::DataOrigin;

use crate::error::SqliteStorageError;

pub(crate) fn parse_data_origin(raw: &str) -> Result<DataOrigin, SqliteStorageError> {
    DataOrigin::from_label(raw)
        .ok_or_else(|| SqliteStorageError::Decode(format!("unknown data origin '{raw}'")))
}
