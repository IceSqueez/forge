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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::test_support::CapturingPublisher;
    use forge_events::test_support::NullPublisher;
    use forge_types::EventId;
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn cfg(event_name: &str, payload: Variant) -> SubActionConfig {
        let mut c = SubActionConfig::new();
        c.insert(
            "event_name".to_owned(),
            Variant::String(event_name.to_owned()),
        );
        c.insert("payload".to_owned(), payload);
        c
    }

    fn empty_object() -> Variant {
        Variant::Object(BTreeMap::new())
    }

    async fn run(
        config: &SubActionConfig,
        arg_stack: &ArgStack,
        parent: EventId,
    ) -> (Arc<CapturingPublisher>, SubActionOutcome) {
        let recorder = Arc::new(CapturingPublisher::default());
        let runner = ScriptEmitEventRunner::new(recorder.clone());
        let ctx = RunContext::leaf(arg_stack, 0, parent, &NullPublisher);
        let (telemetry, _) = runner.execute(config, &ctx).await;
        (recorder, telemetry.outcome)
    }

    #[tokio::test]
    async fn publishes_one_prefixed_event_from_server_source() {
        let (recorder, outcome) = run(
            &cfg("foo", empty_object()),
            &ArgStack::new(),
            EventId::new(),
        )
        .await;

        let kinds: Vec<_> = recorder
            .events()
            .iter()
            .map(|event| {
                (
                    event.kind.clone(),
                    matches!(event.source, EventSource::Server),
                )
            })
            .collect();
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert_eq!(kinds, vec![("custom.foo".to_owned(), true)]);
    }

    #[tokio::test]
    async fn links_published_event_to_parent_event() {
        let parent = EventId::new();
        let (recorder, _) = run(&cfg("foo", empty_object()), &ArgStack::new(), parent).await;

        assert_eq!(recorder.events()[0].caused_by, Some(parent));
    }

    #[tokio::test]
    async fn event_name_takes_argument_values_before_prefixing() {
        let stack = ArgStack::new().set("who".to_owned(), Variant::String("bar".to_owned()));
        let (recorder, _) = run(&cfg("%who%", empty_object()), &stack, EventId::new()).await;

        assert_eq!(recorder.events()[0].kind, "custom.bar");
    }

    #[tokio::test]
    async fn empty_event_name_fails_without_publishing() {
        let (recorder, outcome) =
            run(&cfg("", empty_object()), &ArgStack::new(), EventId::new()).await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert!(recorder.events().is_empty());
    }

    mod payload {
        use super::*;

        #[tokio::test]
        async fn json_text_is_published_as_plain_json() {
            let payload = Variant::String(r#"{"greeting": "hi", "nested": {"n": 2}}"#.to_owned());
            let (recorder, _) = run(&cfg("foo", payload), &ArgStack::new(), EventId::new()).await;

            assert_eq!(
                recorder.events()[0].payload,
                serde_json::json!({"greeting": "hi", "nested": {"n": 2}})
            );
        }

        #[tokio::test]
        async fn invalid_fails_naming_field_without_publishing() {
            let (recorder, outcome) = run(
                &cfg("foo", Variant::String("[1]".to_owned())),
                &ArgStack::new(),
                EventId::new(),
            )
            .await;

            assert!(
                matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::rejected_field(m) == Some("payload")),
                "{outcome:?}"
            );
            assert!(recorder.events().is_empty());
        }
    }
}
