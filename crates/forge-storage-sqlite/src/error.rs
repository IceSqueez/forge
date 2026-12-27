#[derive(Debug, thiserror::Error)]
pub enum SqliteStorageError {
    #[error("migration failed ({migration}): {reason}")]
    Migration { migration: String, reason: String },

    #[error("schema version mismatch: code expects {expected}, database is at {found}")]
    SchemaMismatch { expected: u32, found: u32 },

    #[error("database predates the baseline schema (legacy version {found})")]
    PreBaselineSchema { found: u32 },

    #[error("unrecognized migration journal: {reason}")]
    UnrecognizedJournal { reason: String },

    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),

    #[error("encryption error: {reason}")]
    Encrypt { reason: String },

    #[error("decryption error: {reason}")]
    Decrypt { reason: String },

    #[error("key file error: {reason}")]
    KeyFile { reason: String },

    #[error("decode error: {0}")]
    Decode(String),
}

impl From<SqliteStorageError> for forge_storage::StorageError {
    fn from(e: SqliteStorageError) -> Self {
        match e {
            SqliteStorageError::Migration { migration, reason } => {
                Self::Migration { migration, reason }
            }
            SqliteStorageError::SchemaMismatch { expected, found } => {
                Self::SchemaMismatch { expected, found }
            }
            SqliteStorageError::PreBaselineSchema { found } => Self::PreBaselineSchema { found },
            SqliteStorageError::UnrecognizedJournal { reason } => Self::Migration {
                migration: crate::schema::migrations::JOURNAL_CHECK.to_owned(),
                reason,
            },
            SqliteStorageError::Sqlx(inner) => {
                let reason = inner.to_string();
                let violated = inner.as_database_error().is_some_and(|database| {
                    database.is_unique_violation() || database.is_foreign_key_violation()
                });
                if violated {
                    Self::ConstraintViolated { reason }
                } else {
                    Self::Connection { reason }
                }
            }
            SqliteStorageError::Encrypt { reason } => {
                tracing::warn!(%reason, "credential encryption failed");
                Self::Encryption
            }
            SqliteStorageError::Decrypt { reason } => {
                tracing::warn!(%reason, "credential decryption failed");
                Self::Decryption
            }
            SqliteStorageError::KeyFile { reason } => Self::CredentialsKeyFile { reason },
            SqliteStorageError::Decode(msg) => Self::Parse(msg),
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::StorageError;
    use sqlx::SqlitePool;
    use sqlx::sqlite::SqlitePoolOptions;

    use super::SqliteStorageError;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for statement in [
            "PRAGMA foreign_keys = ON",
            "CREATE TABLE parent (id INTEGER PRIMARY KEY, name TEXT UNIQUE)",
            "CREATE TABLE child (parent_id INTEGER NOT NULL REFERENCES parent (id))",
            "INSERT INTO parent (id, name) VALUES (1, 'taken')",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool
    }

    async fn failure_of(pool: &SqlitePool, statement: &'static str) -> StorageError {
        let error = sqlx::query(statement).execute(pool).await.unwrap_err();
        SqliteStorageError::Sqlx(error).into()
    }

    mod from_sqlx {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::unique("INSERT INTO parent (id, name) VALUES (2, 'taken')")]
        #[case::foreign_key("INSERT INTO child (parent_id) VALUES (99)")]
        #[tokio::test]
        async fn maps_constraint_violation_to_constraint_violated(#[case] statement: &'static str) {
            let error = failure_of(&pool().await, statement).await;

            assert!(
                matches!(error, StorageError::ConstraintViolated { .. }),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn maps_non_constraint_database_error_to_connection() {
            let error = failure_of(&pool().await, "SELECT * FROM no_such_table").await;

            assert!(
                matches!(error, StorageError::Connection { .. }),
                "{error:?}"
            );
        }

        #[test]
        fn maps_pool_timeout_to_connection() {
            let error: StorageError = SqliteStorageError::Sqlx(sqlx::Error::PoolTimedOut).into();

            assert!(
                matches!(error, StorageError::Connection { .. }),
                "{error:?}"
            );
        }
    }

    mod from_cipher {
        use rstest::rstest;

        use super::*;

        const CIPHER_REASON: &str = "aead::Error";

        fn encrypt() -> SqliteStorageError {
            SqliteStorageError::Encrypt {
                reason: CIPHER_REASON.to_owned(),
            }
        }

        fn decrypt() -> SqliteStorageError {
            SqliteStorageError::Decrypt {
                reason: CIPHER_REASON.to_owned(),
            }
        }

        #[test]
        fn maps_encrypt_to_encryption() {
            let error = StorageError::from(encrypt());

            assert!(matches!(error, StorageError::Encryption), "{error:?}");
        }

        #[test]
        fn maps_decrypt_to_decryption() {
            let error = StorageError::from(decrypt());

            assert!(matches!(error, StorageError::Decryption), "{error:?}");
        }

        #[rstest]
        #[case::encrypt(encrypt())]
        #[case::decrypt(decrypt())]
        fn drops_cipher_reason(#[case] failure: SqliteStorageError) {
            let error = StorageError::from(failure);

            assert!(!error.to_string().contains(CIPHER_REASON), "{error}");
        }
    }

    mod from_key_file {
        use super::*;

        #[test]
        fn keeps_reason() {
            let error = StorageError::from(SqliteStorageError::KeyFile {
                reason: "permission denied".to_owned(),
            });

            assert!(
                matches!(&error, StorageError::CredentialsKeyFile { reason } if reason == "permission denied"),
                "{error:?}"
            );
        }
    }
}
