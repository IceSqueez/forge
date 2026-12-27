mod support;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_donatello::{
    DONATELLO_POLL_INTERVAL_SECS, DonatelloProvider, MAX_POLL_INTERVAL, MIN_POLL_INTERVAL,
};
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDraft, SetupFailure, SetupStep, SetupSuccess,
};
use forge_storage::{CredentialId, CredentialsRepo, StorageError};
use forge_types::{MessageCode, MessageRef, VerbatimText};
use rstest::rstest;
use serde_json::json;
use support::{MemoryCredentials, ScriptedLimiter, TOKEN, creds_with_token};
use time::OffsetDateTime;
use tokio_stream::StreamExt as _;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NICKNAME: &str = "streamer";

fn code(name: &'static str) -> MessageCode {
    MessageCode::from_static("donatello", name)
}

fn setup_on(base_url: &str, creds: Arc<dyn CredentialsRepo>) -> Arc<DonatelloProvider> {
    Arc::new(support::provider_on(
        base_url,
        creds,
        ScriptedLimiter::open(),
    ))
}

fn empty_vault() -> Arc<dyn CredentialsRepo> {
    Arc::new(MemoryCredentials::default())
}

fn draft_with(token: &str) -> SetupDraft {
    SetupDraft {
        values: [(
            "token".to_owned(),
            QuickActionFieldValue::Text(token.to_owned()),
        )]
        .into(),
        target: None,
    }
}

async fn me_answering(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/me"))
        .and(header("X-Token", TOKEN))
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

async fn account_server() -> MockServer {
    me_answering(
        ResponseTemplate::new(reqwest::StatusCode::OK)
            .set_body_json(json!({ "nickname": NICKNAME })),
    )
    .await
}

fn named_line(name: &'static str) -> SetupStep {
    SetupStep::Succeeded(SetupSuccess {
        lines: vec![
            MessageRef::new(code(name))
                .with_arg("name", VerbatimText::new(NICKNAME))
                .into(),
        ],
        saved_target: None,
    })
}

fn failed(name: &'static str) -> SetupStep {
    SetupStep::Failed(SetupFailure::new(code(name)))
}

fn local_failure() -> SetupFailure {
    SetupFailure::new(code("setup_problem_local"))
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
    async fn reports_working_token_after_busy() {
        let server = account_server().await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(draft_with(TOKEN))
            .collect()
            .await;

        assert_eq!(
            steps,
            vec![SetupStep::Busy, named_line("setup_token_works_as")]
        );
    }

    #[tokio::test]
    async fn stores_nothing_for_working_token() {
        let server = account_server().await;
        let creds = Arc::new(MemoryCredentials::default());

        let _steps: Vec<SetupStep> = setup_on(&server.uri(), Arc::clone(&creds) as _)
            .probe(draft_with(TOKEN))
            .collect()
            .await;

        assert_eq!(creds.ids(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn reports_rejected_token_after_busy() {
        let server = me_answering(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)).await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .probe(draft_with(TOKEN))
            .collect()
            .await;

        assert_eq!(
            steps,
            vec![SetupStep::Busy, failed("setup_problem_rejected")]
        );
    }
}

mod commit {
    use super::*;

    #[tokio::test]
    async fn reports_saved_token_after_busy() {
        let server = account_server().await;

        let steps: Vec<SetupStep> = setup_on(&server.uri(), empty_vault())
            .commit(draft_with(TOKEN))
            .collect()
            .await;

        assert_eq!(
            steps,
            vec![SetupStep::Busy, named_line("setup_token_saved_as")]
        );
    }

    #[tokio::test]
    async fn reports_missing_token_when_field_is_blank() {
        let steps: Vec<SetupStep> = setup_on("http://127.0.0.1:9", empty_vault())
            .commit(SetupDraft::default())
            .collect()
            .await;

        assert_eq!(steps.last(), Some(&failed("setup_problem_missing")));
    }
}

mod stored {
    use super::*;

    #[rstest]
    #[case::token_saved(creds_with_token(TOKEN), vec!["token".to_owned()])]
    #[case::nothing_saved(Arc::default(), Vec::new())]
    #[tokio::test]
    async fn reports_token_presence(
        #[case] creds: Arc<MemoryCredentials>,
        #[case] expected: Vec<String>,
    ) {
        let stored = setup_on("http://127.0.0.1:9", creds)
            .stored()
            .await
            .unwrap();

        assert_eq!(
            stored.stored_secrets.into_iter().collect::<Vec<_>>(),
            expected
        );
    }

    #[tokio::test]
    async fn reports_adjusted_poll_interval_while_poller_is_idle() {
        let setup = setup_on("http://127.0.0.1:9", empty_vault());
        let adjusted = QuickActionFieldValue::Int(
            i64::try_from((MIN_POLL_INTERVAL + Duration::from_secs(1)).as_secs()).unwrap(),
        );
        setup
            .adjust(DONATELLO_POLL_INTERVAL_SECS.name(), adjusted.clone())
            .await
            .unwrap();

        let stored = setup.stored().await.unwrap();

        assert_eq!(
            stored.live_values.get(DONATELLO_POLL_INTERVAL_SECS.name()),
            Some(&adjusted)
        );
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
    async fn removes_saved_token() {
        let creds = creds_with_token(TOKEN);
        let setup = setup_on("http://127.0.0.1:9", Arc::clone(&creds) as _);

        setup.forget().await.unwrap();

        assert_eq!(creds.ids(), Vec::<String>::new());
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

    fn seconds(interval: Duration) -> i64 {
        interval.as_secs().cast_signed()
    }

    #[rstest]
    #[case::below_minimum(seconds(MIN_POLL_INTERVAL) - 1, seconds(MIN_POLL_INTERVAL))]
    #[case::negative(-5, seconds(MIN_POLL_INTERVAL))]
    #[case::above_maximum(seconds(MAX_POLL_INTERVAL) + 1, seconds(MAX_POLL_INTERVAL))]
    #[case::in_range(seconds(MIN_POLL_INTERVAL) + 1, seconds(MIN_POLL_INTERVAL) + 1)]
    #[tokio::test]
    async fn returns_poll_interval_in_effect(#[case] requested: i64, #[case] in_effect: i64) {
        let applied = setup_on("http://127.0.0.1:9", empty_vault())
            .adjust(
                DONATELLO_POLL_INTERVAL_SECS.name(),
                QuickActionFieldValue::Int(requested),
            )
            .await;

        assert_eq!(applied, Ok(QuickActionFieldValue::Int(in_effect)));
    }

    #[rstest]
    #[case::unknown_key("other", QuickActionFieldValue::Int(30))]
    #[case::non_integer_value(
        DONATELLO_POLL_INTERVAL_SECS.name(),
        QuickActionFieldValue::Text("30".to_owned())
    )]
    #[tokio::test]
    async fn rejects_unsupported_setting(#[case] key: &str, #[case] value: QuickActionFieldValue) {
        let applied = setup_on("http://127.0.0.1:9", empty_vault())
            .adjust(key, value)
            .await;

        assert_eq!(applied, Err(local_failure()));
    }
}
