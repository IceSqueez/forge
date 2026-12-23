use async_trait::async_trait;
use forge_types::{ActionId, ScriptContract, ScriptId};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::{ExecutionStatus, StorageError};

pub const SCRIPT_RUN_NAMED_KIND: &str = "script.run.named";
pub const SCRIPT_NAME_KEY: &str = "script_name";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptReferrer {
    pub action_id: ActionId,
    pub action_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptReferences {
    pub literal: Vec<ScriptReferrer>,
    pub templated: Vec<ScriptReferrer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptTelemetry {
    pub last_run: Option<OffsetDateTime>,
    pub runs_today: u64,
    pub avg_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptRecord {
    pub id: ScriptId,
    pub name: String,
    pub body: String,
    pub contract: ScriptContract,
    pub enabled: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_modified: OffsetDateTime,
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait ScriptRepo: Send + Sync {
    async fn get(&self, id: ScriptId) -> Result<Option<ScriptRecord>, StorageError>;
    async fn get_by_name(&self, name: &str) -> Result<Option<ScriptRecord>, StorageError>;
    async fn save(&self, record: ScriptRecord) -> Result<(), StorageError>;
    async fn delete(&self, id: ScriptId) -> Result<bool, StorageError>;
    async fn list(&self) -> Result<Vec<ScriptRecord>, StorageError>;
    async fn list_enabled(&self) -> Result<Vec<ScriptRecord>, StorageError>;
    async fn record_execution(
        &self,
        script_id: ScriptId,
        started_at: OffsetDateTime,
        duration_ms: u64,
        status: ExecutionStatus,
    ) -> Result<(), StorageError>;
    async fn telemetry(&self, id: ScriptId) -> Result<ScriptTelemetry, StorageError>;
    async fn prune_executions_before(
        &self,
        cutoff: OffsetDateTime,
        chunk_rows: u32,
    ) -> Result<u64, StorageError>;

    async fn rename_cascading(
        &self,
        id: ScriptId,
        new_name: &str,
    ) -> Result<ScriptReferences, StorageError>;
    async fn referrers(&self, name: &str) -> Result<ScriptReferences, StorageError>;
    async fn archive_script(&self, id: ScriptId) -> Result<bool, StorageError>;
    async fn restore_script(&self, id: ScriptId) -> Result<bool, StorageError>;
    async fn list_archived_scripts(&self) -> Result<Vec<ScriptRecord>, StorageError>;
}
