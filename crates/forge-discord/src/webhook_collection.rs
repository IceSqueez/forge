use std::collections::BTreeMap;

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinCollections, CollectionFailure, CollectionField, CollectionFieldAccess, CollectionId,
    CollectionItem, CollectionItemAccess, CollectionItemId, CollectionMetadata,
    CollectionOperation, CollectionOperationScope, CollectionOutcome, CollectionRevisions,
    CollectionSubject, CollectionTexts, OptionListId, QuickActionField, QuickActionFieldValue,
    SecretReveal, SectionIcon, SetupActionText, SetupSecret,
};
use forge_types::{MessageRef, NamesLanguage, UserText, VerbatimText};

use crate::client::DiscordClient;
use crate::error::{DiscordError, ValidationFault};
use crate::mention::MentionPolicy;
use crate::vocabulary::collection_keys::{
    NAME_FIELD, TEST_OPERATION, URL_FIELD, WEBHOOKS_COLLECTION,
};
use crate::vocabulary::picker_keys::WEBHOOK_NAMES;
use crate::vocabulary::{labels, messages};

const NAME_PLACEHOLDER: &str = "go-live";
const URL_PLACEHOLDER: &str = "https://discord.com/api/webhooks/...";

fn webhooks_metadata() -> CollectionMetadata {
    CollectionMetadata {
        id: CollectionId::new(WEBHOOKS_COLLECTION),
        label: labels::CHANNEL_BINDINGS.into(),
        icon: SectionIcon::new("webhook"),
        capacity: None,
        fields: vec![
            CollectionField {
                field: QuickActionField::text(NAME_FIELD, labels::NAME)
                    .with_placeholder(VerbatimText::new(NAME_PLACEHOLDER))
                    .required(),
                max_chars: None,
                secret: None,
                access: CollectionFieldAccess::FixedAfterCreate {
                    reason: labels::NAME_LOCKED.into(),
                },
            },
            CollectionField {
                field: QuickActionField::text(URL_FIELD, labels::WEBHOOK_URL)
                    .with_placeholder(VerbatimText::new(URL_PLACEHOLDER))
                    .with_hint(labels::WEBHOOK_URL_HINT)
                    .required(),
                max_chars: None,
                secret: Some(SetupSecret {
                    reveal: SecretReveal::StoredValue,
                    blank_keeps_stored: false,
                }),
                access: CollectionFieldAccess::Editable,
            },
        ],
        toggles: Vec::new(),
        operations: vec![CollectionOperation {
            key: TEST_OPERATION.to_owned(),
            label: SetupActionText {
                idle: labels::TEST_POST.into(),
                busy: labels::TEST_POSTING.into(),
            },
            scope: CollectionOperationScope::SavedAndDraft,
        }],
        texts: Some(CollectionTexts {
            add: labels::BIND_CHANNEL.into(),
            create_title: labels::BIND_CHANNEL.into(),
            edit_title: labels::EDIT_BINDING.into(),
            form_note: labels::WEBHOOK_STORAGE_NOTE.into(),
            empty: labels::BINDINGS_EMPTY.into(),
            delete_title: labels::DELETE_WEBHOOK_TITLE.into(),
            delete_body: labels::DELETE_WEBHOOK_BODY.into(),
        }),
        item_choices: Some(OptionListId::new(WEBHOOK_NAMES)),
    }
}

fn text_value<'a>(values: &'a BTreeMap<String, QuickActionFieldValue>, key: &str) -> &'a str {
    match values.get(key) {
        Some(QuickActionFieldValue::Text(text)) => text.trim(),
        _ => "",
    }
}

fn webhook_item(name: &str, url: &str) -> CollectionItem {
    CollectionItem {
        id: CollectionItemId::new(name),
        title: name.to_owned(),
        values: BTreeMap::from([
            (
                NAME_FIELD.to_owned(),
                QuickActionFieldValue::Text(name.to_owned()),
            ),
            (
                URL_FIELD.to_owned(),
                QuickActionFieldValue::Text(url.to_owned()),
            ),
        ]),
        toggles: BTreeMap::new(),
        access: CollectionItemAccess::Manageable,
    }
}

fn rejected(field: Option<&str>, message: MessageRef) -> CollectionFailure {
    CollectionFailure::InvalidInput {
        field: field.map(str::to_owned),
        message,
    }
}

