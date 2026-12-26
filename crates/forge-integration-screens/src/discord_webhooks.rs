use std::collections::HashSet;
use std::sync::Arc;

use forge_discord::DiscordClient;
use forge_discord::vocabulary::fields::webhook::WEBHOOK_NAME;
use forge_discord::vocabulary::sub_action_ids;
use forge_storage::ActionRepo;
use forge_types::{Action, ActionId};

use crate::discord_failure::discord_failure;
use forge_ui_base::RepoFailure;

pub(crate) struct WebhookRow {
    pub(crate) name: String,
    pub(crate) linked_actions: Vec<String>,
    linked_action_ids: Vec<ActionId>,
}

pub(crate) async fn load_webhooks(
    client: Arc<DiscordClient>,
    actions: Arc<dyn ActionRepo>,
) -> Result<Vec<WebhookRow>, RepoFailure> {
    let names = client.list_webhooks().await.map_err(discord_failure)?;
    let actions = actions.list().await.map_err(RepoFailure::from)?;
    Ok(names
        .into_iter()
        .map(|name| WebhookRow {
            linked_actions: linked_action_names(&actions, &name),
            linked_action_ids: linked_action_ids(&actions, &name),
            name,
        })
        .collect())
}

fn linked_action_names(actions: &[Action], webhook_name: &str) -> Vec<String> {
    actions
        .iter()
        .filter(|action| posts_to(action, webhook_name))
        .map(|action| action.name.clone())
        .collect()
}

fn linked_action_ids(actions: &[Action], webhook_name: &str) -> Vec<ActionId> {
    actions
        .iter()
        .filter(|action| posts_to(action, webhook_name))
        .map(|action| action.id)
        .collect()
}

pub(crate) fn distinct_linked_actions(rows: &[WebhookRow]) -> usize {
    rows.iter()
        .flat_map(|row| row.linked_action_ids.iter())
        .collect::<HashSet<&ActionId>>()
        .len()
}

pub(crate) fn name_is_taken(rows: &[WebhookRow], name: &str) -> bool {
    rows.iter().any(|row| row.name == name)
}

fn posts_to(action: &Action, webhook_name: &str) -> bool {
    action.sub_actions.iter().any(|step| {
        step.kind_id.starts_with(sub_action_ids::PREFIX)
            && step
                .config
                .get(WEBHOOK_NAME)
                .and_then(|value| value.as_str())
                == Some(webhook_name)
    })
}
