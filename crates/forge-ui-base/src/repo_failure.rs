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
