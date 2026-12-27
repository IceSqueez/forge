#![expect(clippy::unwrap_used, reason = "test fixtures")]

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use forge_host::{BuiltinObject, BuiltinRegistry};
use forge_platform_core::{
    BuiltinCollections, CollectionFailure, CollectionId, CollectionItem, CollectionItemAccess,
    CollectionItemId, CollectionMetadata, CollectionOutcome, CollectionRevisionSignal,
    CollectionRevisions, QuickActionFieldValue, SectionIcon,
};
use forge_types::{IntegrationId, VerbatimText};

use crate::unavailable_builtin;

pub const REWARDS: &str = "rewards";

pub struct FakeCollections {
    listing: Mutex<CollectionOutcome<Vec<CollectionItem>>>,
    held_listings: Mutex<VecDeque<HeldListing>>,
    released_listings: AtomicUsize,
    lists: AtomicUsize,
    signal: CollectionRevisionSignal,
}

type HeldListing = (
    tokio::sync::oneshot::Receiver<()>,
    CollectionOutcome<Vec<CollectionItem>>,
);

impl FakeCollections {
    pub fn listing(listing: CollectionOutcome<Vec<CollectionItem>>) -> Arc<Self> {
        Arc::new(Self {
            listing: Mutex::new(listing),
            held_listings: Mutex::default(),
            released_listings: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            signal: CollectionRevisionSignal::new(),
        })
    }

    pub fn relist(&self, listing: CollectionOutcome<Vec<CollectionItem>>) {
        *self.listing.lock().unwrap() = listing;
    }

    pub fn hold_next_listing(
        &self,
        listing: CollectionOutcome<Vec<CollectionItem>>,
    ) -> tokio::sync::oneshot::Sender<()> {
        let (release, released) = tokio::sync::oneshot::channel();
        self.held_listings
            .lock()
            .unwrap()
            .push_back((released, listing));
        release
    }

    pub fn bump(&self) {
        self.signal.bump();
    }

    pub fn list_calls(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    pub fn released_listings(&self) -> usize {
        self.released_listings.load(Ordering::SeqCst)
    }

    pub fn metadata() -> CollectionMetadata {
        CollectionMetadata {
            id: CollectionId::new(REWARDS),
            label: VerbatimText::new("Channel point rewards").into(),
            icon: SectionIcon::new("diamond"),
            capacity: None,
            fields: Vec::new(),
            toggles: Vec::new(),
            operations: Vec::new(),
            texts: None,
            item_choices: None,
        }
    }

    pub fn installed_as(self: &Arc<Self>, builtin: &str) -> BuiltinRegistry {
        let registry = BuiltinRegistry::default();
        registry.install(BuiltinObject {
            collections: Some(Arc::clone(self) as Arc<dyn BuiltinCollections>),
            ..unavailable_builtin(&IntegrationId::new(builtin))
        });
        registry
    }
}

pub fn reward(id: &str, title: &str, access: CollectionItemAccess) -> CollectionItem {
    CollectionItem {
        id: CollectionItemId::new(id),
        title: title.to_owned(),
        values: BTreeMap::new(),
        toggles: BTreeMap::new(),
        access,
    }
}

pub fn owned_reward(id: &str, title: &str) -> CollectionItem {
    reward(id, title, CollectionItemAccess::Manageable)
}

pub fn foreign_reward(id: &str, title: &str) -> CollectionItem {
    reward(
        id,
        title,
        CollectionItemAccess::ReadOnly {
            reason: VerbatimText::new("created elsewhere").into(),
        },
    )
}

#[async_trait::async_trait]
impl BuiltinCollections for FakeCollections {
    fn collections(&self) -> Vec<CollectionMetadata> {
        vec![Self::metadata()]
    }

    fn revisions(&self) -> CollectionRevisions {
        self.signal.subscribe()
    }

    async fn list(&self, _: &CollectionId) -> CollectionOutcome<Vec<CollectionItem>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let held = self.held_listings.lock().unwrap().pop_front();
        if let Some((released, listing)) = held {
            released.await.unwrap();
            self.released_listings.fetch_add(1, Ordering::SeqCst);
            return listing;
        }
        self.listing.lock().unwrap().clone()
    }

    async fn create(
        &self,
        _: &CollectionId,
        _: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        Err(CollectionFailure::Transport)
    }

    async fn update(
        &self,
        _: &CollectionId,
        _: &CollectionItemId,
        _: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<CollectionItem> {
        Err(CollectionFailure::Transport)
    }

    async fn delete(&self, _: &CollectionId, _: &CollectionItemId) -> CollectionOutcome<()> {
        Err(CollectionFailure::Transport)
    }

    async fn set_toggle(
        &self,
        _: &CollectionId,
        _: &CollectionItemId,
        _: &str,
        _: bool,
    ) -> CollectionOutcome<CollectionItem> {
        Err(CollectionFailure::Transport)
    }
}
