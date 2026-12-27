#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::DataProvider;
use forge_storage::{CredentialId, CredentialsKeyLoss, take_credentials_key_loss};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};

async fn open(url: &str, dir: &std::path::Path) -> SqliteBackend {
    SqliteBackend::open(OpenConfig::app_data(
        url,
        &forge_paths::AppPaths::at(dir.to_path_buf()),
    ))
    .await
    .expect("open backend")
}

struct DataDir {
    dir: tempfile::TempDir,
    url: String,
}

impl DataDir {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = format!("sqlite:{}", dir.path().join("test.db").display());
        Self { dir, url }
    }

    async fn open(&self) -> SqliteBackend {
        open(&self.url, self.dir.path()).await
    }

    async fn store(&self, ids: &[&str]) {
        let backend = self.open().await;
        for id in ids {
            backend
                .credentials_repo()
                .store(&CredentialId::new(*id), "secret")
                .await
                .expect("seed a credential");
        }
    }

    fn lose_key_file(&self) {
        std::fs::remove_file(self.dir.path().join("credentials-key"))
            .expect("drop the key file to simulate a lost key");
    }
}

async fn reported_loss(backend: &SqliteBackend) -> Option<CredentialsKeyLoss> {
    take_credentials_key_loss(backend.settings_repo().as_ref())
        .await
        .expect("take")
}

mod when_key_file_missing {
    use super::*;

    const LOGIN: &str = "twitch:broadcaster";

    #[tokio::test]
    async fn reports_stranded_rows() {
        let data = DataDir::new();
        data.store(&[LOGIN]).await;
        data.lose_key_file();

        let backend = data.open().await;

        assert_eq!(
            reported_loss(&backend).await,
            Some(CredentialsKeyLoss { stranded: 1 })
        );
    }

    #[tokio::test]
    async fn keeps_stranded_row() {
        let data = DataDir::new();
        data.store(&[LOGIN]).await;
        data.lose_key_file();

        let backend = data.open().await;

        let ids = backend
            .credentials_repo()
            .list_ids()
            .await
            .expect("list_ids");
        assert!(ids.contains(&CredentialId::new(LOGIN)));
    }
}

mod reports_no_loss {
    use super::*;

    #[tokio::test]
    async fn when_credentials_table_empty() {
        let data = DataDir::new();

        assert_eq!(reported_loss(&data.open().await).await, None);
    }

    #[tokio::test]
    async fn when_key_file_present() {
        let data = DataDir::new();
        data.store(&["twitch:broadcaster"]).await;

        assert_eq!(reported_loss(&data.open().await).await, None);
    }

    #[tokio::test]
    async fn when_only_server_issued_tokens_stranded() {
        let data = DataDir::new();
        data.store(&[
            forge_storage::SERVER_BEARER_CREDENTIAL_ID,
            forge_storage::SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
        ])
        .await;
        data.lose_key_file();

        assert_eq!(reported_loss(&data.open().await).await, None);
    }
}
