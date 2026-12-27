#![expect(clippy::expect_used, reason = "test fixtures")]
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use forge_storage::{CredentialId, DataProvider, StorageError};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};
use sqlx::SqlitePool;

const NONCE: [u8; 12] = [7; 12];

struct Fixture {
    dir: tempfile::TempDir,
    url: String,
    key: [u8; 32],
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = format!("sqlite:{}", dir.path().join("test.db").display());
        let fixture = Self {
            dir,
            url,
            key: [0; 32],
        };
        drop(fixture.open().await);
        let hex = std::fs::read_to_string(fixture.dir.path().join("credentials-key"))
            .expect("read key file");
        let mut key = [0u8; 32];
        for (i, chunk) in hex.trim().as_bytes().chunks(2).enumerate() {
            let pair = std::str::from_utf8(chunk).expect("utf8");
            key[i] = u8::from_str_radix(pair, 16).expect("hex");
        }
        Self { key, ..fixture }
    }

    async fn open(&self) -> SqliteBackend {
        SqliteBackend::open(OpenConfig::app_data(
            &self.url,
            &forge_paths::AppPaths::at(self.dir.path().to_path_buf()),
        ))
        .await
        .expect("open backend")
    }

    async fn pool(&self) -> SqlitePool {
        SqlitePool::connect(&self.url).await.expect("connect")
    }

    async fn insert_raw(&self, id: &str, key: &[u8; 32], aad: &str, plaintext: &str) {
        let sealed = seal(key, aad, plaintext);
        let pool = self.pool().await;
        sqlx::query(
            "INSERT INTO credentials (id, encrypted, nonce, last_refresh) VALUES (?, ?, ?, 0)",
        )
        .bind(id)
        .bind(sealed)
        .bind(NONCE.to_vec())
        .execute(&pool)
        .await
        .expect("insert");
        pool.close().await;
    }

    async fn raw_row(&self, id: &str) -> (Vec<u8>, Vec<u8>) {
        let pool = self.pool().await;
        let row = sqlx::query_as("SELECT encrypted, nonce FROM credentials WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("row");
        pool.close().await;
        row
    }
}

fn seal(key: &[u8; 32], aad: &str, plaintext: &str) -> Vec<u8> {
    Aes256Gcm::new_from_slice(key)
        .expect("cipher")
        .encrypt(
            <&Nonce<_>>::try_from(NONCE.as_slice()).expect("nonce"),
            Payload {
                msg: plaintext.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .expect("encrypt")
}

mod when_opened_with_app_data {
    use super::*;

    const UNBOUND_ID: &str = "twitch:broadcaster";

    async fn fixture_with_unbound_row() -> Fixture {
        let fixture = Fixture::new().await;
        fixture
            .insert_raw(UNBOUND_ID, &fixture.key, "", "old-token")
            .await;
        fixture
    }

    #[tokio::test]
    async fn makes_unbound_row_readable() {
        let fixture = fixture_with_unbound_row().await;

        let backend = fixture.open().await;
        let loaded = backend
            .credentials_repo()
            .load(&CredentialId::new(UNBOUND_ID))
            .await
            .expect("load");

        assert_eq!(loaded.as_deref(), Some("old-token"));
    }

    #[tokio::test]
    async fn second_boot_keeps_resealed_row() {
        let fixture = fixture_with_unbound_row().await;
        drop(fixture.open().await);
        let after_first = fixture.raw_row(UNBOUND_ID).await;

        drop(fixture.open().await);

        assert_eq!(fixture.raw_row(UNBOUND_ID).await, after_first);
    }

    #[tokio::test]
    async fn draws_new_nonce() {
        let fixture = fixture_with_unbound_row().await;

        drop(fixture.open().await);

        let (_, nonce) = fixture.raw_row(UNBOUND_ID).await;
        assert_ne!(nonce, NONCE.to_vec());
    }

    #[tokio::test]
    async fn keeps_row_sealed_with_foreign_key() {
        let fixture = Fixture::new().await;
        fixture
            .insert_raw("kick:broadcaster", &[9; 32], "", "foreign")
            .await;
        let before = fixture.raw_row("kick:broadcaster").await;

        drop(fixture.open().await);

        assert_eq!(fixture.raw_row("kick:broadcaster").await, before);
    }

    #[tokio::test]
    async fn keeps_already_bound_row() {
        let fixture = Fixture::new().await;
        fixture
            .insert_raw("b:bound", &fixture.key, "b:bound", "bound")
            .await;
        let before = fixture.raw_row("b:bound").await;

        drop(fixture.open().await);

        assert_eq!(fixture.raw_row("b:bound").await, before);
    }

    #[tokio::test]
    async fn keeps_bound_copy_under_other_id_unreadable() {
        let fixture = Fixture::new().await;
        fixture
            .insert_raw("youtube:b", &fixture.key, "youtube:a", "secret")
            .await;
        let before = fixture.raw_row("youtube:b").await;

        let backend = fixture.open().await;
        let copied = backend
            .credentials_repo()
            .load(&CredentialId::new("youtube:b"))
            .await;
        drop(backend);

        assert_eq!(
            (
                matches!(copied, Err(StorageError::Decryption)),
                fixture.raw_row("youtube:b").await,
            ),
            (true, before)
        );
    }

    #[tokio::test]
    async fn continues_past_unusable_row() {
        let fixture = Fixture::new().await;
        fixture
            .insert_raw("a:foreign", &[9; 32], "", "foreign")
            .await;
        fixture
            .insert_raw("c:unbound", &fixture.key, "", "third")
            .await;
        fixture
            .insert_raw("d:unbound", &fixture.key, "", "fourth")
            .await;

        let backend = fixture.open().await;
        let repo = backend.credentials_repo();
        let third = repo
            .load(&CredentialId::new("c:unbound"))
            .await
            .expect("third");
        let fourth = repo
            .load(&CredentialId::new("d:unbound"))
            .await
            .expect("fourth");

        assert_eq!(
            (third.as_deref(), fourth.as_deref()),
            (Some("third"), Some("fourth"))
        );
    }
}
