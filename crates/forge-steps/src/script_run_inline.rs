use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource, ScriptFailed, ScriptStarted, TypedEvent};
use forge_registry::{
    CodeField, CodeKind, CodeLanguage, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_script::{ScriptCapabilities, ScriptGlobals, ScriptSession};
use forge_storage::{GlobalsRepo, SettingsRepo};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};
use time::OffsetDateTime;

use crate::step_messages;
use forge_engine::{RuntimeScriptGlobals, SchedulingContext, ScriptCatalog};

pub(crate) const SCRIPT_PANIC_ERROR_TYPE: &str = "panic";

const INLINE_SCRIPT_KIND_ID: &str = "script.run.inline";

const BODY: CodeField = CodeField {
    key: "body",
    label: "Script Body",
    language: CodeLanguage::Rhai,
    kind: CodeKind::Script,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&BODY]);

pub struct ScriptRunInlineRunner {
    registry: Arc<ScriptCatalog>,
    globals: Arc<dyn ScriptGlobals>,
    publisher: Arc<dyn EventPublisher>,
    settings: Arc<dyn SettingsRepo>,
}

impl ScriptRunInlineRunner {
    pub fn new(
        registry: Arc<ScriptCatalog>,
        globals: Arc<dyn GlobalsRepo>,
        publisher: Arc<dyn EventPublisher>,
        settings: Arc<dyn SettingsRepo>,
    ) -> Self {
        Self {
            registry,
            globals: Arc::new(RuntimeScriptGlobals::new(globals, Arc::clone(&publisher))),
            publisher,
            settings,
        }
    }
}

impl StepCatalogEntry for ScriptRunInlineRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Scripts
    }
    fn label(&self) -> &str {
        "Run Inline Script"
    }
    fn summary(&self) -> &str {
        "Execute a rhai script snippet embedded directly in the config"
    }
    fn search_text(&self) -> &str {
        "run script inline execute rhai code snippet"
    }
    fn icon_name(&self) -> &str {
        "code"
    }
}

