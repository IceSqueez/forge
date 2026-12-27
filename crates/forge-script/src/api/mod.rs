mod chat;
mod clock;
mod globals;
mod http;
mod latest;
mod tts;

use chat::build_chat_module;
use clock::build_time_module;
use globals::build_globals_module;
use http::build_http_module;
use latest::build_latest_module;
use tts::build_tts_module;

use crate::error::ScriptError;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use forge_events::{
    ChatSendRequest, EventPublisher, EventSource, ScriptHttpCall, ScriptHttpMethod, ScriptLogLevel,
    ScriptLogged, TypedEvent,
};
use forge_platform_core::{PlatformError, SenderPreference};
use forge_types::{
    EventId, IntegrationAvailability, IntegrationId, LatestScope, LatestValueReader, MessageRef,
    NO_CHAT_PLATFORM_ENABLED, NO_WHISPER_PLATFORM_ENABLED, SCRIPT_LOG_TARGET, ScriptId,
    integration_disabled_message, resolve_chat_target, whispers_unsupported_message,
};
use rhai::{EvalAltResult, ImmutableString, Module, Position};
use tokio::runtime::Handle;

use crate::catalog::MethodDescriptor;
use crate::coded_text::coded_text;
use crate::convert::{dynamic_to_variant, variant_to_dynamic};
use crate::globals_port::{GlobalDeletion, ScriptGlobals};
use crate::http_client::{HttpResponse, ScriptHttpClient};
use crate::registration::{ApiModule, ScriptFn};
use crate::schedule::ActionScheduler;
use crate::schedule_api::build_schedule_module;
use crate::wall_budget::SandboxClock;

const MAX_SLEEP_MS: u64 = 5_000;
const SENDER_DOC: &str =
    "sender is \"default\", \"streamer\" or \"bot\"; any other value is a script error.";
const TARGET_DOC: &str = "target is a platform name; an empty target sends to every enabled platform. A refused send fails with a stable error code followed by its arguments, such as \"common.whispers_unsupported (target=kick)\".";
const SENDER_TARGET_DOC: &str = "sender is \"default\", \"streamer\" or \"bot\"; target is a platform name or empty for every enabled platform. A refused send fails with a stable error code followed by its arguments, such as \"common.whispers_unsupported (target=kick)\".";

const SPEAK_UNAVAILABLE_REASON: &str = "text-to-speech is not available where this script runs";
const HTTP_UNAVAILABLE_REASON: &str = "HTTP requests are not available where this script runs";
const LATEST_UNAVAILABLE_REASON: &str = "latest values are not available where this script runs";

#[async_trait::async_trait]
pub trait SpeakRequester: Send + Sync {
    async fn speak(&self, text: String, voice: Option<String>) -> Result<(), ScriptError>;
    async fn skip(&self);
    async fn clear(&self);
}

pub struct ForgeApi {
    publisher: Arc<dyn EventPublisher>,
    globals: Arc<dyn ScriptGlobals>,
    caused_by: EventId,
    script_id: Option<ScriptId>,
    error_count: Arc<AtomicU32>,
    speak: Option<Arc<dyn SpeakRequester>>,
    http: Option<Arc<ScriptHttpClient>>,
    integrations: Option<Arc<dyn IntegrationAvailability>>,
    latest: Option<Arc<dyn LatestValueReader>>,
    scheduler: Option<Arc<dyn ActionScheduler>>,
    pub deadline: Instant,
    pub(crate) clock: SandboxClock,
}

impl ForgeApi {
    pub fn new(
        publisher: Arc<dyn EventPublisher>,
        globals: Arc<dyn ScriptGlobals>,
        caused_by: EventId,
        deadline: Instant,
    ) -> Self {
        Self {
            publisher,
            globals,
            caused_by,
            script_id: None,
            error_count: Arc::new(AtomicU32::new(0)),
            speak: None,
            http: None,
            integrations: None,
            latest: None,
            scheduler: None,
            deadline,
            clock: SandboxClock::default(),
        }
    }

    pub(crate) fn with_script_id(mut self, script_id: ScriptId) -> Self {
        self.script_id = Some(script_id);
        self
    }

