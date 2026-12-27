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
    async fn stored_item(&self, name: &str) -> CollectionOutcome<CollectionItem> {
        let stored = self
            .load_webhook(name)
            .await
            .map_err(|error| collection_failure(&error))?;
        Ok(webhook_item(name, stored.url.expose()))
    }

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
            items.push(self.stored_item(name).await?);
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
