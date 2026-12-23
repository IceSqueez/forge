use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwapOption;
use forge_storage::{
    ActionRepo, CatalogChanges, CatalogRevision, StorageError, TriggerInstanceRepo,
};
use forge_types::{Action, ActionId, TriggerInstance};
use tokio::sync::Mutex;

pub struct CatalogBinding {
    pub action: Arc<Action>,
    pub instance: TriggerInstance,
}

pub struct CatalogSnapshot {
    revision: u64,
    actions: HashMap<ActionId, Arc<Action>>,
    bindings: Vec<CatalogBinding>,
    bindings_by_kind: HashMap<String, Vec<usize>>,
}

impl CatalogSnapshot {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn action(&self, id: ActionId) -> Option<&Arc<Action>> {
        self.actions.get(&id)
    }

    pub fn binding(&self, index: usize) -> Option<&CatalogBinding> {
        self.bindings.get(index)
    }

    pub(crate) fn binding_indexes_for_kinds<'a>(
        &self,
        kind_ids: impl IntoIterator<Item = &'a str>,
    ) -> Vec<usize> {
        let mut indexes: Vec<usize> = kind_ids
            .into_iter()
            .filter_map(|kind| self.bindings_by_kind.get(kind))
            .flatten()
            .copied()
            .collect();
        indexes.sort_unstable();
        indexes.dedup();
        indexes
    }

    async fn load(
        revision: u64,
        actions: &dyn ActionRepo,
        trigger_instances: &dyn TriggerInstanceRepo,
    ) -> Result<Self, StorageError> {
        let mut snapshot = Self {
            revision,
            actions: HashMap::new(),
            bindings: Vec::new(),
            bindings_by_kind: HashMap::new(),
        };
        let listed = actions.list().await?;
        let mut links = trigger_instances.instances_by_action().await?;
        for action in listed {
            if !action.enabled {
                continue;
            }
            let action = Arc::new(action);
            for instance in links.remove(&action.id).unwrap_or_default() {
                if !instance.enabled {
                    continue;
                }
                snapshot
                    .bindings_by_kind
                    .entry(instance.kind_id.clone())
                    .or_default()
                    .push(snapshot.bindings.len());
                snapshot.bindings.push(CatalogBinding {
                    action: Arc::clone(&action),
                    instance,
                });
            }
            snapshot.actions.insert(action.id, action);
        }
        Ok(snapshot)
    }
}

pub struct Catalog {
    actions: Arc<dyn ActionRepo>,
    trigger_instances: Arc<dyn TriggerInstanceRepo>,
    revision: CatalogRevision,
    built: ArcSwapOption<CatalogSnapshot>,
    rebuild: Mutex<()>,
}

impl Catalog {
    pub fn new(
        actions: Arc<dyn ActionRepo>,
        trigger_instances: Arc<dyn TriggerInstanceRepo>,
        revision: CatalogRevision,
    ) -> Arc<Self> {
        Arc::new(Self {
            actions,
            trigger_instances,
            revision,
            built: ArcSwapOption::empty(),
            rebuild: Mutex::new(()),
        })
    }

    pub async fn current(&self) -> Result<Arc<CatalogSnapshot>, StorageError> {
        if let Some(fresh) = self.built_at(self.revision.current()) {
            return Ok(fresh);
        }
        let _single_flight = self.rebuild.lock().await;
        let wanted = self.revision.current();
        if let Some(fresh) = self.built_at(wanted) {
            return Ok(fresh);
        }
        let snapshot = Arc::new(
            CatalogSnapshot::load(
                wanted,
                self.actions.as_ref(),
                self.trigger_instances.as_ref(),
            )
            .await?,
        );
        self.built.store(Some(Arc::clone(&snapshot)));
        Ok(snapshot)
    }

    pub fn changes(&self) -> CatalogChanges {
        self.revision.subscribe()
    }

    fn built_at(&self, revision: u64) -> Option<Arc<CatalogSnapshot>> {
        self.built
            .load_full()
            .filter(|snapshot| snapshot.revision == revision)
    }
}