    pub(crate) fn error_count_handle(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.error_count)
    }

    pub(crate) fn with_speak_requester(mut self, requester: Arc<dyn SpeakRequester>) -> Self {
        self.speak = Some(requester);
        self
    }

    pub(crate) fn with_http(mut self, client: Arc<ScriptHttpClient>) -> Self {
        self.http = Some(client);
        self
    }

    pub(crate) fn with_integration_availability(
        mut self,
        integrations: Arc<dyn IntegrationAvailability>,
    ) -> Self {
        self.integrations = Some(integrations);
        self
    }

    pub(crate) fn with_latest_values(mut self, latest: Arc<dyn LatestValueReader>) -> Self {
        self.latest = Some(latest);
        self
    }

    pub(crate) fn with_action_scheduler(mut self, scheduler: Arc<dyn ActionScheduler>) -> Self {
        self.scheduler = Some(scheduler);
        self
    }

    pub(crate) fn into_module(self) -> Arc<Module> {
        self.build().into_module()
    }

    pub(crate) fn describe(self) -> Vec<MethodDescriptor> {
        self.build().into_methods()
    }

    fn build(self) -> ApiModule {
        let mut root = ApiModule::default();

        let caused_by = self.caused_by;
        let script_id = self.script_id;

        let log_pub = Arc::clone(&self.publisher);
        root.register(
            ScriptFn {
                name: "log",
                params: ["msg"],
                doc: None,
            },
            move |msg: ImmutableString| -> Result<(), Box<EvalAltResult>> {
                tracing::info!(target: SCRIPT_LOG_TARGET, caused_by = %caused_by, message = %msg);
                publish_script_log(
                    log_pub.as_ref(),
                    ScriptLogLevel::Info,
                    &msg,
                    script_id,
                    caused_by,
                );
                Ok(())
            },
        );
        let warn_pub = Arc::clone(&self.publisher);
        root.register(
            ScriptFn {
                name: "warn",
                params: ["msg"],
                doc: None,
            },
            move |msg: ImmutableString| -> Result<(), Box<EvalAltResult>> {
                tracing::warn!(target: SCRIPT_LOG_TARGET, caused_by = %caused_by, message = %msg);
                publish_script_log(
                    warn_pub.as_ref(),
                    ScriptLogLevel::Warn,
                    &msg,
                    script_id,
                    caused_by,
                );
                Ok(())
            },
        );
        let error_pub = Arc::clone(&self.publisher);
        let error_counter = Arc::clone(&self.error_count);
        root.register(
            ScriptFn {
                name: "error",
                params: ["msg"],
                doc: None,
            },
            move |msg: ImmutableString| -> Result<(), Box<EvalAltResult>> {
                tracing::error!(target: SCRIPT_LOG_TARGET, caused_by = %caused_by, message = %msg);
                error_counter.fetch_add(1, Ordering::Relaxed);
                publish_script_log(
                    error_pub.as_ref(),
                    ScriptLogLevel::Error,
                    &msg,
                    script_id,
                    caused_by,
                );
                Ok(())
            },
        );

        let deadline = self.deadline;
        let clock = self.clock.clone();
        root.register(
            ScriptFn {
                name: "sleep",
                params: ["ms"],
                doc: Some("Clamped to the script's remaining wall-time budget."),
            },
            move |ms: i64| -> Result<(), Box<EvalAltResult>> {
                let now = clock.now();
                if now >= deadline {
                    return Err("script execution deadline exceeded".into());
                }
                let remaining_ms = u64::try_from((deadline - now).as_millis()).unwrap_or(u64::MAX);
                let requested = u64::try_from(ms).unwrap_or(0);
                let clamped = requested.min(MAX_SLEEP_MS).min(remaining_ms);
                clock.sleep(Duration::from_millis(clamped));
                Ok(())
            },
        );

        root.mount(
            "chat",
            build_chat_module(
                Arc::clone(&self.publisher),
                self.caused_by,
                self.integrations,
            ),
        );
        root.mount(
            "globals",
            build_globals_module(self.caused_by, self.globals),
        );
        root.mount("tts", build_tts_module(self.speak));
        root.mount("time", build_time_module());
        root.mount(
            "http",
            build_http_module(self.http, Arc::clone(&self.publisher), self.caused_by),
        );
        root.mount("latest", build_latest_module(self.latest));
        root.mount("schedule", build_schedule_module(self.scheduler));

        root
    }
}

fn publish_script_log(
    publisher: &dyn EventPublisher,
    level: ScriptLogLevel,
    message: &str,
    script_id: Option<ScriptId>,
    caused_by: EventId,
) {
    ScriptLogged {
        level,
        message: message.to_owned(),
        script_id,
    }
    .publish(publisher, EventSource::Rhai, Some(caused_by));
}

