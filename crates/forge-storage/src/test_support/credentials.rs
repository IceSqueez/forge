use forge_types::RecoverMutex;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use time::OffsetDateTime;

use crate::{CredentialId, CredentialsRepo, StorageError};

#[derive(Default)]
pub struct MemoryCredentials {
    rows: Mutex<BTreeMap<String, StoredBundle>>,
    writes: Mutex<Vec<(String, String)>>,
    refuse_every_write: AtomicBool,
    refused_value: Mutex<Option<String>>,
    refused_reads: AtomicU32,
}

pub const REFUSED_WRITE_REASON: &str = "credential write refused";

struct StoredBundle {
    plaintext: String,
    refreshed_at: OffsetDateTime,
}

impl MemoryCredentials {
    pub fn holding(id: &str, plaintext: &str) -> Self {
        let credentials = Self::default();
        credentials.put(id, plaintext);
        credentials
    }

    pub fn put(&self, id: &str, plaintext: &str) {
        self.rows().insert(
            id.to_owned(),
            StoredBundle {
                plaintext: plaintext.to_owned(),
                refreshed_at: OffsetDateTime::now_utc(),
            },
        );
    }

    pub fn stored(&self, id: &str) -> Option<String> {
        self.rows().get(id).map(|row| row.plaintext.clone())
    }

    pub fn ids(&self) -> Vec<String> {
        self.rows().keys().cloned().collect()
    }

    pub fn writes_to(&self, id: &str) -> Vec<String> {
        self.writes
            .lock_recover()
            .iter()
            .filter(|(written, _)| written == id)
            .map(|(_, value)| value.clone())
            .collect()
    }

    pub fn refuse_every_write(&self, refuse: bool) {
        self.refuse_every_write.store(refuse, Ordering::SeqCst);
    }

    pub fn refuse_writes_of(&self, value: &str) {
        *self.refused_value.lock_recover() = Some(value.to_owned());
    }

    pub fn refuse_next_read(&self) {
        self.refused_reads.fetch_add(1, Ordering::SeqCst);
    }

    fn refuses_write_of(&self, value: &str) -> bool {
        self.refuse_every_write.load(Ordering::SeqCst)
            || self.refused_value.lock_recover().as_deref() == Some(value)
    }

    fn take_refused_read(&self) -> bool {
        self.refused_reads
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }

    fn rows(&self) -> MutexGuard<'_, BTreeMap<String, StoredBundle>> {
        self.rows.lock_recover()
    }
}

#[async_trait]
impl CredentialsRepo for MemoryCredentials {
    async fn store(&self, id: &CredentialId, plaintext_bundle: &str) -> Result<(), StorageError> {
        if self.refuses_write_of(plaintext_bundle) {
            return Err(StorageError::Connection {
                reason: REFUSED_WRITE_REASON.to_owned(),
            });
        }
        self.put(id.as_str(), plaintext_bundle);
        self.writes
            .lock_recover()
            .push((id.as_str().to_owned(), plaintext_bundle.to_owned()));
        Ok(())
    }

    async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
        if self.take_refused_read() {
            return Err(StorageError::Decryption);
        }
        Ok(self.stored(id.as_str()))
    }

    async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
        Ok(self.rows().remove(id.as_str()).is_some())
    }

    async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
        Ok(self.ids().into_iter().map(CredentialId::new).collect())
    }

    async fn last_refresh(
        &self,
        id: &CredentialId,
    ) -> Result<Option<OffsetDateTime>, StorageError> {
        Ok(self.rows().get(id.as_str()).map(|row| row.refreshed_at))
    }

    async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
        let mut rows = self.rows();
        let row = rows
            .get_mut(id.as_str())
            .ok_or_else(|| StorageError::NotFound {
                key: id.as_str().to_owned(),
            })?;
        row.refreshed_at = OffsetDateTime::now_utc();
        Ok(())
    }
}