fn collection_failure(error: &DiscordError) -> CollectionFailure {
    let field = match error {
        DiscordError::RateLimited { .. } => return CollectionFailure::RateLimited,
        DiscordError::Connect(_) => return CollectionFailure::Transport,
        DiscordError::Validation(
            ValidationFault::WebhookNameEmpty | ValidationFault::WebhookNameTaken { .. },
        ) => Some(NAME_FIELD),
        DiscordError::Validation(ValidationFault::NotWebhookEndpoint) => Some(URL_FIELD),
        _ => None,
    };
    rejected(field, error.user_message())
}

fn webhooks_only(collection: &CollectionId) -> CollectionOutcome<()> {
    if collection.as_str() == WEBHOOKS_COLLECTION {
        Ok(())
    } else {
        Err(rejected(None, messages::unknown_collection()))
    }
}

impl DiscordClient {
    async fn run_test(
        &self,
        subject: CollectionSubject,
        language: NamesLanguage,
    ) -> Result<String, DiscordError> {
        let content = messages::test_post_content(language);
        match subject {
            CollectionSubject::Saved(item) => {
                self.post_text(item.as_str(), &content, MentionPolicy::default())
                    .await
            }
            CollectionSubject::Draft { editing, values } => {
                let name = editing
                    .as_ref()
                    .map_or_else(|| text_value(&values, NAME_FIELD), CollectionItemId::as_str);
                self.post_test(name, text_value(&values, URL_FIELD), &content)
                    .await
            }
        }
    }
}

#[async_trait]
impl BuiltinCollections for DiscordClient {
    fn collections(&self) -> Vec<CollectionMetadata> {
        vec![webhooks_metadata()]
    }

    fn revisions(&self) -> CollectionRevisions {
        self.status_signal().subscribe()
    }

    async fn list(&self, collection: &CollectionId) -> CollectionOutcome<Vec<CollectionItem>> {
        webhooks_only(collection)?;
        let names = self
            .list_webhooks()
            .await
            .map_err(|error| collection_failure(&error))?;
        let mut items = Vec::with_capacity(names.len());
        for name in &names {
            match self.load_webhook(name).await {
                Ok(stored) => items.push(webhook_item(name, stored.url.expose())),
                Err(DiscordError::WebhookNotFound { .. }) => {}
                Err(error) => {
                    tracing::warn!(
                        webhook = %name,
                        reason = error.reason_token(),
                        "stored discord webhook is unreadable"
                    );
                    items.push(webhook_item(name, ""));
                }
            }
        }
        Ok(items)
    }

    async fn create(
        &self,
        collection: &CollectionId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        webhooks_only(collection)?;
        let name = text_value(values, NAME_FIELD);
        let url = text_value(values, URL_FIELD);
        self.create_webhook(name, url)
            .await
            .map_err(|error| collection_failure(&error))?;
        Ok(webhook_item(name, url))
    }

    async fn update(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        webhooks_only(collection)?;
        let url = text_value(values, URL_FIELD);
        self.save_webhook(item.as_str(), url)
            .await
            .map_err(|error| collection_failure(&error))?;
        Ok(webhook_item(item.as_str(), url))
    }

    async fn delete(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
    ) -> CollectionOutcome<()> {
        webhooks_only(collection)?;
        self.delete_webhook(item.as_str())
            .await
            .map(|_| ())
            .map_err(|error| collection_failure(&error))
    }

    async fn set_toggle(
        &self,
        collection: &CollectionId,
        _: &CollectionItemId,
        toggle: &str,
        _: bool,
    ) -> CollectionOutcome<CollectionItem> {
        webhooks_only(collection)?;
        Err(rejected(Some(toggle), messages::unknown_toggle()))
    }

