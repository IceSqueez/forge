use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinCollections, CollectionFailure, CollectionId, CollectionItem, CollectionItemId,
    CollectionMetadata, CollectionOutcome, CollectionRevisionSignal, CollectionRevisions,
    CollectionSubject, QuickActionFieldValue,
};
use forge_types::{NamesLanguage, RecoverMutex, UserText, VerbatimText};
use tokio::sync::oneshot;

pub(crate) const OPERATION_DONE: &str = "operation done";

pub(crate) type FormValues = BTreeMap<String, QuickActionFieldValue>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RanOperation {
    pub(crate) operation: String,
    pub(crate) subject: CollectionSubject,
    pub(crate) language: NamesLanguage,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Write {
    Create(FormValues),
    Update(CollectionItemId, FormValues),
    Delete(CollectionItemId),
}

pub(crate) struct ScriptedCollections {
    declared: Mutex<Vec<CollectionMetadata>>,
    listing: Mutex<CollectionOutcome<Vec<CollectionItem>>>,
    saved: Mutex<CollectionOutcome<CollectionItem>>,
    operation: Mutex<CollectionOutcome<UserText>>,
    held_listings: Mutex<VecDeque<oneshot::Receiver<()>>>,
    held_calls: Mutex<VecDeque<oneshot::Receiver<()>>>,
    lists: AtomicUsize,
    writes: Mutex<Vec<Write>>,
    operations: Mutex<Vec<RanOperation>>,
    signal: CollectionRevisionSignal,
}

impl ScriptedCollections {
    pub(crate) fn listing(listing: CollectionOutcome<Vec<CollectionItem>>) -> Arc<Self> {
        Arc::new(Self {
            declared: Mutex::default(),
            listing: Mutex::new(listing),
            saved: Mutex::new(Err(CollectionFailure::Transport)),
            operation: Mutex::new(Ok(VerbatimText::new(OPERATION_DONE).into())),
            held_listings: Mutex::default(),
            held_calls: Mutex::default(),
            lists: AtomicUsize::new(0),
            writes: Mutex::default(),
            operations: Mutex::default(),
            signal: CollectionRevisionSignal::new(),
        })
    }

    pub(crate) fn declare(&self, metadata: CollectionMetadata) {
        self.declared.lock_recover().push(metadata);
    }

    pub(crate) fn relist(&self, listing: CollectionOutcome<Vec<CollectionItem>>) {
        *self.listing.lock_recover() = listing;
    }

    pub(crate) fn save_as(&self, saved: CollectionOutcome<CollectionItem>) {
        *self.saved.lock_recover() = saved;
    }

    pub(crate) fn operate_as(&self, outcome: CollectionOutcome<UserText>) {
        *self.operation.lock_recover() = outcome;
    }

    pub(crate) fn hold_next_listing(&self) -> oneshot::Sender<()> {
        let (release, released) = oneshot::channel();
        self.held_listings.lock_recover().push_back(released);
        release
    }

    pub(crate) fn hold_next_call(&self) -> oneshot::Sender<()> {
        let (release, released) = oneshot::channel();
        self.held_calls.lock_recover().push_back(released);
        release
    }

    pub(crate) fn bump(&self) {
        self.signal.bump();
    }

    pub(crate) fn list_calls(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    pub(crate) fn writes(&self) -> Vec<Write> {
        self.writes.lock_recover().clone()
    }

    pub(crate) fn operations(&self) -> Vec<RanOperation> {
        self.operations.lock_recover().clone()
    }

    async fn held(queue: &Mutex<VecDeque<oneshot::Receiver<()>>>) {
        let held = queue.lock_recover().pop_front();
        if let Some(released) = held {
            drop(released.await);
        }
    }

    async fn write(&self, write: Write) {
        self.writes.lock_recover().push(write);
        Self::held(&self.held_calls).await;
    }
}

#[async_trait]
impl BuiltinCollections for ScriptedCollections {
    fn collections(&self) -> Vec<CollectionMetadata> {
        self.declared.lock_recover().clone()
    }

    fn revisions(&self) -> CollectionRevisions {
        self.signal.subscribe()
    }

    async fn list(&self, _: &CollectionId) -> CollectionOutcome<Vec<CollectionItem>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let listing = self.listing.lock_recover().clone();
        Self::held(&self.held_listings).await;
        listing
    }

    async fn create(
        &self,
        _: &CollectionId,
        values: &FormValues,
    ) -> CollectionOutcome<CollectionItem> {
        self.write(Write::Create(values.clone())).await;
        self.saved.lock_recover().clone()
    }

    async fn update(
        &self,
        _: &CollectionId,
        item: &CollectionItemId,
        values: &FormValues,
    ) -> CollectionOutcome<CollectionItem> {
        self.write(Write::Update(item.clone(), values.clone()))
            .await;
        self.saved.lock_recover().clone()
    }

    async fn delete(&self, _: &CollectionId, item: &CollectionItemId) -> CollectionOutcome<()> {
        self.write(Write::Delete(item.clone())).await;
        Ok(())
    }

    async fn set_toggle(
        &self,
        _: &CollectionId,
        _: &CollectionItemId,
        _: &str,
        _: bool,
    ) -> CollectionOutcome<CollectionItem> {
        Err(CollectionFailure::Unsupported)
    }

    async fn run_operation(
        &self,
        _: &CollectionId,
        operation: &str,
        subject: CollectionSubject,
        language: NamesLanguage,
    ) -> CollectionOutcome<UserText> {
        self.operations.lock_recover().push(RanOperation {
            operation: operation.to_owned(),
            subject,
            language,
        });
        Self::held(&self.held_calls).await;
        self.operation.lock_recover().clone()
    }
}
