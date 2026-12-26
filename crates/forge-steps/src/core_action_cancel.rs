use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::ACTION_OPTIONS_KEY;
use forge_registry::{
    BlankableSelectField, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField,
};
use forge_types::{ActionId, ArgStack, SubActionConfig, SubActionTelemetry, Variant};

use crate::core_action_shared::ACTION_ID_KEY;
use crate::step_messages;
use forge_engine::ActionCancelRegistry;

const ACTION: BlankableSelectField<ActionId> =
    BlankableSelectField::new(ACTION_ID_KEY, "Action", ACTION_OPTIONS_KEY);

const CONFIG: ConfigSpec = ConfigSpec::new(&[&ACTION]);

pub struct CoreActionCancelRunner {
    cancel_registry: Arc<ActionCancelRegistry>,
}

impl CoreActionCancelRunner {
    pub fn new(cancel_registry: Arc<ActionCancelRegistry>) -> Self {
        Self { cancel_registry }
    }

    fn cancel(&self, action_id: Option<ActionId>) {
        match action_id {
            Some(action_id) => {
                self.cancel_registry.cancel(action_id);
            }
            None => {
                self.cancel_registry.cancel_all();
            }
        }
    }
}

fn names_an_action(config: &SubActionConfig) -> bool {
    config
        .get(ACTION_ID_KEY)
        .and_then(Variant::as_str)
        .is_some_and(|template| !template.trim().is_empty())
}

impl StepCatalogEntry for CoreActionCancelRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Cancel Action"
    }
    fn summary(&self) -> &str {
        "Stop in-flight runs of an action (or all running actions)"
    }
    fn search_text(&self) -> &str {
        "cancel action stop abort kill running"
    }
    fn icon_name(&self) -> &str {
        "octagon-x"
    }
}

#[async_trait]
impl SubActionRunner for CoreActionCancelRunner {
    fn id(&self) -> &str {
        "core.action.cancel"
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
        match ACTION.read(config, ctx.arg_stack) {
            Ok(None) if names_an_action(config) => (
                timer.failed(step_messages::field_required(ACTION_ID_KEY).into()),
                None,
            ),
            Ok(action_id) => {
                self.cancel(action_id);
                (timer.success(), None)
            }
            Err(problem) => (timer.invalid_config(&problem), None),
        }
    }
}
