#![expect(clippy::expect_used, reason = "test fixtures")]
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use forge_storage::{CredentialId, CredentialsRepo, DataProvider, StorageError};
use forge_storage_sqlite::{OpenConfig, SqliteBackend, SqliteCredentialsRepo};
use sqlx::SqlitePool;

use crate::common;

const TEST_KEY: [u8; 32] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20,
];

const WRONG_KEY: [u8; 32] = [
    0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef,
    0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef, 0xde, 0xad, 0xbe, 0xef,
];

#[tokio::test]
async fn load_fails_with_decryption_under_wrong_key() {
    let pools = common::migrated_pools().await;

    let writer = SqliteCredentialsRepo::new(pools.clone(), TEST_KEY);
    let id = CredentialId::new("twitch:bot");
    writer.store(&id, "secret_token").await.expect("store");

    let reader = SqliteCredentialsRepo::new(pools.clone(), WRONG_KEY);
    let result = reader.load(&id).await;
    assert!(
        matches!(result, Err(StorageError::Decryption)),
        "expected StorageError::Decryption, got {result:?}"
    );
}

#[tokio::test]
async fn mark_refreshed_advances_last_refresh() {
    let pools = common::migrated_pools().await;
    let repo = SqliteCredentialsRepo::new(pools.clone(), TEST_KEY);
    let id = CredentialId::new("twitch:broadcaster");
    repo.store(&id, "token").await.expect("store");
    sqlx::query("UPDATE credentials SET last_refresh = 1 WHERE id = ?")
        .bind(id.as_str())
        .execute(pools.writer())
        .await
        .expect("backdate the stamp");
    let before = repo.last_refresh(&id).await.expect("last_refresh before");

    repo.mark_refreshed(&id).await.expect("mark_refreshed");

    let after = repo.last_refresh(&id).await.expect("last_refresh after");
    assert!(after > before, "{before:?} -> {after:?}");
}

const LEGACY_NONCE: [u8; 12] = [0x07; 12];
const BROADCASTER: &str = "twitch:broadcaster";
const BOT: &str = "twitch:bot";

fn legacy_sealed(key: &[u8; 32], plaintext: &str) -> Vec<u8> {
    Aes256Gcm::new_from_slice(key)
        .expect("a 32-byte key")
        .encrypt(
            &Nonce::try_from(LEGACY_NONCE.as_slice()).expect("a 12-byte nonce"),
            plaintext.as_bytes(),
        )
        .expect("the legacy sealing")
}

async fn seed_legacy(pool: &SqlitePool, id: &str, key: &[u8; 32], plaintext: &str) {
    sqlx::query("INSERT INTO credentials (id, encrypted, nonce, last_refresh) VALUES (?, ?, ?, 0)")
        .bind(id)
        .bind(legacy_sealed(key, plaintext))
        .bind(LEGACY_NONCE.as_slice())
        .execute(pool)
        .await
        .expect("a legacy row");
}

struct Disk {
    dir: tempfile::TempDir,
    url: String,
}

impl Disk {
    async fn with_empty_schema() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = format!("sqlite:{}", dir.path().join("test.db").display());
        let disk = Self { dir, url };
        disk.boot(TEST_KEY).await.shutdown().await;
        disk
    }

    async fn boot(&self, key: [u8; 32]) -> SqliteBackend {
        SqliteBackend::open(OpenConfig::fixed_key(
            &self.url,
            key,
            self.dir.path().join("media"),
        ))
        .await
        .expect("the backend opens")
    }

    async fn side(&self) -> SqlitePool {
        SqlitePool::connect(&self.url).await.expect("a side pool")
    }
}

#[tokio::test]
async fn load_fails_with_decryption_for_row_copied_under_other_id() {
    let pools = common::migrated_pools().await;
    let repo = SqliteCredentialsRepo::new(pools.clone(), TEST_KEY);
    repo.store(&CredentialId::new(BROADCASTER), "broadcaster_token")
        .await
        .expect("store");
    sqlx::query(
        "INSERT INTO credentials (id, encrypted, nonce, last_refresh)
         SELECT ?, encrypted, nonce, last_refresh FROM credentials WHERE id = ?",
    )
    .bind(BOT)
    .bind(BROADCASTER)
    .execute(pools.writer())
    .await
    .expect("the row is copied under the other id");

    let result = repo.load(&CredentialId::new(BOT)).await;

    assert!(
        matches!(result, Err(StorageError::Decryption)),
        "expected StorageError::Decryption, got {result:?}"
    );
}

#[tokio::test]
async fn load_fails_unrecoverably_for_unbound_row_when_opened_with_fixed_key() {
    let disk = Disk::with_empty_schema().await;
    let side = disk.side().await;
    seed_legacy(&side, BOT, &TEST_KEY, "legacy_token").await;

    let backend = disk.boot(TEST_KEY).await;
    let result = backend
        .credentials_repo()
        .load(&CredentialId::new(BOT))
        .await;

    assert!(
        matches!(&result, Err(e) if e.stored_secret_unrecoverable()),
        "{result:?}"
    );
}

#[tokio::test]
async fn store_replaces_unreadable_legacy_row() {
    let pools = common::migrated_pools().await;
    seed_legacy(pools.writer(), BOT, &TEST_KEY, "legacy_token").await;
    let repo = SqliteCredentialsRepo::new(pools.clone(), TEST_KEY);
    let id = CredentialId::new(BOT);

    repo.store(&id, "fresh_token").await.expect("store");

    assert_eq!(
        repo.load(&id).await.expect("load").as_deref(),
        Some("fresh_token")
    );
}
