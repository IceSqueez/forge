mod support;

use std::sync::Arc;

use async_trait::async_trait;
use forge_monobank::MonobankProvider;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDraft, SetupFailure, SetupStep, StoredSetup,
};
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::MessageCode;
use rstest::rstest;
use support::{Bank, JAR, Limits, MemoryCredentials, OTHER_JAR, TOKEN, creds_with};
use time::OffsetDateTime;
use tokio_stream::StreamExt as _;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const UNKNOWN_TOKEN: &str = "uMono-unknown-token-0d9e1f";

fn code(name: &'static str) -> MessageCode {
    MessageCode::from_static("monobank", name)
}

fn failed(name: &'static str) -> SetupStep {
    SetupStep::Failed(SetupFailure::new(code(name)))
}

fn empty_vault() -> Arc<dyn CredentialsRepo> {
    Arc::new(MemoryCredentials::default())
}

fn setup_on(base_url: &str, creds: Arc<dyn CredentialsRepo>) -> Arc<MonobankProvider> {
    Arc::new(support::provider_on(
        base_url,
        creds,
        Limits::open().shared(),
    ))
}

fn draft(token: &str, target: Option<&str>) -> SetupDraft {
    SetupDraft {
        values: [(
            "token".to_owned(),
            QuickActionFieldValue::Text(token.to_owned()),
        )]
        .into(),
        target: target.map(str::to_owned),
    }
}

async fn bank_server(jars: &[&str]) -> MockServer {
    let server = MockServer::start().await;
    support::mount(&server, &Bank::new(jars)).await;
    server
}

async fn mute_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
        .expect(0)
        .mount(&server)
        .await;
    server
}

fn target_ids(step: Option<&SetupStep>) -> Option<Vec<String>> {
    match step {
        Some(SetupStep::ChooseTarget { targets }) => {
            Some(targets.iter().map(|target| target.id.clone()).collect())
        }
        _ => None,
    }
}

fn saved_target(step: Option<&SetupStep>) -> Option<String> {
    match step {
        Some(SetupStep::Succeeded(success)) => success.saved_target.clone(),
        _ => None,
    }
}

struct UnreadableVault;

#[async_trait]
impl CredentialsRepo for UnreadableVault {
    async fn store(&self, _id: &CredentialId, _bundle: &str) -> Result<(), StorageError> {
        Err(StorageError::Decryption)
    }

    async fn load(&self, _id: &CredentialId) -> Result<Option<String>, StorageError> {
        Err(StorageError::Decryption)
    }

    async fn delete(&self, _id: &CredentialId) -> Result<bool, StorageError> {
        Err(StorageError::Decryption)
    }

    async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
        Err(StorageError::Decryption)
    }

    async fn last_refresh(
        &self,
        _id: &CredentialId,
    ) -> Result<Option<OffsetDateTime>, StorageError> {
        Err(StorageError::Decryption)
    }

    async fn mark_refreshed(&self, _id: &CredentialId) -> Result<(), StorageError> {
        Err(StorageError::Decryption)
    }
}

mod probe {
    use super::*;

