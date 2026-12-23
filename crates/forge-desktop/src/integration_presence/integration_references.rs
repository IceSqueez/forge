use std::collections::HashMap;

use forge_registry::{IntegrationReferences, SubActionRegistry, TriggerRegistry, tally_references};
use forge_storage::{DataProvider, StorageError};
use forge_types::{Action, IntegrationId, TriggerInstance};

use crate::integration_presence::integration_switch::category_members;

pub(crate) async fn load_references(
    backend: &dyn DataProvider,
    sub_actions: &SubActionRegistry,
    triggers: &TriggerRegistry,
) -> Result<HashMap<IntegrationId, IntegrationReferences>, StorageError> {
    let (actions, wired) = wired_triggers(backend).await?;
    Ok(tally_references(
        &actions,
        &wired,
        sub_actions,
        triggers,
        &category_members,
    ))
}

async fn wired_triggers(
    backend: &dyn DataProvider,
) -> Result<(Vec<Action>, Vec<TriggerInstance>), StorageError> {
    let actions = backend.action_repo().list().await?;
    let instances = backend.trigger_instance_repo();
    let links = instances.actions_by_instance().await?;
    let wired = instances
        .list_all()
        .await?
        .into_iter()
        .filter(|instance| links.contains_key(&instance.id))
        .collect();
    Ok((actions, wired))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::test_support::{link, sandboxed_provider, seed_action, seed_trigger};

    const TWITCH_CHAT: &str = "twitch.chat";

    #[tokio::test]
    async fn only_triggers_wired_to_an_action_are_counted_each_once() {
        let storage = sandboxed_provider().await;
        let first = seed_action(&storage, "Scene", Vec::new()).await;
        let second = seed_action(&storage, "Alert", Vec::new()).await;
        let shared = seed_trigger(&storage, TWITCH_CHAT).await;
        let single = seed_trigger(&storage, TWITCH_CHAT).await;
        seed_trigger(&storage, TWITCH_CHAT).await;
        link(&storage, first, shared).await;
        link(&storage, second, shared).await;
        link(&storage, second, single).await;

        let (_, wired) = wired_triggers(storage.as_ref()).await.unwrap();

        let ids: Vec<forge_types::TriggerInstanceId> =
            wired.iter().map(|instance| instance.id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(
            ids.into_iter().collect::<HashSet<_>>(),
            HashSet::from([shared, single])
        );
    }
}