    async fn run_operation(
        &self,
        collection: &CollectionId,
        operation: &str,
        subject: CollectionSubject,
        language: NamesLanguage,
    ) -> CollectionOutcome<UserText> {
        webhooks_only(collection)?;
        if operation != TEST_OPERATION {
            return Err(CollectionFailure::Unsupported);
        }
        self.run_test(subject, language)
            .await
            .map_err(|error| collection_failure(&error))?;
        Ok(messages::test_posted().into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_events::test_support::CapturingPublisher;
    use forge_storage::test_support::MemoryCredentials;
    use rstest::rstest;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer};

    use super::*;
    use crate::client::tests::{
        OVER_CAP_HINT_SECS, client_at, hook_path, hook_url, make_429_response,
        make_standard_response, refused_api_base, store_hook,
    };

    const SAVED: &str = "alerts";
    const STALE_URL: &str = "https://discord.com/api/webhooks/1/stale-token";

    fn webhooks() -> CollectionId {
        CollectionId::new(WEBHOOKS_COLLECTION)
    }

    fn saved() -> CollectionItemId {
        CollectionItemId::new(SAVED)
    }

    fn form(name: &str, url: &str) -> BTreeMap<String, QuickActionFieldValue> {
        BTreeMap::from([
            (
                NAME_FIELD.to_owned(),
                QuickActionFieldValue::Text(name.to_owned()),
            ),
            (
                URL_FIELD.to_owned(),
                QuickActionFieldValue::Text(url.to_owned()),
            ),
        ])
    }

    fn url_of(item: &CollectionItem) -> &str {
        match item.values.get(URL_FIELD) {
            Some(QuickActionFieldValue::Text(url)) => url,
            other => panic!("url value missing: {other:?}"),
        }
    }

    fn rejected_field(failure: &CollectionFailure) -> Option<&str> {
        match failure {
            CollectionFailure::InvalidInput { field, .. } => field.as_deref(),
            other => panic!("expected invalid input, got {other:?}"),
        }
    }

    fn offline(creds: &Arc<MemoryCredentials>) -> Arc<DiscordClient> {
        DiscordClient::new_for_test(creds.clone())
    }

    fn with_saved_hook(url: &str) -> Arc<MemoryCredentials> {
        let creds = Arc::new(MemoryCredentials::default());
        store_hook(&creds, SAVED, url);
        creds
    }

    struct Wire {
        server: MockServer,
        publisher: Arc<CapturingPublisher>,
        client: Arc<DiscordClient>,
    }

    async fn wire(creds: &Arc<MemoryCredentials>) -> Wire {
        let server = MockServer::start().await;
        let publisher = CapturingPublisher::shared();
        let client = client_at(&server.uri(), &publisher, creds);
        Wire {
            server,
            publisher,
            client,
        }
    }

    impl Wire {
        async fn accepts_posts(&self) {
            Mock::given(method("POST"))
                .and(path(hook_path()))
                .respond_with(make_standard_response("m1"))
                .mount(&self.server)
                .await;
        }

        fn posted_webhook_name(&self) -> String {
            let posted = self
                .publisher
                .find_kind("discord.webhook.posted")
                .expect("no posted event");
            posted.payload["webhook_name"]
                .as_str()
                .expect("webhook_name missing")
                .to_owned()
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Call {
        List,
        Create,
        Update,
        Delete,
        SetToggle,
        RunOperation,
    }

    async fn call_on(
        client: &DiscordClient,
        collection: &CollectionId,
        call: Call,
    ) -> CollectionOutcome<()> {
        let values = form(SAVED, &hook_url("discord.com", ""));
        match call {
            Call::List => client.list(collection).await.map(drop),
            Call::Create => client.create(collection, &values).await.map(drop),
            Call::Update => client.update(collection, &saved(), &values).await.map(drop),
            Call::Delete => client.delete(collection, &saved()).await,
            Call::SetToggle => client
                .set_toggle(collection, &saved(), "muted", true)
                .await
                .map(drop),
            Call::RunOperation => client
                .run_operation(
                    collection,
                    TEST_OPERATION,
                    CollectionSubject::Saved(saved()),
                    NamesLanguage::En,
                )
                .await
                .map(drop),
        }
    }

    #[rstest]
    #[case::list(Call::List)]
    #[case::create(Call::Create)]
    #[case::update(Call::Update)]
    #[case::delete(Call::Delete)]
    #[case::set_toggle(Call::SetToggle)]
    #[case::run_operation(Call::RunOperation)]
    #[tokio::test]
    async fn refuses_foreign_collection(#[case] call: Call) {
        let creds = with_saved_hook(&hook_url("discord.com", ""));
        let client = offline(&creds);

        let outcome = call_on(&client, &CollectionId::new("rewards"), call).await;

        assert_eq!(
            outcome,
            Err(CollectionFailure::InvalidInput {
                field: None,
                message: messages::unknown_collection(),
            })
        );
    }

    mod list {
        use async_trait::async_trait;
        use forge_storage::{CredentialId, CredentialsRepo, StorageError};
        use time::OffsetDateTime;

        use super::*;

        struct VanishedEntry {
            stored: MemoryCredentials,
            vanished: CredentialId,
        }

        #[async_trait]
        impl CredentialsRepo for VanishedEntry {
            async fn store(&self, id: &CredentialId, bundle: &str) -> Result<(), StorageError> {
                self.stored.store(id, bundle).await
            }

            async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
                self.stored.load(id).await
            }

            async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
                self.stored.delete(id).await
            }

            async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
                let mut ids = self.stored.list_ids().await?;
                ids.push(self.vanished.clone());
                Ok(ids)
            }

            async fn last_refresh(
                &self,
                id: &CredentialId,
            ) -> Result<Option<OffsetDateTime>, StorageError> {
                self.stored.last_refresh(id).await
            }

            async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
                self.stored.mark_refreshed(id).await
            }
        }

