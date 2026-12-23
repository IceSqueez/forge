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