fn available<'a, T: ?Sized>(
    dependency: &'a Option<Arc<T>>,
    unavailable_reason: &'static str,
) -> Result<&'a Arc<T>, Box<EvalAltResult>> {
    dependency.as_ref().ok_or_else(|| unavailable_reason.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, EngineConfig};
    use crate::http_config::ScriptHttpConfig;
    use forge_events::Event;
    use forge_events::test_support::CapturingPublisher;
    use forge_storage::DataProvider;
    use forge_storage_sqlite::SqliteBackend;

    use crate::globals_port::ScriptGlobals;
    use crate::test_support::{
        RepoGlobals, Sandboxed, api_publishing_to, repo_globals, sandboxed_backend,
    };
    use forge_types::{
        EventId, INTEGRATION_DISABLED, MessageCode, UNKNOWN_CHAT_TARGET, Variant, VerbatimText,
        WHISPERS_UNSUPPORTED,
    };
    use rstest::rstest;
    use std::sync::{Arc, Mutex};

    fn unhurried() -> EngineConfig {
        EngineConfig {
            wall_time_ms: 30_000,
            ..EngineConfig::default()
        }
    }

    async fn open_dp() -> Sandboxed<Arc<SqliteBackend>> {
        sandboxed_backend().await.map(Arc::new)
    }

    fn make_api_with_publisher(
        dp: Arc<SqliteBackend>,
        captured: Arc<CapturingPublisher>,
    ) -> (ForgeApi, EventId) {
        let caused_by = EventId::new();
        let api = api_publishing_to(
            captured as Arc<dyn EventPublisher>,
            repo_globals(dp.globals_repo()),
            caused_by,
        );
        (api, caused_by)
    }

    fn build_engine_with_http_in_blocking(
        dp: Arc<SqliteBackend>,
        captured: Arc<CapturingPublisher>,
        config: Arc<ScriptHttpConfig>,
    ) -> Engine {
        let caused_by = EventId::new();
        let http_client = Arc::new(ScriptHttpClient::new(config).unwrap());
        let api = api_publishing_to(
            captured as Arc<dyn EventPublisher>,
            repo_globals(dp.globals_repo()),
            caused_by,
        )
        .with_http(http_client);
        Engine::new(crate::EngineSetup {
            config: unhurried(),
            api: Some(api),
            ..crate::EngineSetup::default()
        })
    }

    #[derive(Clone, Default)]
    struct SwitchableAvailability(Arc<Mutex<std::collections::HashSet<IntegrationId>>>);

    impl SwitchableAvailability {
        fn disabling(id: &'static str) -> Self {
            let this = Self::default();
            this.set_disabled(id, true);
            this
        }

        fn set_disabled(&self, id: &'static str, disabled: bool) {
            let mut set = self.0.lock().unwrap();
            if disabled {
                set.insert(IntegrationId::from_static(id));
            } else {
                set.remove(&IntegrationId::from_static(id));
            }
        }
    }

    impl IntegrationAvailability for SwitchableAvailability {
        fn is_disabled(&self, integration: &IntegrationId) -> bool {
            self.0.lock().unwrap().contains(integration)
        }
    }

    async fn gated_engine(
        availability: SwitchableAvailability,
        captured: Arc<CapturingPublisher>,
    ) -> (Engine, Sandboxed<Arc<SqliteBackend>>) {
        let dp = open_dp().await;
        let (api, _) = make_api_with_publisher(Arc::clone(&dp), captured);
        let api = api.with_integration_availability(Arc::new(availability));
        (
            Engine::new(crate::EngineSetup {
                config: unhurried(),
                api: Some(api),
                ..crate::EngineSetup::default()
            }),
            dp,
        )
    }

    fn sent_requests(captured: &CapturingPublisher) -> usize {
        captured
            .events()
            .iter()
            .filter(|e| e.kind == "chat.send.request")
            .count()
    }

    fn availability_disabling(ids: &[&'static str]) -> SwitchableAvailability {
        let availability = SwitchableAvailability::default();
        for id in ids {
            availability.set_disabled(id, true);
        }
        availability
    }

    async fn eval_gated(
        availability: SwitchableAvailability,
        call: &'static str,
    ) -> (Result<rhai::Dynamic, crate::ScriptError>, Vec<Event>) {
        let captured = CapturingPublisher::shared();
        let (engine, _dp) = gated_engine(availability, Arc::clone(&captured)).await;
        let result = tokio::task::spawn_blocking(move || engine.eval_script(call))
            .await
            .unwrap();
        let sent = captured
            .events()
            .iter()
            .filter(|e| e.kind == "chat.send.request")
            .cloned()
            .collect();
        (result, sent)
    }

    fn assert_runtime_error_mentions(
        call: &str,
        result: Result<rhai::Dynamic, crate::ScriptError>,
        expected: &str,
    ) {
        match result {
            Err(crate::ScriptError::Runtime { reason, .. }) => assert!(
                reason.contains(expected),
                "{call} failed for the wrong reason: {reason}"
            ),
            other => panic!("{call} must fail as a runtime error, got {other:?}"),
        }
    }

    #[derive(Default)]
    struct LatestReader {
        filled: bool,
        asked: Mutex<Vec<Option<String>>>,
    }

    impl LatestValueReader for LatestReader {
        fn latest(&self, slot: &str, scope: LatestScope<'_>) -> Option<forge_types::LatestValue> {
            let platform = match scope {
                LatestScope::MostRecentAcrossPlatforms => None,
                LatestScope::Platform(platform) => Some(platform.to_owned()),
            };
            self.asked.lock().unwrap().push(platform.clone());
            self.filled.then(|| {
                forge_types::LatestValue::new(
                    platform.unwrap_or_else(|| "merged".to_owned()),
                    time::OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap(),
                    std::collections::BTreeMap::from([(
                        "slot_asked".to_owned(),
                        Variant::String(slot.to_owned()),
                    )]),
                )
            })
        }
    }

    async fn eval_latest(reader: Arc<LatestReader>, script: &'static str) -> rhai::Dynamic {
        let dp = open_dp().await;
        let (api, _) = make_api_with_publisher(Arc::clone(&dp), CapturingPublisher::shared());
        let engine = Engine::new(crate::EngineSetup {
            config: unhurried(),
            api: Some(api.with_latest_values(reader as Arc<dyn LatestValueReader>)),
            ..crate::EngineSetup::default()
        });
        tokio::task::spawn_blocking(move || engine.eval_script(script).unwrap())
            .await
            .unwrap()
    }

    struct ScriptedRequester {
        outcome: Mutex<Result<(), ScriptError>>,
        asked: Mutex<Vec<(String, Option<String>)>>,
    }

    #[async_trait::async_trait]
    impl SpeakRequester for ScriptedRequester {
        async fn speak(&self, text: String, voice: Option<String>) -> Result<(), ScriptError> {
            self.asked.lock().unwrap().push((text, voice));
            std::mem::replace(&mut *self.outcome.lock().unwrap(), Ok(()))
        }

        async fn skip(&self) {}

        async fn clear(&self) {}
    }

    async fn eval_speaking(
        outcome: Result<(), ScriptError>,
        script: &'static str,
    ) -> (
        Result<rhai::Dynamic, crate::ScriptError>,
        Vec<(String, Option<String>)>,
    ) {
        let requester = Arc::new(ScriptedRequester {
            outcome: Mutex::new(outcome),
            asked: Mutex::new(Vec::new()),
        });
        let dp = open_dp().await;
        let (api, _) = make_api_with_publisher(Arc::clone(&dp), CapturingPublisher::shared());
        let engine = Engine::new(crate::EngineSetup {
            config: unhurried(),
            api: Some(api.with_speak_requester(Arc::clone(&requester) as Arc<dyn SpeakRequester>)),
            ..crate::EngineSetup::default()
        });
        let result = tokio::task::spawn_blocking(move || engine.eval_script(script))
            .await
            .unwrap();
        let asked = requester.asked.lock().unwrap().clone();
        (result, asked)
    }

    fn golden_keys_sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(fields) => {
                let sorted: std::collections::BTreeMap<String, serde_json::Value> = fields
                    .into_iter()
                    .map(|(key, value)| (key, golden_keys_sorted(value)))
                    .collect();
                serde_json::Value::Object(sorted.into_iter().collect())
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(golden_keys_sorted).collect())
            }
            other => other,
        }
    }

    fn assert_matches_golden(events: &[Event], fixture: &str) {
        let emitted: Vec<serde_json::Value> = events
            .iter()
            .map(|event| {
                let mut payload = event.payload.clone();
                if let Some(duration) = payload.get_mut("duration_ms") {
                    assert!(
                        duration.is_u64(),
                        "duration_ms must stay an unsigned integer"
                    );
                    *duration = serde_json::json!(0);
                }
                serde_json::json!({ "source": event.source, "payload": payload })
            })
            .collect();
        let actual = format!(
            "{}\n",
            serde_json::to_string_pretty(&golden_keys_sorted(serde_json::Value::Array(emitted)))
                .unwrap()
        );
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/observability")
            .join(fixture);
        let golden = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            golden == actual,
            "{fixture} drifted:\n--- golden\n{golden}--- emitted\n{actual}"
        );
    }

    fn local_http_config(server: &wiremock::MockServer) -> Arc<ScriptHttpConfig> {
        Arc::new(ScriptHttpConfig {
            allowed_domains: vec![server.address().ip().to_string()],
            allow_local: true,
            ..ScriptHttpConfig::default()
        })
    }

    async fn eval_with_http(
        server: &wiremock::MockServer,
        script: String,
    ) -> (Result<rhai::Dynamic, crate::ScriptError>, Vec<Event>) {
        let dp = open_dp().await;
        let captured = CapturingPublisher::shared();
        let config = local_http_config(server);
        let cap = Arc::clone(&captured);
        let result = tokio::task::spawn_blocking(move || {
            let engine = build_engine_with_http_in_blocking(dp.clone(), cap, config);
            engine.eval_script(&script)
        })
        .await
        .unwrap();
        let calls = captured
            .events()
            .iter()
            .filter(|event| event.kind == "script.http_call")
            .cloned()
            .collect();
        (result, calls)
    }

    async fn answering_server(status: u16, body: &str) -> wiremock::MockServer {
        use wiremock::matchers::any;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&server)
            .await;
        server
    }

    #[rstest]
    #[case::speak(r#"forge::tts::speak("hi")"#, SPEAK_UNAVAILABLE_REASON)]
    #[case::speak_as(r#"forge::tts::speak_as("piper/amy", "hi")"#, SPEAK_UNAVAILABLE_REASON)]
    #[case::skip("forge::tts::skip()", SPEAK_UNAVAILABLE_REASON)]
    #[case::clear("forge::tts::clear()", SPEAK_UNAVAILABLE_REASON)]
    #[case::http_get(r#"forge::http::get("https://example.com/")"#, HTTP_UNAVAILABLE_REASON)]
    #[case::http_post(
        r#"forge::http::post("https://example.com/", "{}")"#,
        HTTP_UNAVAILABLE_REASON
    )]
    #[case::latest_merged(r#"forge::latest::get("donation")"#, LATEST_UNAVAILABLE_REASON)]
    #[case::latest_platform(
        r#"forge::latest::get("donation", "twitch")"#,
        LATEST_UNAVAILABLE_REASON
    )]
    #[tokio::test]
    async fn dependency_bound_function_fails_with_its_unavailable_reason_without_dependency(
        #[case] script: &'static str,
        #[case] reason: &str,
    ) {
        let dp = open_dp().await;
        let (api, _) = make_api_with_publisher(Arc::clone(&dp), CapturingPublisher::shared());
        let engine = Engine::new(crate::EngineSetup {
            config: unhurried(),
            api: Some(api),
            ..crate::EngineSetup::default()
        });

        let result = tokio::task::spawn_blocking(move || engine.eval_script(script))
            .await
            .unwrap();

        assert_runtime_error_mentions(script, result, reason);
    }

    mod globals {
        use super::*;

        async fn eval_against_recorded_globals(
            seeded: &[(&str, Variant)],
            script: &'static str,
        ) -> (rhai::Dynamic, EventId, Arc<RepoGlobals>, Vec<Event>) {
            let dp = open_dp().await;
            for (key, value) in seeded {
                dp.globals_repo()
                    .set(key, value.clone(), false)
                    .await
                    .unwrap();
            }
            let port = Arc::new(RepoGlobals::new(dp.globals_repo()));
            let captured = CapturingPublisher::shared();
            let caused_by = EventId::new();
            let api = api_publishing_to(
                Arc::clone(&captured) as Arc<dyn EventPublisher>,
                Arc::clone(&port) as Arc<dyn ScriptGlobals>,
                caused_by,
            );
            let engine = Engine::new(crate::EngineSetup {
                config: unhurried(),
                api: Some(api),
                ..crate::EngineSetup::default()
            });
            let result = tokio::task::spawn_blocking(move || engine.eval_script(script).unwrap())
                .await
                .unwrap();
            let events = captured.events();
            (result, caused_by, port, events)
        }

        fn seeded_hits_and_temp() -> Vec<(&'static str, Variant)> {
            vec![("hits", Variant::Int(10)), ("temp", Variant::Int(1))]
        }

        #[rstest]
        #[case::set(r#"forge::globals::set("score", 77, false)"#)]
        #[case::incr(r#"forge::globals::incr("hits", 3)"#)]
        #[case::del(r#"forge::globals::del("temp")"#)]
        #[tokio::test]
        async fn mutation_reaches_port_carrying_run_event_as_cause(#[case] script: &'static str) {
            let (_, caused_by, port, _) =
                eval_against_recorded_globals(&seeded_hits_and_temp(), script).await;

            assert_eq!(port.causes(), [caused_by]);
        }

        #[rstest]
        #[case::set(r#"forge::globals::set("score", 77, false)"#)]
        #[case::incr(r#"forge::globals::incr("hits", 3)"#)]
        #[case::del(r#"forge::globals::del("temp")"#)]
        #[tokio::test]
        async fn mutation_publishes_nothing_through_script_publisher(#[case] script: &'static str) {
            let (_, _, _, events) =
                eval_against_recorded_globals(&seeded_hits_and_temp(), script).await;

            assert!(events.is_empty(), "{events:?}");
        }

        #[rstest]
        #[case::existing_key(seeded_hits_and_temp(), true)]
        #[case::missing_key(Vec::new(), false)]
        #[tokio::test]
        async fn del_returns_whether_key_existed(
            #[case] seeded: Vec<(&'static str, Variant)>,
            #[case] expected: bool,
        ) {
            let (result, _, _, _) =
                eval_against_recorded_globals(&seeded, r#"forge::globals::del("temp")"#).await;

            assert_eq!(result.as_bool(), Ok(expected));
        }

        #[tokio::test]
        async fn incr_returns_value_after_increment() {
            let (result, _, _, _) = eval_against_recorded_globals(
                &seeded_hits_and_temp(),
                r#"forge::globals::incr("hits", 3)"#,
            )
            .await;

            assert_eq!(result.as_int(), Ok(13));
        }

        #[tokio::test]
        async fn get_returns_stored_value() {
            let (result, _, _, _) = eval_against_recorded_globals(
                &seeded_hits_and_temp(),
                r#"forge::globals::get("hits")"#,
            )
            .await;

            assert_eq!(result.as_int(), Ok(10));
        }

        #[tokio::test]
        async fn get_returns_unit_for_missing_key() {
            let (result, _, _, _) =
                eval_against_recorded_globals(&[], r#"forge::globals::get("no_such_key")"#).await;

            assert!(result.is_unit());
        }
    }

    mod http {
        use super::*;

        #[tokio::test]
        async fn get_returns_status_body_headers_map() {
            use wiremock::matchers::any;
            use wiremock::{Mock, MockServer, ResponseTemplate};

            let server = MockServer::start().await;
            Mock::given(any())
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("x-trace", "t-9")
                        .set_body_string("pong"),
                )
                .mount(&server)
                .await;
            let script = format!(r#"let r = forge::http::get("{}/ping"); r"#, server.uri());

            let (result, _) = eval_with_http(&server, script).await;

            let map = result.unwrap().try_cast::<rhai::Map>().unwrap();
            let headers = map["headers"].clone().try_cast::<rhai::Map>().unwrap();
            assert_eq!(
                (
                    map["status"].clone().as_int().unwrap(),
                    map["body"].clone().into_string().unwrap(),
                    map["truncated"].clone().as_bool().unwrap(),
                    map["duration_ms"].clone().as_int().is_ok(),
                    headers["x-trace"].clone().into_string().unwrap(),
                ),
                (200, "pong".to_owned(), false, true, "t-9".to_owned())
            );
        }

        async fn sent_then_refused_calls() -> Vec<Event> {
            let server = answering_server(404, "missing").await;
            let script = format!(
                r#"forge::http::get("{}/p?token=QUERY-SECRET"); forge::http::get("https://not-allowed.example/");"#,
                server.uri()
            );

            let (result, calls) = eval_with_http(&server, script).await;

            assert!(
                result.is_err(),
                "the disallowed second call aborts the script"
            );
            calls
        }

        #[tokio::test]
        async fn call_event_is_published_only_for_sent_calls() {
            assert_eq!(sent_then_refused_calls().await.len(), 1);
        }

        #[tokio::test]
        async fn call_event_omits_url_query() {
            let calls = sent_then_refused_calls().await;

            assert!(
                !calls[0].payload.to_string().contains("QUERY-SECRET"),
                "{}",
                calls[0].payload
            );
        }

        #[tokio::test]
        async fn call_event_carries_run_event_as_cause() {
            assert!(sent_then_refused_calls().await[0].caused_by.is_some());
        }

        #[tokio::test]
        async fn call_payloads_match_golden() {
            let server = answering_server(201, "ok").await;
            let script = format!(
                r#"forge::http::get("{url}/golden?q=1"); forge::http::post("{url}/golden", "body");"#,
                url = server.uri()
            );

            let (result, calls) = eval_with_http(&server, script).await;

            assert!(result.is_ok(), "{result:?}");
            assert_matches_golden(&calls, "script.http_call.json");
        }
    }

    mod log {
        use super::*;

        async fn eval_logging(
            script: &'static str,
            script_id: Option<ScriptId>,
        ) -> (Vec<Event>, EventId) {
            let dp = open_dp().await;
            let captured = CapturingPublisher::shared();
            let caused_by = EventId::new();
            let mut api = api_publishing_to(
                Arc::clone(&captured) as Arc<dyn EventPublisher>,
                repo_globals(dp.globals_repo()),
                caused_by,
            );
            if let Some(script_id) = script_id {
                api = api.with_script_id(script_id);
            }
            let engine = Engine::new(crate::EngineSetup {
                config: unhurried(),
                api: Some(api),
                ..crate::EngineSetup::default()
            });

            tokio::task::spawn_blocking(move || {
                drop(engine.eval_script(script).unwrap());
            })
            .await
            .unwrap();

            let logs = captured
                .events()
                .into_iter()
                .filter(|e| e.kind == "script.log")
                .collect();
            (logs, caused_by)
        }

        #[rstest]
        #[case::log(r#"forge::log("hi")"#, "info")]
        #[case::warn(r#"forge::warn("hi")"#, "warn")]
        #[case::error(r#"forge::error("hi")"#, "error")]
        #[tokio::test]
        async fn call_publishes_one_script_log_at_its_level(
            #[case] script: &'static str,
            #[case] level: &str,
        ) {
            let (logs, _) = eval_logging(script, None).await;

            let levels: Vec<_> = logs.iter().map(|e| e.payload["level"].as_str()).collect();
            assert_eq!(levels, [Some(level)]);
        }

        #[tokio::test]
        async fn script_log_carries_message() {
            let (logs, _) = eval_logging(r#"forge::log("hi")"#, None).await;

            assert_eq!(logs[0].payload["message"].as_str(), Some("hi"));
        }

        #[tokio::test]
        async fn script_log_carries_run_event_as_cause() {
            let (logs, caused_by) = eval_logging(r#"forge::log("hi")"#, None).await;

            assert_eq!(logs[0].caused_by, Some(caused_by));
        }

        #[tokio::test]
        async fn script_log_tags_owning_script_id() {
            let script_id = ScriptId::new();

            let (logs, _) = eval_logging(r#"forge::log("hi")"#, Some(script_id)).await;

            assert_eq!(
                logs[0].payload["script_id"].as_str(),
                Some(script_id.to_string().as_str())
            );
        }

        #[tokio::test]
        async fn script_log_script_id_is_null_without_owning_script() {
            let (logs, _) = eval_logging(r#"forge::log("x")"#, None).await;

            assert!(logs[0].payload["script_id"].is_null());
        }

        #[tokio::test]
        async fn error_count_counts_only_forge_error_calls() {
            let dp = open_dp().await;
            let captured = CapturingPublisher::shared();
            let api = api_publishing_to(
                captured as Arc<dyn EventPublisher>,
                repo_globals(dp.globals_repo()),
                EventId::new(),
            );
            let counter = api.error_count_handle();
            let engine = Engine::new(crate::EngineSetup {
                config: unhurried(),
                api: Some(api),
                ..crate::EngineSetup::default()
            });

            tokio::task::spawn_blocking(move || {
                drop(
                    engine
                        .eval_script(
                            r#"forge::log("a"); forge::warn("b"); forge::error("c"); forge::error("d");"#,
                        )
                        .unwrap(),
                );
            })
            .await
            .unwrap();

            assert_eq!(counter.load(Ordering::Relaxed), 2);
        }
    }

    mod chat {
        use super::*;

        fn hello(target: Option<&str>, sender: Option<&str>) -> ChatSendRequest {
            ChatSendRequest {
                message: "hello".to_owned(),
                target: target.map(str::to_owned),
                sender: sender.map(str::to_owned),
                ..ChatSendRequest::default()
            }
        }

        fn reply(target: Option<&str>, sender: Option<&str>) -> ChatSendRequest {
            ChatSendRequest {
                reply_to_message_id: Some("msg-1".to_owned()),
                ..hello(target, sender)
            }
        }

        fn whisper(target: Option<&str>, sender: Option<&str>) -> ChatSendRequest {
            ChatSendRequest {
                whisper_to_login: Some("viewer".to_owned()),
                ..hello(target, sender)
            }
        }

        fn assert_fails_unsent(
            call: &str,
            (result, sent): (Result<rhai::Dynamic, crate::ScriptError>, Vec<Event>),
            reason: &str,
        ) {
            assert_runtime_error_mentions(call, result, reason);
            assert!(sent.is_empty(), "{call} published {sent:?}");
        }

        #[rstest]
        #[case::send(r#"forge::chat::send("hello")"#, hello(None, None))]
        #[case::reply(r#"forge::chat::reply("msg-1", "hello")"#, reply(None, None))]
        #[case::whisper(r#"forge::chat::whisper("viewer", "hello")"#, whisper(None, None))]
        #[case::targeted_send(
            r#"forge::chat::send("twitch", "hello")"#,
            hello(Some("twitch"), None)
        )]
        #[case::targeted_reply(
            r#"forge::chat::reply("kick", "msg-1", "hello")"#,
            reply(Some("kick"), None)
        )]
        #[case::targeted_whisper(
            r#"forge::chat::whisper("twitch", "viewer", "hello")"#,
            whisper(Some("twitch"), None)
        )]
        #[case::send_as(r#"forge::chat::send_as("bot", "hello")"#, hello(None, Some("bot")))]
        #[case::targeted_send_as(
            r#"forge::chat::send_as("streamer", "twitch", "hello")"#,
            hello(Some("twitch"), Some("streamer"))
        )]
        #[case::reply_as(
            r#"forge::chat::reply_as("bot", "msg-1", "hello")"#,
            reply(None, Some("bot"))
        )]
        #[case::targeted_reply_as(
            r#"forge::chat::reply_as("streamer", "twitch", "msg-1", "hello")"#,
            reply(Some("twitch"), Some("streamer"))
        )]
        #[case::whisper_as(
            r#"forge::chat::whisper_as("bot", "viewer", "hello")"#,
            whisper(None, Some("bot"))
        )]
        #[case::targeted_whisper_as(
            r#"forge::chat::whisper_as("bot", "twitch", "viewer", "hello")"#,
            whisper(Some("twitch"), Some("bot"))
        )]
        #[case::default_sender_as(
            r#"forge::chat::send_as("default", "twitch", "hello")"#,
            hello(Some("twitch"), None)
        )]
        #[tokio::test]
        async fn call_publishes_its_request(
            #[case] call: &'static str,
            #[case] expected: ChatSendRequest,
        ) {
            let (result, sent) = eval_gated(SwitchableAvailability::default(), call).await;

            assert!(result.is_ok(), "{result:?}");
            let published: Vec<_> = sent.iter().map(ChatSendRequest::from_event).collect();
            assert_eq!(published, vec![Some(expected)]);
        }

        #[tokio::test]
        async fn request_carries_run_event_as_cause() {
            let dp = open_dp().await;
            let captured = CapturingPublisher::shared();
            let (api, caused_by) = make_api_with_publisher(Arc::clone(&dp), Arc::clone(&captured));
            let engine = Engine::new(crate::EngineSetup {
                config: unhurried(),
                api: Some(api),
                ..crate::EngineSetup::default()
            });

            tokio::task::spawn_blocking(move || {
                drop(engine.eval_script(r#"forge::chat::send("hello")"#).unwrap());
            })
            .await
            .unwrap();

            let causes: Vec<_> = captured
                .events()
                .iter()
                .filter(|e| e.kind == "chat.send.request")
                .map(|e| e.caused_by)
                .collect();
            assert_eq!(causes, [Some(caused_by)]);
        }

        #[rstest]
        #[case::send_as(r#"forge::chat::send_as("Bot", "hello")"#)]
        #[case::targeted_send_as(r#"forge::chat::send_as("Bot", "twitch", "hello")"#)]
        #[case::reply_as(r#"forge::chat::reply_as("Bot", "msg-1", "hello")"#)]
        #[case::targeted_reply_as(r#"forge::chat::reply_as("Bot", "twitch", "msg-1", "hello")"#)]
        #[case::whisper_as(r#"forge::chat::whisper_as("Bot", "viewer", "hello")"#)]
        #[case::targeted_whisper_as(
            r#"forge::chat::whisper_as("Bot", "twitch", "viewer", "hello")"#
        )]
        #[tokio::test]
        async fn unknown_sender_fails_unsent(#[case] call: &'static str) {
            assert_fails_unsent(
                call,
                eval_gated(SwitchableAvailability::default(), call).await,
                &"Bot".parse::<SenderPreference>().unwrap_err().to_string(),
            );
        }

        #[rstest]
        #[case::send(r#"forge::chat::send("twitch", "hello")"#)]
        #[case::reply(r#"forge::chat::reply("twitch", "msg-1", "hello")"#)]
        #[case::whisper(r#"forge::chat::whisper("twitch", "viewer", "hello")"#)]
        #[case::send_as(r#"forge::chat::send_as("bot", "twitch", "hello")"#)]
        #[case::reply_as(r#"forge::chat::reply_as("bot", "twitch", "msg-1", "hello")"#)]
        #[case::whisper_as(r#"forge::chat::whisper_as("bot", "twitch", "viewer", "hello")"#)]
        #[tokio::test]
        async fn targeted_call_to_disabled_integration_fails_unsent_naming_it(
            #[case] call: &'static str,
        ) {
            assert_fails_unsent(
                call,
                eval_gated(SwitchableAvailability::disabling("twitch"), call).await,
                &format!("{INTEGRATION_DISABLED} (integration=twitch)"),
            );
        }

        #[tokio::test]
        async fn targeted_send_to_enabled_integration_publishes_while_another_is_disabled() {
            let (result, sent) = eval_gated(
                SwitchableAvailability::disabling("kick"),
                r#"forge::chat::send("twitch", "hello")"#,
            )
            .await;

            assert!(result.is_ok(), "{result:?}");
            assert_eq!(sent.len(), 1);
        }

        #[tokio::test]
        async fn re_enabling_integration_lets_same_engine_send_to_it_again() {
            let availability = SwitchableAvailability::disabling("twitch");
            let captured = CapturingPublisher::shared();
            let (engine, _dp) = gated_engine(availability.clone(), Arc::clone(&captured)).await;
            let engine = Arc::new(engine);
            let send = r#"forge::chat::send("twitch", "hello")"#;

            let first = {
                let engine = Arc::clone(&engine);
                tokio::task::spawn_blocking(move || engine.eval_script(send).is_ok())
                    .await
                    .unwrap()
            };
            availability.set_disabled("twitch", false);
            let second = tokio::task::spawn_blocking(move || engine.eval_script(send).is_ok())
                .await
                .unwrap();

            assert_eq!((first, second, sent_requests(&captured)), (false, true, 1));
        }

        #[rstest]
        #[case::send(r#"forge::chat::send("hello")"#)]
        #[case::reply(r#"forge::chat::reply("msg-1", "hello")"#)]
        #[case::whisper(r#"forge::chat::whisper("viewer", "hello")"#)]
        #[case::send_to_empty_target(r#"forge::chat::send("", "hello")"#)]
        #[case::send_to_blank_target(r#"forge::chat::send("  ", "hello")"#)]
        #[case::reply_to_blank_target(r#"forge::chat::reply(" ", "msg-1", "hello")"#)]
        #[case::whisper_to_blank_target(r#"forge::chat::whisper("\t", "viewer", "hello")"#)]
        #[case::send_as(r#"forge::chat::send_as("bot", "hello")"#)]
        #[case::send_as_to_blank_target(r#"forge::chat::send_as("bot", " ", "hello")"#)]
        #[case::reply_as(r#"forge::chat::reply_as("bot", "msg-1", "hello")"#)]
        #[case::whisper_as(r#"forge::chat::whisper_as("bot", "viewer", "hello")"#)]
        #[case::whisper_as_to_blank_target(
            r#"forge::chat::whisper_as("bot", "\t", "viewer", "hello")"#
        )]
        #[tokio::test]
        async fn untargeted_call_fails_unsent_when_every_chat_platform_is_disabled(
            #[case] call: &'static str,
        ) {
            assert_fails_unsent(
                call,
                eval_gated(availability_disabling(&["twitch", "youtube", "kick"]), call).await,
                &NO_CHAT_PLATFORM_ENABLED.to_string(),
            );
        }

        #[rstest]
        #[case::send(r#"forge::chat::send("hello")"#)]
        #[case::reply(r#"forge::chat::reply("msg-1", "hello")"#)]
        #[case::send_to_empty_target(r#"forge::chat::send("", "hello")"#)]
        #[case::send_to_blank_target(r#"forge::chat::send("  ", "hello")"#)]
        #[case::reply_to_blank_target(r#"forge::chat::reply(" ", "msg-1", "hello")"#)]
        #[case::send_as(r#"forge::chat::send_as("bot", "hello")"#)]
        #[case::send_as_to_blank_target(r#"forge::chat::send_as("bot", " ", "hello")"#)]
        #[case::reply_as(r#"forge::chat::reply_as("bot", "msg-1", "hello")"#)]
        #[tokio::test]
        async fn untargeted_public_call_broadcasts_without_target_while_one_chat_platform_is_enabled(
            #[case] call: &'static str,
        ) {
            let (result, sent) =
                eval_gated(availability_disabling(&["twitch", "youtube"]), call).await;

            assert!(result.is_ok(), "{result:?}");
            let targets: Vec<_> = sent.iter().map(|e| e.payload.get("target")).collect();
            assert_eq!(targets, [None]);
        }

        #[rstest]
        #[case::whisper(r#"forge::chat::whisper("viewer", "hello")"#)]
        #[case::whisper_to_blank_target(r#"forge::chat::whisper("\t", "viewer", "hello")"#)]
        #[case::whisper_as(r#"forge::chat::whisper_as("bot", "viewer", "hello")"#)]
        #[case::whisper_as_to_blank_target(
            r#"forge::chat::whisper_as("bot", "\t", "viewer", "hello")"#
        )]
        #[tokio::test]
        async fn untargeted_whisper_fails_unsent_when_only_platforms_without_whispers_are_enabled(
            #[case] call: &'static str,
        ) {
            assert_fails_unsent(
                call,
                eval_gated(availability_disabling(&["twitch"]), call).await,
                &NO_WHISPER_PLATFORM_ENABLED.to_string(),
            );
        }

        #[rstest]
        #[case::whisper(r#"forge::chat::whisper("viewer", "hello")"#)]
        #[case::whisper_to_blank_target(r#"forge::chat::whisper("\t", "viewer", "hello")"#)]
        #[case::whisper_as(r#"forge::chat::whisper_as("bot", "viewer", "hello")"#)]
        #[case::whisper_as_to_blank_target(
            r#"forge::chat::whisper_as("bot", "\t", "viewer", "hello")"#
        )]
        #[tokio::test]
        async fn untargeted_whisper_broadcasts_without_target_while_twitch_is_enabled(
            #[case] call: &'static str,
        ) {
            let (result, sent) =
                eval_gated(availability_disabling(&["youtube", "kick"]), call).await;

            assert!(result.is_ok(), "{result:?}");
            let published: Vec<_> = sent
                .iter()
                .map(|e| {
                    (
                        e.payload.get("target").is_none(),
                        ChatSendRequest::from_event(e).and_then(|r| r.whisper_to_login),
                    )
                })
                .collect();
            assert_eq!(published, [(true, Some("viewer".to_owned()))]);
        }

        #[rstest]
        #[case::kick(r#"forge::chat::whisper("kick", "viewer", "hello")"#, "kick")]
        #[case::youtube(r#"forge::chat::whisper("youtube", "viewer", "hello")"#, "youtube")]
        #[tokio::test]
        async fn targeted_whisper_to_platform_without_whispers_fails_unsent(
            #[case] call: &'static str,
            #[case] target: &str,
        ) {
            assert_fails_unsent(
                call,
                eval_gated(SwitchableAvailability::default(), call).await,
                &format!("{WHISPERS_UNSUPPORTED} (target={target})"),
            );
        }

        #[tokio::test]
        async fn chat_target_is_published_normalized() {
            let (result, sent) = eval_gated(
                SwitchableAvailability::default(),
                r#"forge::chat::send(" TWITCH ", "hello")"#,
            )
            .await;

            assert!(result.is_ok(), "{result:?}");
            let targets: Vec<_> = sent.iter().map(|e| e.payload["target"].as_str()).collect();
            assert_eq!(targets, [Some("twitch")]);
        }

        #[rstest]
        #[case::send(r#"forge::chat::send("typo", "hello")"#)]
        #[case::reply(r#"forge::chat::reply("typo", "msg-1", "hello")"#)]
        #[case::whisper(r#"forge::chat::whisper("typo", "viewer", "hello")"#)]
        #[tokio::test]
        async fn unknown_chat_target_fails_unsent_naming_valid_targets(#[case] call: &'static str) {
            assert_fails_unsent(
                call,
                eval_gated(SwitchableAvailability::default(), call).await,
                &format!("{UNKNOWN_CHAT_TARGET} (target=typo, valid=twitch, youtube, kick)"),
            );
        }

        #[tokio::test]
        async fn padded_chat_target_naming_disabled_platform_fails_unsent() {
            let call = r#"forge::chat::send(" twitch ", "hello")"#;
            assert_fails_unsent(
                call,
                eval_gated(SwitchableAvailability::disabling("twitch"), call).await,
                &format!("{INTEGRATION_DISABLED} (integration=twitch)"),
            );
        }

        #[tokio::test]
        async fn request_payloads_match_golden() {
            let (result, sent) = eval_gated(
                SwitchableAvailability::default(),
                r#"
                    forge::chat::send("golden broadcast");
                    forge::chat::reply("Twitch", "msg-1", "golden reply");
                    forge::chat::whisper_as("bot", "twitch", "viewer", "golden whisper");
                "#,
            )
            .await;

            assert!(result.is_ok(), "{result:?}");
            assert_matches_golden(&sent, "chat.send.request.json");
        }
    }

    mod latest {
        use super::*;

        #[rstest]
        #[case::merged(r#"forge::latest::get("donation").platform"#, None, "merged")]
        #[case::one_platform(
            r#"forge::latest::get("donation", "monobank").platform"#,
            Some("monobank"),
            "monobank"
        )]
        #[case::empty_platform(r#"forge::latest::get("donation", "").platform"#, None, "merged")]
        #[tokio::test]
        async fn get_reads_merged_or_one_platform_by_arity(
            #[case] script: &'static str,
            #[case] asked: Option<&str>,
            #[case] platform: &str,
        ) {
            let reader = Arc::new(LatestReader {
                filled: true,
                ..LatestReader::default()
            });

            let read = eval_latest(Arc::clone(&reader), script).await;

            assert_eq!(
                (
                    reader.asked.lock().unwrap().clone(),
                    read.into_string().unwrap()
                ),
                (vec![asked.map(str::to_owned)], platform.to_owned())
            );
        }

        #[tokio::test]
        async fn get_hands_script_whole_value_as_map() {
            let reader = Arc::new(LatestReader {
                filled: true,
                ..LatestReader::default()
            });

            let read = eval_latest(reader, r#"forge::latest::get("now_playing").slot_asked"#).await;

            assert_eq!(read.into_string().unwrap(), "now_playing");
        }

        #[rstest]
        #[case::merged(r#"forge::latest::get("donation")"#)]
        #[case::one_platform(r#"forge::latest::get("donation", "twitch")"#)]
        #[tokio::test]
        async fn get_on_empty_slot_returns_unit(#[case] script: &'static str) {
            let read = eval_latest(Arc::new(LatestReader::default()), script).await;

            assert!(read.is_unit());
        }
    }

    mod tts {
        use super::*;

        #[rstest]
        #[case::speak_as(r#"forge::tts::speak_as("piper/en/amy", "hi")"#, Some("piper/en/amy"))]
        #[case::speak(r#"forge::tts::speak("hi")"#, None)]
        #[tokio::test]
        async fn speak_requests_its_voice(
            #[case] script: &'static str,
            #[case] voice: Option<&str>,
        ) {
            let (result, asked) = eval_speaking(Ok(()), script).await;

            assert!(result.is_ok(), "{result:?}");
            assert_eq!(asked, vec![("hi".to_owned(), voice.map(str::to_owned))]);
        }

        #[rstest]
        #[case::unknown_voice(
            r#"forge::tts::speak_as("piper/ghost", "hi")"#,
            ScriptError::UnknownVoice(
                MessageRef::new(MessageCode::from_static("core", "voice_not_installed"))
                    .with_arg("voice", VerbatimText::new("piper/ghost")),
            ),
            "tts::speak_as: core.voice_not_installed (voice=piper/ghost)"
        )]
        #[case::speak_queue_gone(
            r#"forge::tts::speak("hi")"#,
            ScriptError::SpeakQueueUnavailable(MessageRef::new(MessageCode::from_static(
                "speak",
                "queue_gone",
            ))),
            "tts::speak: the speak queue is unavailable: speak.queue_gone"
        )]
        #[case::speak_as_queue_gone(
            r#"forge::tts::speak_as("piper/amy", "hi")"#,
            ScriptError::SpeakQueueUnavailable(MessageRef::new(MessageCode::from_static(
                "speak",
                "queue_gone",
            ))),
            "tts::speak_as: the speak queue is unavailable"
        )]
        #[tokio::test]
        async fn refused_speak_request_fails_naming_call_and_reason(
            #[case] script: &'static str,
            #[case] refusal: ScriptError,
            #[case] expected: &str,
        ) {
            let (result, _) = eval_speaking(Err(refusal), script).await;

            assert_runtime_error_mentions(script, result, expected);
        }
    }
}