        fn names_and_urls(items: &[CollectionItem]) -> Vec<(&str, &str)> {
            items
                .iter()
                .map(|item| (item.id.as_str(), url_of(item)))
                .collect()
        }

        #[tokio::test]
        async fn returns_each_stored_webhook_with_its_url() {
            let creds = with_saved_hook(&hook_url("discord.com", ""));
            store_hook(&creds, "clips", STALE_URL);
            let client = offline(&creds);

            let items = client.list(&webhooks()).await.unwrap();

            assert_eq!(
                names_and_urls(&items),
                [
                    (SAVED, hook_url("discord.com", "").as_str()),
                    ("clips", STALE_URL)
                ]
            );
        }

        #[rstest]
        #[case::not_json("{not json")]
        #[case::url_not_text(r#"{"url":7}"#)]
        #[tokio::test]
        async fn keeps_unreadable_entry_with_empty_url(#[case] stored: &str) {
            let creds = with_saved_hook(STALE_URL);
            creds.put("discord:broken", stored);
            store_hook(&creds, "clips", STALE_URL);
            let client = offline(&creds);

            let items = client.list(&webhooks()).await.unwrap();

            assert_eq!(
                names_and_urls(&items),
                [(SAVED, STALE_URL), ("broken", ""), ("clips", STALE_URL)]
            );
        }

