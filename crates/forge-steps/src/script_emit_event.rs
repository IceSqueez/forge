use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{CUSTOM_EVENT_PREFIX, Event, EventPublisher, EventSource};
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::event_payload::PAYLOAD;
use crate::step_messages;
use forge_engine::EVENT_NAME_KEY;

const EMIT_EVENT_KIND_ID: &str = "script.emit_event";

const EVENT_NAME: TextField = TextField {
    key: EVENT_NAME_KEY,
    label: "Event Name",
    editor: TextEditor::Line {
        placeholder: "my_event",
    },
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&EVENT_NAME, &PAYLOAD]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, serde_json::Value), ConfigProblem> {
    Ok((
        EVENT_NAME.read(config, args)?,
        serde_json::Value::Object(PAYLOAD.read(config, args)?),
    ))
}

pub(crate) struct ScriptEmitEventRunner {
    publisher: Arc<dyn EventPublisher>,
}

impl ScriptEmitEventRunner {
    pub(crate) fn new(publisher: Arc<dyn EventPublisher>) -> Self {
        Self { publisher }
    }
}

impl StepCatalogEntry for ScriptEmitEventRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Scripts
    }
    fn label(&self) -> &str {
        "Emit Custom Event"
    }
    fn summary(&self) -> &str {
        "Publish a named custom event to the bus"
    }
    fn search_text(&self) -> &str {
        "emit publish custom event script rhai bus trigger"
    }
    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait]
impl SubActionRunner for ScriptEmitEventRunner {
    fn id(&self) -> &str {
        EMIT_EVENT_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, EMIT_EVENT_KIND_ID);
        let (event_name, payload) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if event_name.is_empty() {
            return (
                timer.finish(SubActionOutcome::Failed(
                    step_messages::field_required(EVENT_NAME_KEY).into(),
                )),
                None,
            );
        }
        self.publisher.publish(Event::child_of(
            EventSource::Server,
            format!("{CUSTOM_EVENT_PREFIX}{event_name}"),
            payload,
            ctx.parent_event_id,
        ));
        (timer.success(), None)
    }
}
