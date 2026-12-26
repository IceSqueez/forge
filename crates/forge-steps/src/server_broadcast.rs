use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{Event, EventPublisher, EventSource};
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::event_payload::PAYLOAD;
use crate::step_messages;
use forge_engine::EVENT_NAME_KEY;

const BROADCAST_KIND_ID: &str = "server.broadcast";
const BROADCAST_EVENT_PREFIX: &str = "broadcast.";

const EVENT_NAME: TextField = TextField {
    key: EVENT_NAME_KEY,
    label: "Event Name",
    editor: TextEditor::Line {
        placeholder: "alert_donation",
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

pub struct ServerBroadcastRunner {
    publisher: Arc<dyn EventPublisher>,
}

impl ServerBroadcastRunner {
    pub fn new(publisher: Arc<dyn EventPublisher>) -> Self {
        Self { publisher }
    }
}

impl StepCatalogEntry for ServerBroadcastRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Server
    }
    fn label(&self) -> &str {
        "Broadcast to Overlay Clients"
    }
    fn summary(&self) -> &str {
        "Push a JSON message to all connected WebSocket clients"
    }
    fn search_text(&self) -> &str {
        "broadcast overlay websocket push event server client message json"
    }
    fn icon_name(&self) -> &str {
        "broadcast"
    }
}

#[async_trait]
impl SubActionRunner for ServerBroadcastRunner {
    fn id(&self) -> &str {
        BROADCAST_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, BROADCAST_KIND_ID);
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
            format!("{BROADCAST_EVENT_PREFIX}{event_name}"),
            payload,
            ctx.parent_event_id,
        ));
        (timer.success(), None)
    }
}
