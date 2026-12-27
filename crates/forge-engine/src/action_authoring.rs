use std::collections::HashSet;
use std::sync::Arc;

use forge_storage::{
    ActionRepo, ActionTelemetry, HistoryRepo, QueueRepo, StorageError, TriggerChanges,
    TriggerInstanceRepo,
};
use forge_types::{
    Action, ActionId, ExecutionContext, SubActionOutcome, TriggerInstance, TriggerInstanceId,
};
use time::OffsetDateTime;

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
pub struct ActionDetail {
    pub action: Action,
    pub trigger_instances: Vec<TriggerInstance>,
    pub sub_action_avg_ms: Vec<Option<u64>>,
    pub last_step_outcomes: Vec<Option<SubActionOutcome>>,
}

const RUN_STATS_WINDOW: time::Duration = time::Duration::DAY;
const DETAIL_HISTORY_RUNS: u32 = 20;

pub struct ActionsService {
    actions: Arc<dyn ActionRepo>,
    queues: Arc<dyn QueueRepo>,
    history: Arc<dyn HistoryRepo>,
    trigger_instances: Arc<dyn TriggerInstanceRepo>,
}

impl ActionsService {
    pub fn new(
        actions: Arc<dyn ActionRepo>,
        queues: Arc<dyn QueueRepo>,
        history: Arc<dyn HistoryRepo>,
        trigger_instances: Arc<dyn TriggerInstanceRepo>,
    ) -> Self {
        Self {
            actions,
            queues,
            history,
            trigger_instances,
        }
    }

    pub async fn list_summaries(&self) -> Result<Vec<ActionSummary>, StorageError> {
        let actions = self.actions.list().await?;
        let all_queues = self.queues.list().await?;
        let since = OffsetDateTime::now_utc() - RUN_STATS_WINDOW;
        let stats = self.history.stats_summary(since).await?;

        let mut summaries = Vec::with_capacity(actions.len());
        for action in actions {
            let queue_name = all_queues
                .iter()
                .find(|q| q.id == action.queue_id)
                .or_else(|| all_queues.iter().find(|q| q.is_default()))
                .map(|q| q.name.clone())
                .unwrap_or_default();

            let runs_24h = stats.get(&action.id).map_or(0, |s| s.runs_24h);

            summaries.push(ActionSummary {
                id: action.id,
                group: action.group.clone(),
                name: action.name,
                enabled: action.enabled,
                sub_action_count: u16::try_from(action.sub_actions.len()).unwrap_or(u16::MAX),
                queue_name,
                runs_24h,
            });
        }
        Ok(summaries)
    }

    pub async fn load_detail(&self, id: ActionId) -> Result<ActionDetail, StorageError> {
        let action = self
            .actions
            .get(id)
            .await?
            .ok_or_else(|| StorageError::NotFound {
                key: id.to_string(),
            })?;
        let trigger_instances = self.trigger_instances.list_for_action(id).await?;
        let recent = self
            .history
            .recent_for_action(id, DETAIL_HISTORY_RUNS)
            .await?;
        let sub_action_avg_ms = compute_sub_action_averages(&recent, action.sub_actions.len());
        let last_step_outcomes = compute_last_step_outcomes(&recent, action.sub_actions.len());

        Ok(ActionDetail {
            action,
            trigger_instances,
            sub_action_avg_ms,
            last_step_outcomes,
        })
    }

    pub async fn recent_runs(
        &self,
        id: ActionId,
        limit: u32,
    ) -> Result<Vec<ExecutionContext>, StorageError> {
        self.history.recent_for_action(id, limit).await
    }

    pub async fn load_telemetry(&self, id: ActionId) -> Result<ActionTelemetry, StorageError> {
        self.actions.telemetry(id).await
    }

    pub async fn list_linkable_triggers(
        &self,
        action_id: ActionId,
    ) -> Result<Vec<TriggerInstance>, StorageError> {
        let linked: HashSet<TriggerInstanceId> = self
            .trigger_instances
            .list_for_action(action_id)
            .await?
            .into_iter()
            .map(|instance| instance.id)
            .collect();
        let available = self
            .trigger_instances
            .list_user_defined()
            .await?
            .into_iter()
            .filter(|instance| !linked.contains(&instance.id))
            .collect();
        Ok(available)
    }

    pub async fn link_trigger_instance(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        self.trigger_instances
            .link_action(action_id, instance_id)
            .await
    }

    pub async fn create_linked_trigger(
        &self,
        action_id: ActionId,
        instance: TriggerInstance,
    ) -> Result<(), StorageError> {
        let instance_id = instance.id;
        self.trigger_instances
            .apply_changes(&TriggerChanges {
                saved: vec![instance],
                linked: vec![(action_id, instance_id)],
                ..TriggerChanges::default()
            })
            .await
    }

