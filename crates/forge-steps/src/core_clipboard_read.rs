use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, ProducedVariable, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionIo, SubActionRunner, TypedField, VariableField,
};
use forge_types::{
    ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant, VariantKind,
};

use crate::step_messages;
use forge_registry::ClipboardPort;

const DEFAULT_INTO_VAR: &str = "clipboard.text";
const INTO_VAR_KEY: &str = "into_var";

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: DEFAULT_INTO_VAR,
    default: DEFAULT_INTO_VAR,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&INTO_VAR]);

pub(crate) struct CoreClipboardReadRunner {
    clipboard: Arc<dyn ClipboardPort>,
}

impl CoreClipboardReadRunner {
    pub(crate) fn new(clipboard: Arc<dyn ClipboardPort>) -> Self {
        Self { clipboard }
    }
}

impl StepCatalogEntry for CoreClipboardReadRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        "Read Clipboard"
    }
    fn summary(&self) -> &str {
        "Read the system clipboard into a variable"
    }
    fn search_text(&self) -> &str {
        "clipboard read paste text into variable system"
    }
    fn icon_name(&self) -> &str {
        "clipboard-text"
    }
}

#[async_trait]
impl SubActionRunner for CoreClipboardReadRunner {
    fn id(&self) -> &str {
        "core.clipboard.read"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::String),
                label: "Clipboard text".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let into_var = match INTO_VAR.read(config, ctx.arg_stack) {
            Ok(into_var) => into_var,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let clipboard = Arc::clone(&self.clipboard);
        let (outcome, updated_stack) =
            match tokio::task::spawn_blocking(move || clipboard.read()).await {
                Ok(Ok(text)) => {
                    let new_stack = ctx.arg_stack.clone().set(into_var, Variant::String(text));
                    (SubActionOutcome::Success, Some(new_stack))
                }
                Ok(Err(e)) => (
                    SubActionOutcome::Failed(step_messages::system_service_failed(e).into()),
                    None,
                ),
                Err(e) => (
                    SubActionOutcome::Failed(step_messages::task_failed(e).into()),
                    None,
                ),
            };

        (timer.finish(outcome), updated_stack)
    }
}
