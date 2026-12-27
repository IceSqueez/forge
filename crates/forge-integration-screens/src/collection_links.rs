use std::collections::BTreeMap;
use std::sync::Arc;

use forge_platform_core::{CollectionItemId, OptionListId};
use forge_registry::{ReferenceCatalog, SubActionRegistry, TriggerRegistry};
use forge_storage::ActionRepo;
use forge_types::Action;
use forge_ui_base::RepoFailure;

pub(crate) type LinkedActions = BTreeMap<CollectionItemId, Vec<String>>;

#[derive(Clone)]
pub(crate) struct ItemLinkSource {
    pub(crate) actions: Arc<dyn ActionRepo>,
    pub(crate) sub_actions: Arc<SubActionRegistry>,
    pub(crate) triggers: Arc<TriggerRegistry>,
}

impl ItemLinkSource {
    pub(crate) async fn load(&self, choices: &OptionListId) -> Result<LinkedActions, RepoFailure> {
        let actions = self.actions.list().await?;
        let catalog = ReferenceCatalog::new(&self.sub_actions, &self.triggers);
        Ok(linked_actions(&actions, &catalog, choices))
    }
}

pub(crate) fn linked_actions(
    actions: &[Action],
    catalog: &ReferenceCatalog<'_>,
    choices: &OptionListId,
) -> LinkedActions {
    let mut linked = LinkedActions::new();
    for action in actions {
        let mut picked: Vec<CollectionItemId> = catalog
            .action_references(action)
            .references
            .into_iter()
            .filter(|reference| {
                !reference.templated && reference.namespace.as_str() == choices.as_str()
            })
            .map(|reference| CollectionItemId::new(reference.value))
            .collect();
        picked.sort();
        picked.dedup();
        for item in picked {
            linked.entry(item).or_default().push(action.name.clone());
        }
    }
    linked
}
