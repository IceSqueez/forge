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

#[cfg(test)]
mod tests {
    use forge_registry::{ReferenceCatalog, TriggerRegistry};

    use super::*;
    use crate::test_support::{action_picking, picking_registry};

    const WEBHOOK_NAMES: &str = "fixture.webhook_names";
    const OTHER_LIST: &str = "fixture.scenes";

    fn linked_over(options_key: &'static str, actions: &[Action]) -> LinkedActions {
        let sub_actions = picking_registry(options_key);
        let triggers = TriggerRegistry::new();
        let catalog = ReferenceCatalog::new(&sub_actions, &triggers);
        linked_actions(actions, &catalog, &OptionListId::new(WEBHOOK_NAMES))
    }

    fn names(linked: &LinkedActions, item: &str) -> Vec<String> {
        linked
            .get(&CollectionItemId::new(item))
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn groups_action_names_under_item_they_pick() {
        let actions = [
            action_picking("Announce", &["alerts"]),
            action_picking("Clip Drop", &["clips"]),
            action_picking("Raid Ping", &["alerts"]),
        ];

        let linked = linked_over(WEBHOOK_NAMES, &actions);

        assert_eq!(names(&linked, "alerts"), ["Announce", "Raid Ping"]);
    }

    #[test]
    fn ignores_picks_from_other_option_list() {
        let actions = [action_picking("Scene Swap", &["alerts"])];

        assert_eq!(linked_over(OTHER_LIST, &actions), LinkedActions::new());
    }

    #[test]
    fn ignores_templated_pick() {
        let actions = [action_picking("Dynamic", &["%hook%"])];

        assert_eq!(linked_over(WEBHOOK_NAMES, &actions), LinkedActions::new());
    }

    #[test]
    fn lists_action_once_when_several_steps_pick_same_item() {
        let actions = [action_picking("Announce", &["alerts", "alerts"])];

        assert_eq!(
            names(&linked_over(WEBHOOK_NAMES, &actions), "alerts"),
            ["Announce"]
        );
    }

    #[test]
    fn lists_action_under_each_item_it_picks() {
        let actions = [action_picking("Announce", &["alerts", "clips"])];

        let linked = linked_over(WEBHOOK_NAMES, &actions);

        assert_eq!(
            (names(&linked, "alerts"), names(&linked, "clips")),
            (vec!["Announce".to_owned()], vec!["Announce".to_owned()])
        );
    }

    #[test]
    fn keeps_same_named_actions_apart() {
        let actions = [
            action_picking("Alert", &["alerts"]),
            action_picking("Alert", &["alerts"]),
        ];

        assert_eq!(
            names(&linked_over(WEBHOOK_NAMES, &actions), "alerts"),
            ["Alert", "Alert"]
        );
    }
}