    pub async fn unlink_trigger_instance(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
    ) -> Result<(), StorageError> {
        self.trigger_instances
            .unlink_action(action_id, instance_id)
            .await
            .map(|_| ())
    }
}

fn compute_sub_action_averages(
    history: &[forge_types::ExecutionContext],
    sub_action_count: usize,
) -> Vec<Option<u64>> {
    let mut sums: Vec<u64> = vec![0; sub_action_count];
    let mut counts: Vec<u64> = vec![0; sub_action_count];
    for ctx in history {
        for t in &ctx.telemetry {
            if let Some(index) = t.position.top_level().filter(|i| *i < sub_action_count) {
                sums[index] += t.duration_ms;
                counts[index] += 1;
            }
        }
    }
    sums.iter()
        .zip(counts.iter())
        .map(|(s, c)| if *c > 0 { Some(s / c) } else { None })
        .collect()
}

fn compute_last_step_outcomes(
    history: &[forge_types::ExecutionContext],
    sub_action_count: usize,
) -> Vec<Option<forge_types::SubActionOutcome>> {
    let mut outcomes: Vec<Option<forge_types::SubActionOutcome>> = vec![None; sub_action_count];
    if let Some(latest) = history.first() {
        for t in &latest.telemetry {
            if let Some(index) = t.position.top_level().filter(|i| *i < sub_action_count) {
                outcomes[index] = Some(t.outcome.clone());
            }
        }
    }
    outcomes
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use forge_storage::MockActionRepo;
    use forge_storage::MockHistoryRepo;
    use forge_storage::MockQueueRepo;
    use forge_storage::MockTriggerInstanceRepo;
    use forge_types::{
        Action, DEFAULT_QUEUE_ID, ExecutionContext, ExecutionMetadata, ExecutionMode,
        ExecutionOutcome, Queue, QueueId, SubActionOutcome, SubActionTelemetry, UserText,
        VerbatimText,
    };
    use rstest::rstest;

    use super::*;

    fn queue(id: QueueId, name: &str) -> Queue {
        Queue {
            id,
            name: name.to_owned(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        }
    }

    fn nested_step(duration_ms: u64, outcome: SubActionOutcome) -> SubActionTelemetry {
        SubActionTelemetry {
            position: forge_types::StepPosition::Nested,
            ..step(0, duration_ms, outcome)
        }
    }

    fn step(index: usize, duration_ms: u64, outcome: SubActionOutcome) -> SubActionTelemetry {
        SubActionTelemetry {
            position: forge_types::StepPosition::TopLevel(index),
            kind: "core.wait".to_owned(),
            started_at: time::OffsetDateTime::UNIX_EPOCH,
            duration_ms,
            outcome,
            args_in: Default::default(),
            produced: Default::default(),
        }
    }

    fn run(telemetry: Vec<SubActionTelemetry>) -> ExecutionContext {
        ExecutionContext {
            action_id: ActionId::new(),
            metadata: ExecutionMetadata::QuickAction {
                builtin_id: "obs".to_owned(),
                label: "run".to_owned(),
            },
            arg_stack_snapshot: Default::default(),
            started_at: time::OffsetDateTime::UNIX_EPOCH,
            completed_at: None,
            telemetry,
            outcome: ExecutionOutcome::Success,
            data_origin: forge_types::DataOrigin::Unattributed,
        }
    }

    fn failed() -> SubActionOutcome {
        SubActionOutcome::Failed(UserText::Verbatim(VerbatimText::new("boom")))
    }

    fn action(queue_id: QueueId) -> Action {
        Action {
            id: ActionId::new(),
            name: "Greeter".to_owned(),
            group: None,
            queue_id,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: ExecutionMode::Sequential,
            description: None,
            sub_actions: Vec::new(),
        }
    }

    mod sub_action_averages {
        use super::*;

        #[test]
        fn divides_by_runs_step_appeared_in() {
            let history = [
                run(vec![
                    step(0, 10, SubActionOutcome::Success),
                    step(1, 7, SubActionOutcome::Success),
                ]),
                run(vec![step(0, 21, SubActionOutcome::Success)]),
            ];

            assert_eq!(
                compute_sub_action_averages(&history, 3),
                vec![Some(15), Some(7), None]
            );
        }

        #[rstest]
        #[case::nested_row(nested_step(1_000, SubActionOutcome::Success))]
        #[case::deleted_step(step(1, 1_000, SubActionOutcome::Success))]
        fn ignores_row(#[case] ignored: SubActionTelemetry) {
            let history = [run(vec![ignored, step(0, 4, SubActionOutcome::Success)])];

            assert_eq!(compute_sub_action_averages(&history, 1), vec![Some(4)]);
        }

        #[test]
        fn returns_none_when_history_empty() {
            assert_eq!(compute_sub_action_averages(&[], 2), vec![None, None]);
        }
    }

    mod last_step_outcomes {
        use super::*;

        #[test]
        fn come_only_from_newest_run() {
            let history = [
                run(vec![step(0, 1, failed())]),
                run(vec![
                    step(0, 1, SubActionOutcome::Success),
                    step(1, 1, SubActionOutcome::Success),
                ]),
            ];

            assert_eq!(
                compute_last_step_outcomes(&history, 2),
                vec![Some(failed()), None]
            );
        }

        #[rstest]
        #[case::nested_row(nested_step(1, failed()))]
        #[case::deleted_step(step(1, 1, failed()))]
        fn ignores_row(#[case] ignored: SubActionTelemetry) {
            let history = [run(vec![ignored, step(0, 1, SubActionOutcome::Success)])];

            assert_eq!(
                compute_last_step_outcomes(&history, 1),
                vec![Some(SubActionOutcome::Success)]
            );
        }

        #[test]
        fn returns_none_when_history_empty() {
            assert_eq!(compute_last_step_outcomes(&[], 2), vec![None, None]);
        }
    }

    mod list_summaries {
        use super::*;

        #[tokio::test]
        async fn lists_orphaned_action_under_default_queue_by_id() {
            let orphan = action(QueueId::new());
            let mut actions = MockActionRepo::new();
            actions
                .expect_list()
                .returning(move || Ok(vec![orphan.clone()]));
            let mut queues = MockQueueRepo::new();
            queues.expect_list().returning(|| {
                Ok(vec![
                    queue(QueueId::new(), "Default"),
                    queue(DEFAULT_QUEUE_ID, "Main"),
                ])
            });
            let mut history = MockHistoryRepo::new();
            history
                .expect_stats_summary()
                .returning(|_| Ok(HashMap::new()));
            let mut triggers = MockTriggerInstanceRepo::new();
            triggers
                .expect_list_for_action()
                .returning(|_| Ok(Vec::new()));
            triggers
                .expect_instances_by_action()
                .returning(|| Ok(Default::default()));
            let service = ActionsService::new(
                Arc::new(actions),
                Arc::new(queues),
                Arc::new(history),
                Arc::new(triggers),
            );

            let summaries = service.list_summaries().await.unwrap();

            assert_eq!(
                summaries
                    .iter()
                    .map(|s| s.queue_name.as_str())
                    .collect::<Vec<_>>(),
                vec!["Main"]
            );
        }
    }

    mod create_linked_trigger {
        use super::*;

        fn follow_trigger() -> TriggerInstance {
            TriggerInstance {
                id: forge_types::TriggerInstanceId::new(),
                kind_id: "twitch.follow".to_owned(),
                name: "follow".to_owned(),
                overrides: Default::default(),
                enabled: true,
                user_defined: true,
                platform_scope: Default::default(),
                cooldown_secs: 0,
                cooldown_global: true,
                permission_rung: forge_types::PermissionRung::Everyone,
            }
        }

        async fn service_over_store() -> (
            crate::test_support::Sandboxed<Arc<dyn forge_storage::DataProvider>>,
            ActionsService,
        ) {
            let provider = crate::test_support::sandboxed_backend()
                .await
                .map(|backend| Arc::new(backend) as Arc<dyn forge_storage::DataProvider>);
            let service = ActionsService::new(
                provider.action_repo(),
                provider.queue_repo(),
                provider.history_repo(),
                provider.trigger_instance_repo(),
            );
            (provider, service)
        }

        #[tokio::test]
        async fn links_trigger_to_action_in_one_write() {
            let (provider, service) = service_over_store().await;
            let action = action(DEFAULT_QUEUE_ID);
            provider.action_repo().save(&action).await.unwrap();
            let instance = follow_trigger();

            service
                .create_linked_trigger(action.id, instance.clone())
                .await
                .unwrap();

            let linked = provider
                .trigger_instance_repo()
                .actions_using(instance.id)
                .await
                .unwrap();
            assert_eq!(linked, [action.id]);
        }

        #[tokio::test]
        async fn leaves_no_orphan_row_when_link_cannot_land() {
            let (provider, service) = service_over_store().await;
            let instance = follow_trigger();

            let created = service
                .create_linked_trigger(ActionId::new(), instance.clone())
                .await;

            assert!(created.is_err(), "got {created:?}");
            let stored = provider
                .trigger_instance_repo()
                .get(instance.id)
                .await
                .unwrap();
            assert!(stored.is_none());
        }
    }
}
