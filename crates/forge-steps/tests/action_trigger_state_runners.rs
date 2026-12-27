#![expect(clippy::unwrap_used, reason = "test fixtures")]
use forge_events::test_support::NullPublisher;
use forge_storage::test_support::MemoryActions;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use forge_registry::{RunContext, SubActionRunner};
use forge_steps::{CoreActionStateRunner, CoreTriggerStateRunner};
use forge_storage::{ActionRepo, StorageError, TriggerInstanceRepo};
use forge_types::{
    Action, ActionId, ArgStack, EventId, PermissionRung, QueueId, SubActionConfig,
    SubActionOutcome, TriggerInstance, TriggerInstanceId, Variant,
};

struct MockTriggerInstanceRepo {
    map: Mutex<HashMap<TriggerInstanceId, TriggerInstance>>,
    writes: AtomicUsize,
    fail_writes: bool,
}

impl MockTriggerInstanceRepo {
    fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            writes: AtomicUsize::new(0),
            fail_writes: false,
        }
    }

    fn failing() -> Self {
        Self {
            fail_writes: true,
            ..Self::new()
        }
    }

    fn seed(&self, instance: TriggerInstance) {
        self.map.lock().unwrap().insert(instance.id, instance);
    }

    fn enabled_of(&self, id: TriggerInstanceId) -> Option<bool> {
        self.map.lock().unwrap().get(&id).map(|i| i.enabled)
    }

    fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl TriggerInstanceRepo for MockTriggerInstanceRepo {
    async fn list_all(&self) -> Result<Vec<TriggerInstance>, StorageError> {
        Ok(self.map.lock().unwrap().values().cloned().collect())
    }
    async fn list_user_defined(&self) -> Result<Vec<TriggerInstance>, StorageError> {
        Ok(vec![])
    }
    async fn list_for_action(
        &self,
        _action_id: ActionId,
    ) -> Result<Vec<TriggerInstance>, StorageError> {
        Ok(vec![])
    }
    async fn actions_using(
        &self,
        _instance_id: TriggerInstanceId,
    ) -> Result<Vec<ActionId>, StorageError> {
        Ok(vec![])
    }
    async fn link_action(
        &self,
        _action_id: ActionId,
        _instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn link_action_at(
        &self,
        _action_id: ActionId,
        _instance_id: TriggerInstanceId,
        _position: i64,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn unlink_action(
        &self,
        _action_id: ActionId,
        _instance_id: TriggerInstanceId,
    ) -> Result<bool, StorageError> {
        Ok(false)
    }
    async fn get(&self, id: TriggerInstanceId) -> Result<Option<TriggerInstance>, StorageError> {
        Ok(self.map.lock().unwrap().get(&id).cloned())
    }
    async fn save(&self, instance: &TriggerInstance) -> Result<(), StorageError> {
        self.map
            .lock()
            .unwrap()
            .insert(instance.id, instance.clone());
        Ok(())
    }
    async fn delete(&self, id: TriggerInstanceId) -> Result<bool, StorageError> {
        Ok(self.map.lock().unwrap().remove(&id).is_some())
    }
    async fn upsert_default(
        &self,
        _kind_id: &str,
        _name: &str,
    ) -> Result<TriggerInstanceId, StorageError> {
        Err(StorageError::NotFound {
            key: "upsert_default unused".to_owned(),
        })
    }
    async fn set_enabled(
        &self,
        id: TriggerInstanceId,
        enabled: bool,
    ) -> Result<bool, StorageError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail_writes {
            return Err(StorageError::Connection {
                reason: "forced write failure".to_owned(),
            });
        }
        Ok(self
            .map
            .lock()
            .unwrap()
            .get_mut(&id)
            .map(|instance| instance.enabled = enabled)
            .is_some())
    }

    async fn count_of_kinds(
        &self,
        kind_ids: &[String],
    ) -> Result<usize, forge_storage::StorageError> {
        Ok(forge_storage::TriggerInstanceRepo::list_all(self)
            .await?
            .iter()
            .filter(|instance| kind_ids.contains(&instance.kind_id))
            .count())
    }

    async fn instances_by_action(
        &self,
    ) -> Result<
        std::collections::HashMap<forge_types::ActionId, Vec<forge_types::TriggerInstance>>,
        forge_storage::StorageError,
    > {
        Ok(Default::default())
    }

    async fn actions_by_instance(
        &self,
    ) -> Result<
        std::collections::HashMap<forge_types::TriggerInstanceId, Vec<forge_types::ActionId>>,
        forge_storage::StorageError,
    > {
        Ok(Default::default())
    }

    async fn apply_changes(
        &self,
        _changes: &forge_storage::TriggerChanges,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn commit_overlay_wiring(
        &self,
        _wiring: &forge_storage::TriggerWiring,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn set_all_enabled(
        &self,
        _ids: &[forge_types::TriggerInstanceId],
        _enabled: bool,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn toggle_enabled(
        &self,
        id: forge_types::TriggerInstanceId,
    ) -> Result<Option<bool>, forge_storage::StorageError> {
        let Some(instance) = self.get(id).await? else {
            return Ok(None);
        };
        self.set_enabled(id, !instance.enabled).await?;
        Ok(Some(!instance.enabled))
    }

    async fn archive(
        &self,
        _id: forge_types::TriggerInstanceId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(
        &self,
        _id: forge_types::TriggerInstanceId,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(
        &self,
    ) -> Result<Vec<forge_types::TriggerInstance>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

fn make_action(enabled: bool) -> Action {
    Action {
        enabled,
        ..forge_test_support::sequential_action(ActionId::new(), "act", QueueId::new(), vec![])
    }
}

fn make_instance(enabled: bool) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "test.kind".to_owned(),
        name: "trig".to_owned(),
        overrides: BTreeMap::new(),
        enabled,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

fn action_cfg(id: &str) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert("action_id".to_owned(), Variant::String(id.to_owned()));
    c
}

fn trigger_cfg(id: &str) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    c.insert(
        "trigger_instance_id".to_owned(),
        Variant::String(id.to_owned()),
    );
    c
}

fn as_action_repo(repo: &Arc<MemoryActions>) -> Arc<dyn ActionRepo> {
    repo.clone()
}

fn as_trigger_repo(repo: &Arc<MockTriggerInstanceRepo>) -> Arc<dyn TriggerInstanceRepo> {
    repo.clone()
}

async fn run(runner: &dyn SubActionRunner, config: &SubActionConfig) -> SubActionOutcome {
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
    runner.execute(config, &ctx).await.0.outcome
}

#[derive(Clone, Copy)]
enum Op {
    Enable,
    Disable,
    Toggle,
}

fn action_runner(op: Op, repo: &Arc<MemoryActions>) -> Box<dyn SubActionRunner> {
    let repo = as_action_repo(repo);
    match op {
        Op::Enable => Box::new(CoreActionStateRunner::enable(repo)),
        Op::Disable => Box::new(CoreActionStateRunner::disable(repo)),
        Op::Toggle => Box::new(CoreActionStateRunner::toggle(repo)),
    }
}

fn trigger_runner(op: Op, repo: &Arc<MockTriggerInstanceRepo>) -> Box<dyn SubActionRunner> {
    let repo = as_trigger_repo(repo);
    match op {
        Op::Enable => Box::new(CoreTriggerStateRunner::enable(repo)),
        Op::Disable => Box::new(CoreTriggerStateRunner::disable(repo)),
        Op::Toggle => Box::new(CoreTriggerStateRunner::toggle(repo)),
    }
}

mod action_state {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::enable_forces_on(Op::Enable, false, true)]
    #[case::disable_forces_off(Op::Disable, true, false)]
    #[case::toggle_flips_on_to_off(Op::Toggle, true, false)]
    #[case::toggle_flips_off_to_on(Op::Toggle, false, true)]
    #[tokio::test]
    async fn sets_persisted_flag(#[case] op: Op, #[case] start: bool, #[case] expected: bool) {
        let repo = Arc::new(MemoryActions::default());
        let action = make_action(start);
        let id = action.id;
        repo.seed(action);

        let outcome = run(&*action_runner(op, &repo), &action_cfg(&id.to_string())).await;

        assert!(matches!(outcome, SubActionOutcome::Success));
        assert_eq!(repo.enabled_of(id), Some(expected));
    }

    #[rstest]
    #[case::enable(Op::Enable)]
    #[case::disable(Op::Disable)]
    #[case::toggle(Op::Toggle)]
    #[tokio::test]
    async fn unknown_id_fails_without_writing(#[case] op: Op) {
        let repo = Arc::new(MemoryActions::default());

        let outcome = run(
            &*action_runner(op, &repo),
            &action_cfg(&ActionId::new().to_string()),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert_eq!(repo.write_count(), 0);
    }

    #[tokio::test]
    async fn failed_save_fails_step() {
        let repo = Arc::new(MemoryActions::failing());
        let action = make_action(false);
        let id = action.id;
        repo.seed(action);

        let outcome = run(
            &*action_runner(Op::Enable, &repo),
            &action_cfg(&id.to_string()),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
    }
}

mod trigger_state {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::enable_forces_on(Op::Enable, false, true)]
    #[case::disable_forces_off(Op::Disable, true, false)]
    #[case::toggle_flips_on_to_off(Op::Toggle, true, false)]
    #[case::toggle_flips_off_to_on(Op::Toggle, false, true)]
    #[tokio::test]
    async fn sets_persisted_flag(#[case] op: Op, #[case] start: bool, #[case] expected: bool) {
        let repo = Arc::new(MockTriggerInstanceRepo::new());
        let instance = make_instance(start);
        let id = instance.id;
        repo.seed(instance);

        let outcome = run(&*trigger_runner(op, &repo), &trigger_cfg(&id.to_string())).await;

        assert!(matches!(outcome, SubActionOutcome::Success));
        assert_eq!(repo.enabled_of(id), Some(expected));
    }

    #[tokio::test]
    async fn toggle_of_unknown_id_fails_without_writing() {
        let repo = Arc::new(MockTriggerInstanceRepo::new());

        let outcome = run(
            &*trigger_runner(Op::Toggle, &repo),
            &trigger_cfg(&TriggerInstanceId::new().to_string()),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert_eq!(repo.write_count(), 0);
    }

    #[rstest]
    #[case::enable(Op::Enable)]
    #[case::disable(Op::Disable)]
    #[tokio::test]
    async fn forcing_unknown_id_fails_without_materializing_it(#[case] op: Op) {
        let repo = Arc::new(MockTriggerInstanceRepo::new());
        let missing = TriggerInstanceId::new();

        let outcome = run(
            &*trigger_runner(op, &repo),
            &trigger_cfg(&missing.to_string()),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert!(repo.enabled_of(missing).is_none());
    }

    #[tokio::test]
    async fn failed_write_fails_step() {
        let repo = Arc::new(MockTriggerInstanceRepo::failing());
        let instance = make_instance(false);
        let id = instance.id;
        repo.seed(instance);

        let outcome = run(
            &*trigger_runner(Op::Enable, &repo),
            &trigger_cfg(&id.to_string()),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
    }
}

mod unparseable_id {
    use super::*;
    use rstest::rstest;

    const SENTINEL: &str = "not-a-ulid-a-viewer-typed-this";

    #[rstest]
    #[case::action_enable("core.action.enable", Op::Enable)]
    #[case::action_disable("core.action.disable", Op::Disable)]
    #[case::action_toggle("core.action.toggle", Op::Toggle)]
    #[tokio::test]
    async fn action_step_fails_naming_field_without_writing(#[case] kind: &str, #[case] op: Op) {
        let repo = Arc::new(MemoryActions::default());

        let outcome = run(&*action_runner(op, &repo), &action_cfg(SENTINEL)).await;

        assert_eq!(
            outcome,
            SubActionOutcome::Failed(forge_registry::plain_field_problem(
                kind,
                "action_id",
                "config.unknown_entry"
            ))
        );
        assert_eq!(repo.write_count(), 0);
    }

    #[rstest]
    #[case::trigger_enable("core.trigger.enable", Op::Enable)]
    #[case::trigger_disable("core.trigger.disable", Op::Disable)]
    #[case::trigger_toggle("core.trigger.toggle", Op::Toggle)]
    #[tokio::test]
    async fn trigger_step_fails_naming_field_without_writing(#[case] kind: &str, #[case] op: Op) {
        let repo = Arc::new(MockTriggerInstanceRepo::new());

        let outcome = run(&*trigger_runner(op, &repo), &trigger_cfg(SENTINEL)).await;

        assert_eq!(
            outcome,
            SubActionOutcome::Failed(forge_registry::plain_field_problem(
                kind,
                "trigger_instance_id",
                "config.unknown_entry"
            ))
        );
        assert_eq!(repo.write_count(), 0);
    }
}
