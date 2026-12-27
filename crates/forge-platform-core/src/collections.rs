use std::collections::BTreeMap;
use std::fmt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use forge_types::{MessageRef, NamesLanguage, UserText};

use crate::builtin::{QuickActionField, QuickActionFieldValue, SectionIcon};
use crate::option_source::OptionListId;
use crate::setup::{SetupActionText, SetupSecret};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CollectionId(String);

impl CollectionId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CollectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CollectionItemId(String);

impl CollectionItemId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CollectionItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionFieldAccess {
    Editable,
    FixedAfterCreate { reason: UserText },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectionField {
    pub field: QuickActionField,
    pub max_chars: Option<usize>,
    pub secret: Option<SetupSecret>,
    pub access: CollectionFieldAccess,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionToggle {
    pub key: String,
    pub label: UserText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionOperationScope {
    Saved,
    Draft,
    SavedAndDraft,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionOperation {
    pub key: String,
    pub label: SetupActionText,
    pub scope: CollectionOperationScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionTexts {
    pub add: UserText,
    pub create_title: UserText,
    pub edit_title: UserText,
    pub form_note: UserText,
    pub empty: UserText,
    pub delete_title: UserText,
    pub delete_body: UserText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectionMetadata {
    pub id: CollectionId,
    pub label: UserText,
    pub icon: SectionIcon,
    pub capacity: Option<usize>,
    pub fields: Vec<CollectionField>,
    pub toggles: Vec<CollectionToggle>,
    pub operations: Vec<CollectionOperation>,
    pub texts: Option<CollectionTexts>,
    pub item_choices: Option<OptionListId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionItemAccess {
    Manageable,
    ReadOnly { reason: UserText },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectionItem {
    pub id: CollectionItemId,
    pub title: String,
    pub values: BTreeMap<String, QuickActionFieldValue>,
    pub toggles: BTreeMap<String, bool>,
    pub access: CollectionItemAccess,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CollectionSubject {
    Saved(CollectionItemId),
    Draft {
        editing: Option<CollectionItemId>,
        values: BTreeMap<String, QuickActionFieldValue>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionFailure {
    NotConnected,
    Unauthorized,
    NotOwned,
    CapacityReached,
    NotEligible,
    InvalidInput {
        field: Option<String>,
        message: MessageRef,
    },
    RateLimited,
    Transport,
    Unsupported,
}

impl fmt::Display for CollectionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::InvalidInput { message, .. } = self {
            return write!(f, "{}", message.code());
        }
        let reason = match self {
            Self::NotConnected => "not connected",
            Self::Unauthorized => "authorization expired or revoked",
            Self::NotOwned => "item was created elsewhere and cannot be changed here",
            Self::CapacityReached => "collection is full",
            Self::NotEligible => "channel is not eligible for this feature",
            Self::InvalidInput { .. } => "invalid input",
            Self::RateLimited => "rate limited, try again shortly",
            Self::Transport => "connection transport error",
            Self::Unsupported => "operation is not offered by this collection",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for CollectionFailure {}

pub type CollectionOutcome<T> = Result<T, CollectionFailure>;

#[derive(Debug)]
pub struct CollectionRevisionSignal(watch::Sender<u64>);

impl CollectionRevisionSignal {
    pub fn new() -> Self {
        Self(watch::Sender::new(0))
    }

    pub fn bump(&self) {
        self.0
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub fn subscribe(&self) -> CollectionRevisions {
        CollectionRevisions(self.0.subscribe())
    }
}

impl Default for CollectionRevisionSignal {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionWait {
    Changed,
    SignalDropped,
}

#[derive(Debug, Clone)]
pub struct CollectionRevisions(watch::Receiver<u64>);

impl CollectionRevisions {
    pub async fn changed(&mut self) -> RevisionWait {
        match self.0.changed().await {
            Ok(()) => RevisionWait::Changed,
            Err(_) => RevisionWait::SignalDropped,
        }
    }

    #[cfg(test)]
    pub(crate) fn moved(&mut self) -> bool {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(self.changed());
        changed.poll(&mut context).is_ready()
    }
}

#[async_trait]
pub trait BuiltinCollections: Send + Sync {
    fn collections(&self) -> Vec<CollectionMetadata>;

    fn revisions(&self) -> CollectionRevisions;

    async fn list(&self, collection: &CollectionId) -> CollectionOutcome<Vec<CollectionItem>>;

    async fn create(
        &self,
        collection: &CollectionId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem>;

    async fn update(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem>;

    async fn delete(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
    ) -> CollectionOutcome<()>;

    async fn set_toggle(
        &self,
        collection: &CollectionId,
        item: &CollectionItemId,
        toggle: &str,
        on: bool,
    ) -> CollectionOutcome<CollectionItem>;

    async fn run_operation(
        &self,
        collection: &CollectionId,
        operation: &str,
        subject: CollectionSubject,
        language: NamesLanguage,
    ) -> CollectionOutcome<UserText> {
        let _ = (collection, operation, subject, language);
        Err(CollectionFailure::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll_once(revisions: &mut CollectionRevisions) -> Option<RevisionWait> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(revisions.changed());
        match changed.poll(&mut context) {
            std::task::Poll::Ready(wait) => Some(wait),
            std::task::Poll::Pending => None,
        }
    }

    mod revision_signal {
        use super::*;

        #[test]
        fn subscriber_waits_while_signal_is_not_bumped() {
            let signal = CollectionRevisionSignal::new();
            let mut revisions = signal.subscribe();

            assert_eq!(poll_once(&mut revisions), None);
        }

        #[test]
        fn subscriber_sees_change_after_bump() {
            let signal = CollectionRevisionSignal::new();
            let mut revisions = signal.subscribe();

            signal.bump();

            assert_eq!(poll_once(&mut revisions), Some(RevisionWait::Changed));
        }

        #[test]
        fn bumps_landing_between_waits_coalesce_into_one_change() {
            let signal = CollectionRevisionSignal::new();
            let mut revisions = signal.subscribe();

            signal.bump();
            signal.bump();

            assert_eq!(
                (poll_once(&mut revisions), poll_once(&mut revisions)),
                (Some(RevisionWait::Changed), None)
            );
        }

        #[test]
        fn dropping_signal_ends_wait() {
            let signal = CollectionRevisionSignal::new();
            let mut revisions = signal.subscribe();

            drop(signal);

            assert_eq!(poll_once(&mut revisions), Some(RevisionWait::SignalDropped));
        }
    }
}
