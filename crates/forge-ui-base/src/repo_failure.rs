use std::fmt;
use std::path::Path;
use std::sync::Arc;

use forge_bus::BusError;
use forge_integration_lifecycle::IntegrationStartError;
use forge_storage::StorageError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, UserText, VerbatimText};

use crate::error::DesktopError;
use crate::user_text::resolve_user_text;

const NAMESPACE: &str = "repo";

const NAME_ARG: &str = "name";
const COUNT_ARG: &str = "count";
const PATH_ARG: &str = "path";

const STORAGE_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "storage_failed");
pub const ITEM_GONE: MessageCode = MessageCode::from_static(NAMESPACE, "item_gone");
const NAME_TAKEN: MessageCode = MessageCode::from_static(NAMESPACE, "name_taken");
pub const VALUE_REJECTED: MessageCode = MessageCode::from_static(NAMESPACE, "value_rejected");
const STILL_REFERENCED: MessageCode = MessageCode::from_static(NAMESPACE, "still_referenced");
const TRIGGER_GONE: MessageCode = MessageCode::from_static(NAMESPACE, "trigger_gone");
const ACTION_GONE: MessageCode = MessageCode::from_static(NAMESPACE, "action_gone");
const STEPS_GONE: MessageCode = MessageCode::from_static(NAMESPACE, "steps_gone");
pub const OPERATION_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "operation_failed");
const DATA_DIR_UNAVAILABLE: MessageCode =
    MessageCode::from_static(NAMESPACE, "data_dir_unavailable");
const STARTUP_STOPPED: MessageCode = MessageCode::from_static(NAMESPACE, "startup_stopped");
const FILE_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "file_failed");

pub const REPO_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[
        STORAGE_FAILED,
        ITEM_GONE,
        NAME_TAKEN,
        VALUE_REJECTED,
        STILL_REFERENCED,
        TRIGGER_GONE,
        ACTION_GONE,
        STEPS_GONE,
        OPERATION_FAILED,
        DATA_DIR_UNAVAILABLE,
        STARTUP_STOPPED,
        FILE_FAILED,
    ],
    en_ftl: include_str!("../locales/en/repo_messages.ftl"),
    uk_ftl: include_str!("../locales/uk/repo_messages.ftl"),
};

pub trait FailureWording: fmt::Debug + Send + Sync {
    fn text(&self) -> String;
}

#[derive(Debug, Clone)]
pub struct RepoFailure {
    message: Box<UserText>,
    diagnostic: String,
    shows_detail: bool,
    wording: Option<Arc<dyn FailureWording>>,
}

