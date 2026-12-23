use std::str::FromStr;
use std::time::Duration;

use sqlx::pool::PoolConnection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Sqlite, SqlitePool};

use crate::error::SqliteStorageError;

pub(crate) const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const JOURNAL_SIZE_LIMIT_BYTES: &str = "67108864";
const SHUTDOWN_CHECKPOINT_WAIT: Duration = Duration::from_millis(8);
const WRITER_CONNECTIONS: u32 = 1;
#[cfg(feature = "test-support")]
const SHARED_POOL_CONNECTIONS: u32 = 4;
const MIN_READER_CONNECTIONS: u32 = 2;
const MAX_READER_CONNECTIONS: u32 = 8;

#[derive(Clone, Debug)]
pub struct SqlitePools {
    reader: SqlitePool,
    writer: SqlitePool,
    checkpointer: SqlitePool,
    busy_timeout: Duration,
}

impl SqlitePools {
    pub fn reader(&self) -> &SqlitePool {
        &self.reader
    }

    pub fn writer(&self) -> &SqlitePool {
        &self.writer
    }

    pub(crate) fn busy_timeout(&self) -> Duration {
        self.busy_timeout
    }

    pub(crate) fn checkpointer(&self) -> &SqlitePool {
        &self.checkpointer
    }

    pub(crate) fn snapshot_source(&self) -> &SqlitePool {
        &self.checkpointer
    }

    pub async fn close(&self) {
        self.checkpointer.close().await;
        self.reader.close().await;
        self.truncate_wal().await;
        self.writer.close().await;
    }
}

pub(crate) async fn set_busy_timeout(
    conn: &mut PoolConnection<Sqlite>,
    timeout: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA busy_timeout = {}",
        timeout.as_millis()
    )))
    .execute(&mut **conn)
    .await
    .map(|_| ())
}

impl SqlitePools {
    async fn truncate_wal(&self) {
        let Ok(mut conn) = self.writer.acquire().await else {
            return;
        };
        if set_busy_timeout(&mut conn, SHUTDOWN_CHECKPOINT_WAIT)
            .await
            .is_err()
        {
            return;
        }
        match sqlx::query_as::<_, (i64, i64, i64)>("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(&mut *conn)
            .await
        {
            Ok((0, _, _)) => {}
            Ok(_) => tracing::warn!("shutdown WAL truncate was outlasted by readers"),
            Err(e) => tracing::warn!(error = %e, "shutdown WAL truncate failed"),
        }
        if let Err(e) = conn.close().await {
            tracing::warn!(error = %e, "shutdown writer close failed");
        }
    }
}

#[cfg(test)]
pub(crate) fn pools_sharing(pool: SqlitePool) -> SqlitePools {
    SqlitePools {
        reader: pool.clone(),
        checkpointer: pool.clone(),
        writer: pool,
        busy_timeout: DEFAULT_BUSY_TIMEOUT,
    }
}

fn options(url: &str, busy_timeout: Duration) -> Result<SqliteConnectOptions, SqliteStorageError> {
    Ok(SqliteConnectOptions::from_str(url)
        .map_err(SqliteStorageError::Sqlx)?
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(busy_timeout)
        .pragma("journal_size_limit", JOURNAL_SIZE_LIMIT_BYTES)
        .foreign_keys(true)
        .create_if_missing(true))
}

#[cfg(feature = "test-support")]
pub async fn connect(url: &str) -> Result<SqlitePool, SqliteStorageError> {
    SqlitePoolOptions::new()
        .max_connections(SHARED_POOL_CONNECTIONS)
        .connect_with(options(url, DEFAULT_BUSY_TIMEOUT)?)
        .await
        .map_err(SqliteStorageError::Sqlx)
}

pub async fn connect_pools(url: &str) -> Result<SqlitePools, SqliteStorageError> {
    connect_pools_with_busy_timeout(url, DEFAULT_BUSY_TIMEOUT).await
}

pub async fn connect_pools_with_busy_timeout(
    url: &str,
    busy_timeout: Duration,
) -> Result<SqlitePools, SqliteStorageError> {
    let opts = options(url, busy_timeout)?;
    let writer = SqlitePoolOptions::new()
        .max_connections(WRITER_CONNECTIONS)
        .connect_with(opts.clone().pragma("wal_autocheckpoint", "0"))
        .await
        .map_err(SqliteStorageError::Sqlx)?;

    let checkpointer = match SqlitePoolOptions::new()
        .max_connections(WRITER_CONNECTIONS)
        .connect_with(opts.clone())
        .await
    {
        Ok(checkpointer) => checkpointer,
        Err(error) => {
            writer.close().await;
            return Err(SqliteStorageError::Sqlx(error));
        }
    };

    let reader = match SqlitePoolOptions::new()
        .max_connections(reader_connections())
        .connect_with(opts.pragma("query_only", "ON"))
        .await
    {
        Ok(reader) => reader,
        Err(error) => {
            checkpointer.close().await;
            writer.close().await;
            return Err(SqliteStorageError::Sqlx(error));
        }
    };

    Ok(SqlitePools {
        reader,
        writer,
        checkpointer,
        busy_timeout,
    })
}

fn reader_connections() -> u32 {
    std::thread::available_parallelism()
        .map_or(MIN_READER_CONNECTIONS, |cores| {
            u32::try_from(cores.get()).unwrap_or(MAX_READER_CONNECTIONS)
        })
        .clamp(MIN_READER_CONNECTIONS, MAX_READER_CONNECTIONS)
}
