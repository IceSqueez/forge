use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::step_messages;
use forge_registry::ClipboardPort;

const TEXT: TextField = TextField {
    key: "text",
    label: "Text",
    editor: TextEditor::Area,
    default: "",
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TEXT]);

pub(crate) struct CoreClipboardCopyRunner {
    clipboard: Arc<dyn ClipboardPort>,
}

impl CoreClipboardCopyRunner {
    pub(crate) fn new(clipboard: Arc<dyn ClipboardPort>) -> Self {
        Self { clipboard }
    }
}

impl StepCatalogEntry for CoreClipboardCopyRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        "Copy to Clipboard"
    }
    fn summary(&self) -> &str {
        "Copy text to the system clipboard"
    }
    fn search_text(&self) -> &str {
        "clipboard copy text paste system"
    }
    fn icon_name(&self) -> &str {
        "clipboard"
    }
}

#[async_trait]
impl SubActionRunner for CoreClipboardCopyRunner {
    fn id(&self) -> &str {
        "core.clipboard.copy"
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
        let text = match TEXT.read(config, ctx.arg_stack) {
            Ok(text) => text,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let clipboard = Arc::clone(&self.clipboard);
        let outcome = match tokio::task::spawn_blocking(move || clipboard.copy(text)).await {
            Ok(Ok(())) => SubActionOutcome::Success,
            Ok(Err(e)) => SubActionOutcome::Failed(step_messages::system_service_failed(e).into()),
            Err(e) => SubActionOutcome::Failed(step_messages::task_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