impl RepoFailure {
    pub fn trigger_gone() -> Self {
        Self {
            message: Box::new(MessageRef::new(TRIGGER_GONE).into()),
            diagnostic: "trigger instance not found".to_owned(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn action_gone() -> Self {
        Self {
            message: Box::new(MessageRef::new(ACTION_GONE).into()),
            diagnostic: "action not found".to_owned(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn steps_gone() -> Self {
        Self {
            message: Box::new(MessageRef::new(STEPS_GONE).into()),
            diagnostic: "step list not found".to_owned(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn operation(diagnostic: impl ToString) -> Self {
        Self {
            message: Box::new(MessageRef::new(OPERATION_FAILED).into()),
            diagnostic: diagnostic.to_string(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn data_dir_unavailable(path: &Path, cause: &std::io::Error) -> Self {
        let shown = path.display().to_string();
        Self {
            message: Box::new(
                MessageRef::new(DATA_DIR_UNAVAILABLE)
                    .with_arg(PATH_ARG, VerbatimText::new(shown.as_str()))
                    .into(),
            ),
            diagnostic: format!("could not create data directory {shown}: {cause}"),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn startup_stopped(diagnostic: impl ToString) -> Self {
        Self {
            message: Box::new(MessageRef::new(STARTUP_STOPPED).into()),
            diagnostic: diagnostic.to_string(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn localized(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            message: Box::new(VerbatimText::new(text.as_str()).into()),
            diagnostic: text,
            shows_detail: false,
            wording: None,
        }
    }

    pub fn without_detail(message: impl Into<UserText>, diagnostic: impl ToString) -> Self {
        Self {
            message: Box::new(message.into()),
            diagnostic: diagnostic.to_string(),
            shows_detail: false,
            wording: None,
        }
    }

    pub fn shown(message: impl Into<UserText>, diagnostic: impl ToString) -> Self {
        Self {
            message: Box::new(message.into()),
            diagnostic: diagnostic.to_string(),
            shows_detail: true,
            wording: None,
        }
    }

    pub fn worded(self, wording: impl FailureWording + 'static) -> Self {
        Self {
            wording: Some(Arc::new(wording)),
            ..self
        }
    }

    pub fn text(&self) -> String {
        if let Some(wording) = &self.wording {
            return wording.text();
        }
        let resolved = resolve_user_text(&self.message);
        if self.shows_detail {
            resolved.inline()
        } else {
            resolved.primary
        }
    }
}

impl PartialEq for RepoFailure {
    fn eq(&self, other: &Self) -> bool {
        let wording = |failure: &Self| failure.wording.as_ref().map(|wording| wording.text());
        self.message == other.message
            && self.diagnostic == other.diagnostic
            && self.shows_detail == other.shows_detail
            && wording(self) == wording(other)
    }
}

impl Eq for RepoFailure {}

impl fmt::Display for RepoFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostic)
    }
}

impl From<std::io::Error> for RepoFailure {
    fn from(error: std::io::Error) -> Self {
        Self::shown(MessageRef::new(FILE_FAILED), error)
    }
}

impl From<tokio::task::JoinError> for RepoFailure {
    fn from(error: tokio::task::JoinError) -> Self {
        Self::operation(error)
    }
}

impl From<forge_awake::AwakeError> for RepoFailure {
    fn from(error: forge_awake::AwakeError) -> Self {
        Self::operation(error)
    }
}

impl From<DesktopError> for RepoFailure {
    fn from(error: DesktopError) -> Self {
        match error {
            DesktopError::Storage(storage) => storage.into(),
            DesktopError::Io(io) => io.into(),
            other => Self::shown(VerbatimText::new(other.user_message()), other),
        }
    }
}

impl From<IntegrationStartError> for RepoFailure {
    fn from(error: IntegrationStartError) -> Self {
        Self::shown(error.message().clone(), &error)
    }
}

impl From<BusError> for RepoFailure {
    fn from(error: BusError) -> Self {
        match &error {
            BusError::Storage(storage) => Self::from_storage_ref(storage),
            BusError::EventNotFound(_) => Self::operation(&error),
        }
    }
}

impl From<StorageError> for RepoFailure {
    fn from(error: StorageError) -> Self {
        Self::from_storage_ref(&error)
    }
}

impl RepoFailure {
    pub fn from_storage_ref(error: &StorageError) -> Self {
        let message = match error {
            StorageError::NotFound { .. } => MessageRef::new(ITEM_GONE),
            StorageError::NameCollision { name } => {
                MessageRef::new(NAME_TAKEN).with_arg(NAME_ARG, VerbatimText::new(name.as_str()))
            }
            StorageError::ValidationFailed { .. } | StorageError::TypeMismatch { .. } => {
                MessageRef::new(VALUE_REJECTED)
            }
            StorageError::ReferenceBlock { used_in_count, .. } => {
                MessageRef::new(STILL_REFERENCED).with_arg(COUNT_ARG, i64::from(*used_in_count))
            }
            _ => MessageRef::new(STORAGE_FAILED),
        };
        Self {
            message: Box::new(message.into()),
            diagnostic: error.to_string(),
            shows_detail: false,
            wording: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::install_language;
    use forge_storage::{Language, MediaFormat, MediaKind, MediaRefusal};

    const STORAGE_FAILED_EN: &str =
        "forge could not read or write its data. Details are in the log.";

    const STORAGE_FAILED_UK: &str =
        "forge не зміг прочитати або записати свої дані. Подробиці в журналі.";

    fn text_of(error: StorageError) -> String {
        RepoFailure::from(error)
            .text()
            .replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn reference_block(used_in_count: u32) -> StorageError {
        StorageError::ReferenceBlock {
            used_in_count,
            sample_action_names: Vec::new(),
        }
    }

    fn text() -> String {
        "x".to_owned()
    }

    fn validation_failed() -> StorageError {
        StorageError::ValidationFailed {
            field: text(),
            reason: text(),
        }
    }

    fn type_mismatch() -> StorageError {
        StorageError::TypeMismatch {
            name: text(),
            actual: text(),
        }
    }

    fn not_found() -> StorageError {
        StorageError::NotFound { key: text() }
    }

    fn name_collision() -> StorageError {
        StorageError::NameCollision {
            name: "Шанувальник".to_owned(),
        }
    }

    fn opaque_errors() -> Vec<StorageError> {
        vec![
            StorageError::Connection { reason: text() },
            StorageError::Migration {
                migration: text(),
                reason: text(),
            },
            StorageError::Encryption,
            StorageError::Decryption,
            StorageError::SchemaMismatch {
                expected: 2,
                found: 1,
            },
            StorageError::PreBaselineSchema { found: 1 },
            StorageError::AliasViewerTaken,
            StorageError::Serialization(serde_json::from_str::<u8>("x").unwrap_err()),
            StorageError::DefaultQueueUndeletable,
            StorageError::MediaRefused(MediaRefusal::Unsupported { label: text() }),
            StorageError::MediaRefused(MediaRefusal::TypeMismatch {
                label: text(),
                claimed: MediaFormat::Wav,
                detected: MediaFormat::Png,
            }),
            StorageError::MediaRefused(MediaRefusal::TooLarge {
                label: text(),
                size: 2,
                limit: 1,
                kind: MediaKind::Audio,
            }),
            StorageError::MediaReferenced { referrer_count: 1 },
            StorageError::MalformedMediaBlobId { raw: text() },
            StorageError::Parse(text()),
            StorageError::UndecodableSetting { key: text() },
            StorageError::DuplicateSettingSpec { key: text() },
            StorageError::UnstorableSetting { key: text() },
            StorageError::InvalidSettingMember {
                family: text(),
                member: text(),
            },
            StorageError::Io(std::io::Error::other("disk gone")),
        ]
    }

    mod storage_error_text {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::not_found_en(
            Language::En,
            not_found(),
            "This item no longer exists. Reload the screen and try again."
        )]
        #[case::name_collision_en(
            Language::En,
            name_collision(),
            "The name \"Шанувальник\" is already in use."
        )]
        #[case::validation_failed_en(
            Language::En,
            validation_failed(),
            "This value was not accepted. Check it and try again."
        )]
        #[case::type_mismatch_en(
            Language::En,
            type_mismatch(),
            "This value was not accepted. Check it and try again."
        )]
        #[case::not_found_uk(
            Language::Uk,
            not_found(),
            "Цього елемента більше немає. Оновіть екран і спробуйте ще раз."
        )]
        #[case::name_collision_uk(
            Language::Uk,
            name_collision(),
            "Назва \"Шанувальник\" вже використовується."
        )]
        #[case::validation_failed_uk(
            Language::Uk,
            validation_failed(),
            "Це значення не прийнято. Перевірте його і спробуйте ще раз."
        )]
        #[case::type_mismatch_uk(
            Language::Uk,
            type_mismatch(),
            "Це значення не прийнято. Перевірте його і спробуйте ще раз."
        )]
        fn reads_as_own_message(
            #[case] language: Language,
            #[case] error: StorageError,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(text_of(error), expected);
        }

        #[rstest]
        #[case::en_one(Language::En, 1, "It is still used by 1 action.")]
        #[case::en_zero(Language::En, 0, "It is still used by 0 actions.")]
        #[case::en_two(Language::En, 2, "It is still used by 2 actions.")]
        #[case::uk_one(Language::Uk, 1, "Його все ще використовує 1 дія.")]
        #[case::uk_few(Language::Uk, 3, "Його все ще використовують 3 дії.")]
        #[case::uk_many(Language::Uk, 5, "Його все ще використовують 5 дій.")]
        #[case::uk_twenty_one(Language::Uk, 21, "Його все ще використовує 21 дія.")]
        fn blocked_delete_counts_actions_with_plural(
            #[case] language: Language,
            #[case] count: u32,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(text_of(reference_block(count)), expected);
        }

        #[rstest]
        #[case::en(Language::En, STORAGE_FAILED_EN)]
        #[case::uk(Language::Uk, STORAGE_FAILED_UK)]
        fn opaque_error_reads_as_plain_storage_failure(
            #[case] language: Language,
            #[case] expected: &str,
        ) {
            install_language(language);
            for error in opaque_errors() {
                let diagnostic = error.to_string();
                assert_eq!(text_of(error), expected, "{diagnostic}");
            }
        }
    }

    fn locked_connection() -> StorageError {
        StorageError::Connection {
            reason: "database is locked".to_owned(),
        }
    }

    #[test]
    fn log_line_keeps_technical_error() {
        install_language(Language::En);
        let diagnostic = locked_connection().to_string();

        let failure = RepoFailure::from(locked_connection());

        assert_eq!(failure.to_string(), diagnostic);
    }

    #[test]
    fn shown_text_hides_technical_error() {
        install_language(Language::En);

        let failure = RepoFailure::from(locked_connection());

        assert!(!failure.text().contains("locked"));
    }

    #[rstest::rstest]
    #[case::trigger_gone(
        RepoFailure::trigger_gone(),
        "Цього тригера більше немає. Можливо, його видалено.",
        "trigger instance not found"
    )]
    #[case::action_gone(
        RepoFailure::action_gone(),
        "Цієї дії більше немає.",
        "action not found"
    )]
    #[case::steps_gone(
        RepoFailure::steps_gone(),
        "Списку кроків цієї дії більше немає.",
        "step list not found"
    )]
    #[case::operation(
        RepoFailure::operation("disk full"),
        "Операцію не виконано. Подробиці в журналі.",
        "disk full"
    )]
    fn named_failure_reads_as_message_logging_diagnostic(
        #[case] failure: RepoFailure,
        #[case] expected: &str,
        #[case] diagnostic: &str,
    ) {
        install_language(Language::Uk);

        assert_eq!(
            (failure.text().as_str(), failure.to_string().as_str()),
            (expected, diagnostic)
        );
    }

    fn plain(failure: &RepoFailure) -> String {
        failure
            .text()
            .replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    #[test]
    fn stopped_task_reads_as_failed_operation() {
        install_language(Language::En);
        let rt = forge_host::test_support::runtime();
        let task = rt.spawn(std::future::pending::<()>());
        task.abort();
        let error = rt.block_on(task).unwrap_err();
        let diagnostic = error.to_string();

        let failure = RepoFailure::from(error);

        assert_eq!(
            (failure.text(), failure.to_string()),
            (
                "The operation failed. Details are in the log.".to_owned(),
                diagnostic
            )
        );
    }

    #[test]
    fn shown_failure_without_detail_reads_as_bare_message() {
        install_language(Language::En);

        let failure = RepoFailure::shown(MessageRef::new(OPERATION_FAILED), "logged only");

        assert_eq!(
            failure.text(),
            "The operation failed. Details are in the log."
        );
    }

    #[test]
    fn localized_text_passes_through_verbatim() {
        install_language(Language::Uk);

        let failure = RepoFailure::localized("Дію скасовано");

        assert_eq!(
            (failure.text(), failure.to_string()),
            ("Дію скасовано".to_owned(), "Дію скасовано".to_owned())
        );
    }

    #[test]
    fn data_folder_failure_names_folder_logging_cause() {
        install_language(Language::En);
        let path = std::path::Path::new("/data/forge");

        let failure = RepoFailure::data_dir_unavailable(path, &std::io::Error::other("read-only"));

        assert_eq!(
            (plain(&failure), failure.to_string()),
            (
                "forge could not create its data folder /data/forge.".to_owned(),
                "could not create data directory /data/forge: read-only".to_owned()
            )
        );
    }

    mod conversion {
        use rstest::rstest;

        use super::*;

        const FILE: &str = "The file could not be read or written. Details are in the log.";
        const OPERATION: &str = "The operation failed. Details are in the log.";

        fn disk() -> std::io::Error {
            std::io::Error::other("disk gone")
        }

        fn converted(error: impl Into<RepoFailure> + fmt::Display) -> (String, RepoFailure) {
            install_language(Language::En);
            (error.to_string(), error.into())
        }

        #[rstest]
        #[case::io(|| converted(disk()), FILE)]
        #[case::awake_stopped(|| converted(forge_awake::AwakeError::Stopped), OPERATION)]
        #[case::desktop_storage(
            || converted(DesktopError::Storage(locked_connection())),
            STORAGE_FAILED_EN
        )]
        #[case::desktop_io(|| converted(DesktopError::Io(disk())), FILE)]
        #[case::sign_in_cancelled(
            || converted(DesktopError::SignInCancelled),
            "The sign-in was cancelled."
        )]
        fn shows_fixed_message_keeping_cause_for_log(
            #[case] conversion: fn() -> (String, RepoFailure),
            #[case] expected: &str,
        ) {
            let (cause, failure) = conversion();

            assert_eq!(
                (plain(&failure), cause.contains(&failure.to_string())),
                (expected.to_owned(), true),
                "{cause}"
            );
        }
    }

    #[test]
    fn shown_upstream_detail_appears_beside_message() {
        install_language(Language::En);
        let failure = RepoFailure::shown(
            MessageRef::new(OPERATION_FAILED).with_detail(
                forge_types::UpstreamDetail::from_redacted("upstream said no"),
            ),
            "logged",
        );

        let text = failure.text();

        assert!(text.contains("upstream said no"), "{text}");
    }
}