        #[tokio::test]
        async fn skips_name_whose_credential_is_gone() {
            let stored = MemoryCredentials::default();
            store_hook(&stored, SAVED, STALE_URL);
            let client = DiscordClient::new_for_test(Arc::new(VanishedEntry {
                stored,
                vanished: CredentialId::new("discord:gone"),
            }));

            let items = client.list(&webhooks()).await.unwrap();

            assert_eq!(names_and_urls(&items), [(SAVED, STALE_URL)]);
        }
    }

    mod create {
        use super::*;

        #[tokio::test]
        async fn stores_form_url_under_form_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = offline(&creds);

            client
                .create(&webhooks(), &form(SAVED, STALE_URL))
                .await
                .unwrap();

            assert_eq!(client.webhook_url(SAVED).await.unwrap(), STALE_URL);
        }

        #[tokio::test]
        async fn returns_item_with_trimmed_values() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = offline(&creds);

            let item = client
                .create(&webhooks(), &form("  alerts ", &format!(" {STALE_URL} ")))
                .await
                .unwrap();

            assert_eq!((item.id.as_str(), url_of(&item)), (SAVED, STALE_URL));
        }

        #[rstest]
        #[case::blank_name(&[], "   ", STALE_URL, NAME_FIELD)]
        #[case::taken_name(&[SAVED], SAVED, STALE_URL, NAME_FIELD)]
        #[case::not_webhook_url(&[], SAVED, "https://attacker.io/api/webhooks/1/tok", URL_FIELD)]
        #[tokio::test]
        async fn rejection_points_at_offending_field(
            #[case] stored: &[&str],
            #[case] name: &str,
            #[case] url: &str,
            #[case] field: &str,
        ) {
            let creds = Arc::new(MemoryCredentials::default());
            for existing in stored {
                store_hook(&creds, existing, STALE_URL);
            }
            let client = offline(&creds);

            let failure = client
                .create(&webhooks(), &form(name, url))
                .await
                .unwrap_err();

            assert_eq!(rejected_field(&failure), Some(field));
        }

        #[tokio::test]
        async fn rejected_url_never_appears_in_failure() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = offline(&creds);
            let secret = "S3CRET-WEBHOOK-TOKEN";

            let failure = client
                .create(
                    &webhooks(),
                    &form(
                        SAVED,
                        &format!("https://attacker.io/api/webhooks/1/{secret}"),
                    ),
                )
                .await
                .unwrap_err();

            assert!(!format!("{failure:?}").contains(secret));
        }
    }

    mod update {
        use super::*;

        #[tokio::test]
        async fn replaces_stored_url() {
            let creds = with_saved_hook(STALE_URL);
            let client = offline(&creds);
            let fresh = hook_url("discord.com", "");

            client
                .update(&webhooks(), &saved(), &form(SAVED, &fresh))
                .await
                .unwrap();

            assert_eq!(client.webhook_url(SAVED).await.unwrap(), fresh);
        }

        #[tokio::test]
        async fn ignores_name_value_in_form() {
            let creds = with_saved_hook(STALE_URL);
            let client = offline(&creds);

            client
                .update(&webhooks(), &saved(), &form("renamed", STALE_URL))
                .await
                .unwrap();

            assert_eq!(creds.ids(), ["discord:alerts"]);
        }
    }

    mod delete {
        use super::*;

        #[tokio::test]
        async fn removes_webhook_from_listing() {
            let creds = with_saved_hook(STALE_URL);
            let client = offline(&creds);

            client.delete(&webhooks(), &saved()).await.unwrap();

            assert_eq!(client.list(&webhooks()).await.unwrap(), []);
        }
    }

    mod set_toggle {
        use super::*;

        #[tokio::test]
        async fn refuses_naming_requested_toggle() {
            let creds = with_saved_hook(STALE_URL);
            let client = offline(&creds);

            let outcome = client
                .set_toggle(&webhooks(), &saved(), "muted", true)
                .await;

            assert_eq!(
                outcome,
                Err(CollectionFailure::InvalidInput {
                    field: Some("muted".to_owned()),
                    message: messages::unknown_toggle(),
                })
            );
        }
    }

    mod run_operation {
        use super::*;

        fn draft(editing: Option<&str>, name: &str) -> CollectionSubject {
            CollectionSubject::Draft {
                editing: editing.map(CollectionItemId::new),
                values: form(name, &hook_url("discord.com", "")),
            }
        }

        #[tokio::test]
        async fn unknown_operation_is_unsupported() {
            let creds = with_saved_hook(STALE_URL);
            let client = offline(&creds);

            let outcome = client
                .run_operation(
                    &webhooks(),
                    "purge",
                    CollectionSubject::Saved(saved()),
                    NamesLanguage::En,
                )
                .await;

            assert_eq!(outcome, Err(CollectionFailure::Unsupported));
        }

        #[rstest]
        #[case::english(NamesLanguage::En, "Test message from forge.")]
        #[case::ukrainian(NamesLanguage::Uk, "Тестове повідомлення з forge.")]
        #[tokio::test]
        async fn saved_webhook_posts_test_message_in_requested_language(
            #[case] language: NamesLanguage,
            #[case] content: &str,
        ) {
            let creds = with_saved_hook(&hook_url("discord.com", ""));
            let wire = wire(&creds).await;
            Mock::given(method("POST"))
                .and(path(hook_path()))
                .and(body_partial_json(serde_json::json!({ "content": content })))
                .respond_with(make_standard_response("m1"))
                .mount(&wire.server)
                .await;

            let outcome = wire
                .client
                .run_operation(
                    &webhooks(),
                    TEST_OPERATION,
                    CollectionSubject::Saved(saved()),
                    language,
                )
                .await;

            assert_eq!(outcome, Ok(messages::test_posted().into()));
        }

        #[tokio::test]
        async fn new_draft_posts_to_form_url_under_form_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let wire = wire(&creds).await;
            wire.accepts_posts().await;

            wire.client
                .run_operation(
                    &webhooks(),
                    TEST_OPERATION,
                    draft(None, "fresh"),
                    NamesLanguage::En,
                )
                .await
                .unwrap();

            assert_eq!(wire.posted_webhook_name(), "fresh");
        }

        #[tokio::test]
        async fn edited_draft_posts_to_form_url_under_saved_name() {
            let creds = with_saved_hook(STALE_URL);
            let wire = wire(&creds).await;
            wire.accepts_posts().await;

            wire.client
                .run_operation(
                    &webhooks(),
                    TEST_OPERATION,
                    draft(Some(SAVED), "renamed"),
                    NamesLanguage::En,
                )
                .await
                .unwrap();

            assert_eq!(wire.posted_webhook_name(), SAVED);
        }

        #[tokio::test]
        async fn rate_limited_post_fails_as_rate_limited() {
            let creds = with_saved_hook(&hook_url("discord.com", ""));
            let wire = wire(&creds).await;
            Mock::given(method("POST"))
                .respond_with(make_429_response(OVER_CAP_HINT_SECS))
                .mount(&wire.server)
                .await;

            let outcome = wire
                .client
                .run_operation(
                    &webhooks(),
                    TEST_OPERATION,
                    CollectionSubject::Saved(saved()),
                    NamesLanguage::En,
                )
                .await;

            assert_eq!(outcome, Err(CollectionFailure::RateLimited));
        }

        #[tokio::test]
        async fn unreachable_api_fails_as_transport() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_at(&refused_api_base(), &CapturingPublisher::shared(), &creds);

            let outcome = client
                .run_operation(
                    &webhooks(),
                    TEST_OPERATION,
                    draft(None, "fresh"),
                    NamesLanguage::En,
                )
                .await;

            assert_eq!(outcome, Err(CollectionFailure::Transport));
        }
    }
}
