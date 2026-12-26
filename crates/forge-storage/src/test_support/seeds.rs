#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::sync::Arc;

use forge_types::{
    Action, ActionId, ClipId, DEFAULT_QUEUE_ID, ExecutionMode, OutputDevice, QueueId,
    SubActionStep, TriggerConfig, TriggerInstance, TriggerInstanceId,
};
use time::OffsetDateTime;

use crate::{DataProvider, StoredClip};

async fn default_queue(backend: &Arc<dyn DataProvider>) -> QueueId {
    backend
        .queue_repo()
        .get(DEFAULT_QUEUE_ID)
        .await
        .unwrap()
        .expect("migrations seed the default queue")
        .id
}

pub async fn seed_action(
    backend: &Arc<dyn DataProvider>,
    name: &str,
    steps: Vec<SubActionStep>,
) -> ActionId {
    let action = Action {
        id: ActionId::new(),
        name: name.to_owned(),
        group: None,
        queue_id: default_queue(backend).await,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        sub_actions: steps,
    };
    backend.action_repo().save(&action).await.unwrap();
    action.id
}

pub async fn seed_trigger(backend: &Arc<dyn DataProvider>, kind_id: &str) -> TriggerInstanceId {
    let instance = TriggerInstance::new_user_defined(kind_id, kind_id, TriggerConfig::new());
    backend
        .trigger_instance_repo()
        .save(&instance)
        .await
        .unwrap();
    instance.id
}

pub async fn link(backend: &Arc<dyn DataProvider>, action: ActionId, trigger: TriggerInstanceId) {
    backend
        .trigger_instance_repo()
        .link_action(action, trigger)
        .await
        .unwrap();
}

pub fn stored_clip(name: &str, hotkey: Option<&str>) -> StoredClip {
    StoredClip {
        id: ClipId::new(),
        name: name.to_owned(),
        file_path: format!("/clips/{name}.wav").into(),
        volume: 1.0,
        output_device: OutputDevice::Default,
        hotkey: hotkey.map(str::to_owned),
        created_at: OffsetDateTime::now_utc(),
        category: String::new(),
        loop_playback: false,
        duration_secs: None,
        builtin_id: None,
    }
}

pub fn trigger_of(kind_id: &str) -> TriggerInstance {
    TriggerInstance::new_user_defined(kind_id, kind_id, TriggerConfig::new())
}