#[async_trait]
impl SubActionRunner for ScriptRunInlineRunner {
    fn id(&self) -> &str {
        INLINE_SCRIPT_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let body = match BODY.read(config, ctx.arg_stack) {
            Ok(body) => body,
            Err(problem) => {
                return (
                    StepTimer::start(ctx, self.id()).invalid_config(&problem),
                    None,
                );
            }
        };
        let started_at = OffsetDateTime::now_utc();
        let wall_start = Instant::now();

        let parent_event_id = ctx.parent_event_id;
        let session = ScriptSession::open(
            self.settings.as_ref(),
            Arc::clone(&self.publisher),
            Arc::clone(&self.globals),
            parent_event_id,
            ScriptCapabilities {
                speak: self.registry.speak_requester(),
                integrations: ctx.executor.integration_availability(),
                latest_values: self.registry.latest_values(),
                scheduler: self
                    .registry
                    .action_scheduler(SchedulingContext::of_run(ctx)),
            },
        )
        .await;
        let arg_stack_clone = ctx.arg_stack.clone();

        let exec_event = ScriptStarted {
            script_id: None,
            script_name: None,
            is_inline: true,
        }
        .into_event(EventSource::Rhai, Some(parent_event_id));
        let script_event_id = exec_event.id;
        self.publisher.publish(exec_event);

        let exec_result = session.run_discarding_value(body, arg_stack_clone).await;

        let duration_ms = u64::try_from(wall_start.elapsed().as_millis()).unwrap_or(u64::MAX);

        let outcome = match exec_result {
            Ok(Ok(_)) => SubActionOutcome::Success,
            Ok(Err(script_err)) => {
                let message = format!("inline script failed: {script_err}");
                ScriptFailed {
                    script_id: None,
                    script_name: None,
                    is_inline: true,
                    error_type: script_err.error_type().to_owned(),
                    message: message.clone(),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                SubActionOutcome::Failed(step_messages::inline_script_failed(&script_err).into())
            }
            Err(join_err) => {
                ScriptFailed {
                    script_id: None,
                    script_name: None,
                    is_inline: true,
                    error_type: SCRIPT_PANIC_ERROR_TYPE.to_owned(),
                    message: format!("script task panicked: {join_err}"),
                }
                .publish(
                    self.publisher.as_ref(),
                    EventSource::Rhai,
                    Some(script_event_id),
                );
                SubActionOutcome::Failed(step_messages::script_panicked(join_err).into())
            }
        };

        (
            SubActionTelemetry {
                args_in: ::std::collections::BTreeMap::new(),
                produced: ::std::collections::BTreeMap::new(),
                kind: INLINE_SCRIPT_KIND_ID.to_owned(),
                started_at,
                duration_ms,
                outcome,
                position: forge_types::StepPosition::TopLevel(ctx.index),
            },
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step_messages;
    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_engine::ScriptCatalog;
    use forge_events::Event;
    use forge_events::EventPublisher;
    use forge_storage::DataProvider;
    use forge_storage::write_setting;
    use forge_storage_sqlite::SqliteBackend;
    use forge_test_support::detail_of;
    use forge_test_support::failure_message;
    use forge_types::EventId;
    use forge_types::Variant;
    use rstest::rstest;

    async fn make_backend() -> Sandboxed<Arc<SqliteBackend>> {
        let backend = sandboxed_backend().await.map(Arc::new);
        write_setting(
            backend.settings_repo().as_ref(),
            &forge_script::settings::TIMEOUT_MS,
            &10_000,
        )
        .await
        .unwrap();
        write_setting(
            backend.settings_repo().as_ref(),
            &forge_script::settings::OP_LIMIT,
            &1_000,
        )
        .await
        .unwrap();
        backend
    }

    async fn run_inline(body: &str) -> (SubActionOutcome, Option<Event>, Option<Event>) {
        run_inline_on(make_backend().await, body).await
    }

    async fn run_inline_on(
        backend: Sandboxed<Arc<SqliteBackend>>,
        body: &str,
    ) -> (SubActionOutcome, Option<Event>, Option<Event>) {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let publisher: Arc<dyn EventPublisher> = Arc::clone(&bus) as Arc<dyn EventPublisher>;
        let runner = ScriptRunInlineRunner::new(
            Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
            backend.globals_repo(),
            publisher,
            backend.settings_repo(),
        );

        let mut config = runner.default_config();
        config.insert("body".to_owned(), Variant::String(body.to_owned()));

        let mut sub = bus.subscribe();
        let arg_stack = ArgStack::default();
        let dummy_pub: Arc<dyn EventPublisher> = Arc::clone(&bus) as Arc<dyn EventPublisher>;
        let ctx =
            forge_registry::RunContext::leaf(&arg_stack, 0, EventId::new(), dummy_pub.as_ref());

        let (telemetry, _) = runner.execute(&config, &ctx).await;

        let mut exec = None;
        let mut error = None;
        while let Ok(Some(ev)) = sub.try_recv() {
            match ev.kind.as_str() {
                "script.exec" => exec = Some(ev),
                "script.error" => error = Some(ev),
                _ => {}
            }
        }
        (telemetry.outcome, exec, error)
    }

    mod http_module {
        use super::*;

        #[tokio::test]
        async fn denied_domain_fails_step_with_sandbox_reason() {
            let (outcome, _, _) = run_inline(r#"forge::http::get("https://nope.invalid")"#).await;

            let msg = failure_message(&outcome);
            assert_eq!(msg.code(), &step_messages::INLINE_SCRIPT_FAILED);
            assert!(
                detail_of(msg).is_some_and(|d| d.contains("domain not allowed")),
                "{msg:?}"
            );
        }

        #[tokio::test]
        async fn allowlisted_server_is_reached_inside_runtime() {
            let server = wiremock::MockServer::start().await;
            wiremock::Mock::given(wiremock::matchers::any())
                .respond_with(
                    wiremock::ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_string("pong"),
                )
                .mount(&server)
                .await;
            let backend = make_backend().await;
            write_setting(
                backend.settings_repo().as_ref(),
                &forge_script::settings::HTTP_ALLOWED_DOMAINS,
                &vec![server.address().ip().to_string()],
            )
            .await
            .unwrap();
            write_setting(
                backend.settings_repo().as_ref(),
                &forge_script::settings::HTTP_ALLOW_LOCAL,
                &true,
            )
            .await
            .unwrap();
            let body = format!(
                r#"let r = forge::http::get("{}/ping"); if r.body != "pong" {{ throw "bad body"; }}"#,
                server.uri()
            );

            let (outcome, _, error) = run_inline_on(backend, &body).await;

            assert_eq!(outcome, SubActionOutcome::Success, "{error:?}");
        }
    }

    mod events {
        use super::*;

        async fn failing_run_event(kind: &str) -> Event {
            let (_, exec, error) = run_inline("throw \"boom\";").await;
            match kind {
                "exec" => exec.expect("inline run must emit script.exec"),
                _ => error.expect("failing inline run must emit script.error"),
            }
        }

        #[rstest]
        #[case::exec("exec")]
        #[case::error("error")]
        #[tokio::test]
        async fn carry_null_script_identity(#[case] kind: &str) {
            let payload = failing_run_event(kind).await.payload;
            assert!(
                payload["script_id"].is_null() && payload["script_name"].is_null(),
                "{payload}"
            );
        }

        #[rstest]
        #[case::exec("exec")]
        #[case::error("error")]
        #[tokio::test]
        async fn flag_inline_run(#[case] kind: &str) {
            let payload = failing_run_event(kind).await.payload;
            assert_eq!(payload["is_inline"].as_bool(), Some(true));
        }
    }

    mod failure {
        use super::*;

        const SECRET: &str = "sk-live-0123456789";

        fn body(kind: &str) -> String {
            match kind {
                "runtime" => format!("let token = \"{SECRET}\"; let x = 1 / 0;"),
                "syntax" => format!("let token = \"{SECRET}\"; @@@"),
                _ => format!("let token = \"{SECRET}\"; loop {{}}"),
            }
        }

        #[rstest]
        #[case::runtime("runtime")]
        #[case::syntax("syntax")]
        #[case::ops_exceeded("ops_exceeded")]
        #[tokio::test]
        async fn error_event_reports_error_type(#[case] kind: &str) {
            let (_, _, error) = run_inline(&body(kind)).await;
            let payload = error
                .expect("failing inline run must emit script.error")
                .payload;
            assert_eq!(payload["error_type"].as_str(), Some(kind));
        }

        #[rstest]
        #[case::runtime("runtime")]
        #[case::syntax("syntax")]
        #[case::ops_exceeded("ops_exceeded")]
        #[tokio::test]
        async fn step_message_omits_script_body(#[case] kind: &str) {
            let (outcome, _, _) = run_inline(&body(kind)).await;
            let message = failure_message(&outcome);
            assert_eq!(message.code(), &step_messages::INLINE_SCRIPT_FAILED);
            assert!(
                !serde_json::to_string(message).unwrap().contains(SECRET),
                "{message:?}"
            );
        }

        #[rstest]
        #[case::runtime("runtime")]
        #[case::syntax("syntax")]
        #[case::ops_exceeded("ops_exceeded")]
        #[tokio::test]
        async fn error_event_omits_script_body(#[case] kind: &str) {
            let (_, _, error) = run_inline(&body(kind)).await;
            let payload = error
                .expect("failing inline run must emit script.error")
                .payload;
            assert!(!payload.to_string().contains(SECRET), "{payload}");
        }
    }
}