    #[tokio::test]
    async fn announces_busy_first() {
        let server = bank_server(&[JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(draft(TOKEN, None))
            .collect()
            .await;

        assert_eq!(steps.first(), Some(&SetupStep::Busy));
    }

    #[tokio::test]
    async fn offers_jars_of_pasted_token() {
        let server = bank_server(&[JAR, OTHER_JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(draft(TOKEN, None))
            .collect()
            .await;

        assert_eq!(
            target_ids(steps.last()),
            Some(vec![JAR.to_owned(), OTHER_JAR.to_owned()])
        );
    }

    #[tokio::test]
    async fn offers_jars_of_saved_token_when_field_is_blank() {
        let server = bank_server(&[JAR, OTHER_JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), creds_with(TOKEN, Some(JAR)))
            .probe(draft("  ", None))
            .collect()
            .await;

        assert_eq!(
            target_ids(steps.last()),
            Some(vec![JAR.to_owned(), OTHER_JAR.to_owned()])
        );
    }

    #[tokio::test]
    async fn reports_missing_token_when_field_is_blank_and_nothing_is_saved() {
        let server = mute_server().await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(SetupDraft::default())
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_missing")));
    }

    #[tokio::test]
    async fn reports_rejected_token() {
        let server = bank_server(&[JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(draft(UNKNOWN_TOKEN, None))
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_rejected")));
    }

    #[tokio::test]
    async fn stores_nothing_for_pasted_token() {
        let server = bank_server(&[JAR]).await;
        let creds = Arc::new(MemoryCredentials::default());

        let _steps: Vec<SetupStep> = setup_on(&server.uri(), Arc::clone(&creds) as _)
            .probe(draft(TOKEN, None))
            .collect()
            .await;

        assert_eq!(creds.ids(), Vec::<String>::new());
    }
}

mod commit {
    use super::*;

    #[tokio::test]
    async fn saves_picked_jar_of_pasted_token() {
        let server = bank_server(&[JAR, OTHER_JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .commit(draft(TOKEN, Some(OTHER_JAR)))
            .collect()
            .await;

        assert_eq!(saved_target(steps.last()).as_deref(), Some(OTHER_JAR));
    }

    #[tokio::test]
    async fn switches_jar_of_saved_token_when_field_is_blank() {
        let server = bank_server(&[JAR, OTHER_JAR]).await;
        let creds = creds_with(TOKEN, Some(JAR));

        let steps: Vec<SetupStep> = setup_on(&server.uri(), Arc::clone(&creds) as _)
            .commit(draft("", Some(OTHER_JAR)))
            .collect()
            .await;

        assert_eq!(saved_target(steps.last()).as_deref(), Some(OTHER_JAR));
    }

    #[tokio::test]
    async fn reports_no_jar_without_picked_target() {
        let server = mute_server().await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .commit(draft(TOKEN, None))
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_no_jar")));
    }

    #[rstest]
    #[case::parent_path("../client-info")]
    #[case::nested_path("a/b")]
    #[case::inner_space("a b")]
    #[case::empty("")]
    #[tokio::test]
    async fn refuses_unsafe_target_without_request(#[case] target: &str) {
        let server = mute_server().await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .commit(draft(TOKEN, Some(target)))
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_no_jar")));
    }

    #[tokio::test]
    async fn reports_jar_not_found_for_jar_of_another_account() {
        let server = bank_server(&[JAR]).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .commit(draft(TOKEN, Some(OTHER_JAR)))
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_jar_not_found")));
    }
}

mod stored {
    use super::*;

    #[tokio::test]
    async fn reports_saved_token_and_jar() {
        let stored = setup_on("http://127.0.0.1:9", creds_with(TOKEN, Some(JAR)))
            .stored()
            .await;

        assert_eq!(
            stored,
            Ok(StoredSetup {
                stored_secrets: ["token".to_owned()].into(),
                target: Some(JAR.to_owned()),
                ..StoredSetup::default()
            })
        );
    }

    #[tokio::test]
    async fn reports_nothing_when_nothing_is_saved() {
        let stored = setup_on("http://127.0.0.1:9", empty_vault()).stored().await;

        assert_eq!(stored, Ok(StoredSetup::default()));
    }

    #[tokio::test]
    async fn reports_no_target_when_saved_jar_cannot_be_read() {
        let creds = creds_with(TOKEN, Some(JAR));
        creds.refuse_next_read();

        let stored = setup_on("http://127.0.0.1:9", creds)
            .stored()
            .await
            .unwrap();

        assert_eq!(stored.target, None);
    }

    #[tokio::test]
    async fn fails_with_storage_problem_when_vault_cannot_be_read() {
        let stored = setup_on("http://127.0.0.1:9", Arc::new(UnreadableVault))
            .stored()
            .await;

        assert_eq!(
            stored,
            Err(SetupFailure::new(code("setup_problem_storage")))
        );
    }
}

mod forget {
    use super::*;

    #[tokio::test]
    async fn removes_saved_token_and_jar() {
        let setup = setup_on("http://127.0.0.1:9", creds_with(TOKEN, Some(JAR)));

        setup.forget().await.unwrap();

        assert_eq!(setup.stored().await, Ok(StoredSetup::default()));
    }

    #[tokio::test]
    async fn fails_with_storage_problem_when_vault_refuses() {
        let forgotten = setup_on("http://127.0.0.1:9", Arc::new(UnreadableVault))
            .forget()
            .await;

        assert_eq!(
            forgotten,
            Err(SetupFailure::new(code("setup_problem_storage")))
        );
    }
}

mod adjust {
    use super::*;

    #[tokio::test]
    async fn rejects_any_setting() {
        let applied = setup_on("http://127.0.0.1:9", empty_vault())
            .adjust("poll", QuickActionFieldValue::Int(30))
            .await;

        assert_eq!(applied, Err(SetupFailure::new(code("setup_problem_local"))));
    }
}
