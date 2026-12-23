use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::TRIGGER_INSTANCE_OPTIONS_KEY;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, DynamicSelectField, JsonObjectField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField,
};
use forge_storage::{ActionRepo, TriggerInstanceRepo};
use forge_types::{
    ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, TriggerInstanceId, Variant,
};

use super::core_trigger_shared::TRIGGER_INSTANCE_ID_KEY;
use super::event_payload::EMPTY_JSON_OBJECT;
use crate::engine::engine_messages;
use crate::engine::frozen_triggers::FrozenTriggers;
use crate::sub_action_runners::step_messages;
use crate::{QueueAdmission, QueueSchedulerHandle, SchedulerRequest};

const TRIGGER_INSTANCE: DynamicSelectField<TriggerInstanceId> = DynamicSelectField::new(
    TRIGGER_INSTANCE_ID_KEY,
    "Trigger Instance",
    TRIGGER_INSTANCE_OPTIONS_KEY,
);

const OUTPUTS: JsonObjectField = JsonObjectField {
    key: "override_outputs",
    label: "Synthetic Outputs (JSON object)",
    default: EMPTY_JSON_OBJECT,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TRIGGER_INSTANCE, &OUTPUTS]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(TriggerInstanceId, ArgStack), ConfigProblem> {
    Ok((
        TRIGGER_INSTANCE.read(config, args)?,
        synthetic_outputs(OUTPUTS.read(config, args)?)?,
    ))
}

fn synthetic_outputs(
    outputs: serde_json::Map<String, serde_json::Value>,
) -> Result<ArgStack, ConfigProblem> {
    outputs
        .into_iter()
        .try_fold(ArgStack::new(), |stack, (key, value)| {
            Variant::from_plain_json(value)
                .map(|variant| stack.set(key, variant))
                .map_err(|error| {
                    ConfigProblem::field(
                        OUTPUTS.key,
                        ConfigReason::Coded(step_messages::output_not_convertible(error)),
                    )
                })
        })
}

pub(crate) struct CoreTestFireTriggerRunner {
    trigger_instances: Arc<dyn TriggerInstanceRepo>,
    trigger_kinds: FrozenTriggers,
    actions: Arc<dyn ActionRepo>,
    scheduler: QueueSchedulerHandle,
}

impl CoreTestFireTriggerRunner {
    pub(crate) fn new(
        trigger_instances: Arc<dyn TriggerInstanceRepo>,
        trigger_kinds: FrozenTriggers,
        actions: Arc<dyn ActionRepo>,
        scheduler: QueueSchedulerHandle,
    ) -> Self {
        Self {
            trigger_instances,
            trigger_kinds,
            actions,
            scheduler,
        }
    }

    async fn run(
        &self,
        instance_id: TriggerInstanceId,
        synthetic_args: ArgStack,
        ctx: &RunContext<'_>,
    ) -> SubActionOutcome {
        let trigger_kind = match self.trigger_instances.get(instance_id).await {
            Ok(Some(instance)) => instance.kind_id,
            Ok(None) => {
                return SubActionOutcome::Failed(
                    step_messages::unknown_trigger_instance(instance_id).into(),
                );
            }
            Err(e) => {
                return SubActionOutcome::Failed(engine_messages::storage_failed(e).into());
            }
        };

        let synthetic_args = self
            .trigger_kinds
            .with_chat_event(&trigger_kind, synthetic_args);

        let action_ids = match self.trigger_instances.actions_using(instance_id).await {
            Ok(ids) => ids,
            Err(e) => {
                return SubActionOutcome::Failed(engine_messages::storage_failed(e).into());
            }
        };

        for action_id in action_ids {
            let action = match self.actions.get(action_id).await {
                Ok(Some(a)) => a,
                Ok(None) => {
                    tracing::warn!(
                        action = %action_id,
                        trigger = %instance_id,
                        "test trigger skipped a bound action that no longer exists"
                    );
                    continue;
                }
                Err(e) => {
                    return SubActionOutcome::Failed(engine_messages::storage_failed(e).into());
                }
            };
            let req = SchedulerRequest {
                queue_id: action.queue_id,
                action_id,
                trigger_event_id: ctx.parent_event_id,
                trigger_kind: Some(trigger_kind.clone()),
                manual_test: true,
                initial_args: synthetic_args.clone(),
                admission: QueueAdmission::from(&action),
            };
            if let Err(e) = self.scheduler.dispatch(req) {
                return SubActionOutcome::Failed(step_messages::scheduler_failed(e).into());
            }
        }

        SubActionOutcome::Success
    }
}

impl StepCatalogEntry for CoreTestFireTriggerRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Test Trigger"
    }
    fn summary(&self) -> &str {
        "Fire one trigger instance with synthetic outputs to run its actions"
    }
    fn search_text(&self) -> &str {
        "test trigger fire manual simulate synthetic outputs"
    }
    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait]
impl SubActionRunner for CoreTestFireTriggerRunner {
    fn id(&self) -> &str {
        "core.test.fire_trigger"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (instance_id, synthetic_args) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = self.run(instance_id, synthetic_args, ctx).await;
        (timer.finish(outcome), None)
    }
}
