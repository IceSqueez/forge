use forge_types::{Action, ActionId, SubActionOutcome, TriggerInstance};

#[derive(Debug, Clone)]
pub struct ActionSummary {
    pub id: ActionId,
    pub name: String,
    pub enabled: bool,
    pub sub_action_count: u16,
    pub group: Option<String>,
    pub queue_name: String,
    pub runs_24h: u32,
}

#[derive(Debug, Clone)]
pub struct OverlayFeed {
    pub action_id: ActionId,
    pub action_name: String,
    pub action_enabled: bool,
    pub triggers: Vec<TriggerInstance>,
}

#[derive(Debug, Clone)]
pub struct ActionDetail {
    pub action: Action,
    pub trigger_instances: Vec<TriggerInstance>,
    pub sub_action_avg_ms: Vec<Option<u64>>,
    pub last_step_outcomes: Vec<Option<SubActionOutcome>>,
}
