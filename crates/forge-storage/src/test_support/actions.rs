#![expect(clippy::unwrap_used, reason = "test fixtures")]

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use forge_types::{Action, ActionId};
use time::OffsetDateTime;

use crate::{ActionExecution, ActionRepo, ActionTelemetry, StorageError};

#[derive(Default)]
pub struct MemoryActions {
    map: Mutex<HashMap<ActionId, Action>>,
    writes: AtomicUsize,
    fail_writes: bool,
    fail_get: AtomicBool,
    fail_list: AtomicBool,
}

impl MemoryActions {
    pub fn failing() -> Self {
        Self {
            fail_writes: true,
            ..Self::default()
        }
    }

    pub fn failing_get() -> Self {
        let repo = Self::default();
        repo.set_get_unreadable(true);
        repo
    }

    pub fn set_get_unreadable(&self, unreadable: bool) {
        self.fail_get.store(unreadable, Ordering::SeqCst);
    }

    pub fn set_list_unreadable(&self, unreadable: bool) {
        self.fail_list.store(unreadable, Ordering::SeqCst);
    }

    pub fn seed(&self, action: Action) {
        self.map.lock().unwrap().insert(action.id, action);
    }

    pub fn enabled_of(&self, id: ActionId) -> Option<bool> {
        self.map.lock().unwrap().get(&id).map(|a| a.enabled)
    }

    pub fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl ActionRepo for MemoryActions {
    async fn list(&self) -> Result<Vec<Action>, StorageError> {
        if self.fail_list.load(Ordering::SeqCst) {
            return Err(StorageError::Connection {
                reason: "forced list failure".to_owned(),
            });
        }
        Ok(self.map.lock().unwrap().values().cloned().collect())
    }
    async fn get(&self, id: ActionId) -> Result<Option<Action>, StorageError> {
        if self.fail_get.load(Ordering::SeqCst) {
            return Err(StorageError::Connection {
                reason: "forced get failure".to_owned(),
            });
        }
        Ok(self.map.lock().unwrap().get(&id).cloned())
    }
    async fn save(&self, action: &Action) -> Result<(), StorageError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail_writes {
            return Err(StorageError::Connection {
                reason: "forced write failure".to_owned(),
            });
        }
        self.map.lock().unwrap().insert(action.id, action.clone());
        Ok(())
    }
    async fn telemetry(&self, _id: ActionId) -> Result<ActionTelemetry, StorageError> {
        Ok(ActionTelemetry::default())
    }
    async fn prune_executions_before(
        &self,
        _cutoff: OffsetDateTime,
        _chunk_rows: u32,
    ) -> Result<u64, StorageError> {
        Ok(0)
    }

    async fn count(&self) -> Result<usize, StorageError> {
        Ok(ActionRepo::list(self).await?.len())
    }

    async fn ids_named(&self, name: &str) -> Result<Vec<ActionId>, StorageError> {
        Ok(ActionRepo::list(self)
            .await?
            .into_iter()
            .filter(|action| action.name == name)
            .map(|action| action.id)
            .collect())
    }

    async fn record_executions(&self, _executions: &[ActionExecution]) -> Result<(), StorageError> {
        Ok(())
    }

    async fn set_enabled(&self, id: ActionId, enabled: bool) -> Result<bool, StorageError> {
        let Some(mut action) = self.get(id).await? else {
            return Ok(false);
        };
        action.enabled = enabled;
        self.save(&action).await?;
        Ok(true)
    }

    async fn toggle_enabled(&self, id: ActionId) -> Result<Option<bool>, StorageError> {
        let Some(mut action) = self.get(id).await? else {
            return Ok(None);
        };
        action.enabled = !action.enabled;
        self.save(&action).await?;
        Ok(Some(action.enabled))
    }

    async fn duplicate(
        &self,
        _source_id: ActionId,
        _new_id: ActionId,
        _new_name: &str,
    ) -> Result<(), StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn archive_reporting_cancelled_runs(
        &self,
        _id: ActionId,
    ) -> Result<Option<u64>, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(&self, _id: ActionId) -> Result<bool, StorageError> {
        Err(StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(&self) -> Result<Vec<Action>, StorageError> {
        Ok(Vec::new())
    }
}
