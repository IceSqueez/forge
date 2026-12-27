use std::collections::HashMap;
use std::sync::Arc;

use forge_bus::EventBus;
use forge_events::{EventPublisher, EventSource, ScriptReloaded, TypedEvent};
use forge_script::{ActionScheduler, ScriptCapabilities, ScriptHost, SpeakRequester};
use forge_storage::{GlobalsRepo, ScriptRecord, ScriptRepo, SettingsRepo, StorageError};
use forge_types::{ArgStack, IntegrationAvailability, LatestValueReader, ScriptId};
use tokio::sync::RwLock;
use tracing::warn;

use crate::error::EngineError;
use crate::scheduled_runs::{SchedulingContext, ScriptScheduling};
use crate::script_globals::RuntimeScriptGlobals;

pub struct LoadedScript {
    pub record: ScriptRecord,
}

pub struct ScriptCatalog {
    by_name: RwLock<HashMap<String, Arc<LoadedScript>>>,
    speak_requester: Option<Arc<dyn SpeakRequester>>,
    latest_values: Option<Arc<dyn LatestValueReader>>,
    scheduling: Option<ScriptScheduling>,
}

#[derive(Default)]
pub struct ScriptApiDeps {
    pub speak_requester: Option<Arc<dyn SpeakRequester>>,
    pub latest_values: Option<Arc<dyn LatestValueReader>>,
    pub scheduling: Option<ScriptScheduling>,
}

pub struct OutsideRunParts {
    pub globals: Arc<dyn GlobalsRepo>,
    pub settings: Arc<dyn SettingsRepo>,
    pub publisher: Arc<dyn EventPublisher>,
    pub integrations: Arc<dyn IntegrationAvailability>,
}

impl ScriptCatalog {
    pub fn new(parts: ScriptApiDeps) -> Self {
        let ScriptApiDeps {
            speak_requester,
            latest_values,
            scheduling,
        } = parts;
        Self {
            by_name: RwLock::new(HashMap::new()),
            speak_requester,
            latest_values,
            scheduling,
        }
    }

    pub fn speak_requester(&self) -> Option<Arc<dyn SpeakRequester>> {
        self.speak_requester.clone()
    }

    pub fn latest_values(&self) -> Option<Arc<dyn LatestValueReader>> {
        self.latest_values.clone()
    }

    pub fn action_scheduler(&self, context: SchedulingContext) -> Option<Arc<dyn ActionScheduler>> {
        self.scheduling
            .as_ref()
            .map(|scheduling| scheduling.for_context(context))
    }

    pub fn host_outside_any_run(&self, parts: OutsideRunParts, args: ArgStack) -> ScriptHost {
        let OutsideRunParts {
            globals,
            settings,
            publisher,
            integrations,
        } = parts;
        ScriptHost {
            globals: Arc::new(RuntimeScriptGlobals::new(globals, Arc::clone(&publisher))),
            settings,
            bus: publisher,
            capabilities: ScriptCapabilities {
                speak: self.speak_requester(),
                integrations: Some(integrations),
                latest_values: self.latest_values(),
                scheduler: self.action_scheduler(SchedulingContext::outside_any_run(args)),
            },
        }
    }

    pub async fn load_all(&self, repo: &dyn ScriptRepo) -> Result<(), EngineError> {
        let records = repo.list_enabled().await?;

        let mut new_map = HashMap::new();
        for record in records {
            if !has_valid_syntax(&record) {
                continue;
            }
            new_map.insert(record.name.clone(), Arc::new(LoadedScript { record }));
        }

        *self.by_name.write().await = new_map;
        Ok(())
    }

    pub async fn reload(&self, record: ScriptRecord, bus: &EventBus) -> Result<(), EngineError> {
        forge_script::validate_syntax(&record.body)
            .map_err(|e| EngineError::ScriptCompile(e.to_string()))?;

        let script_id = record.id;
        let script_name = record.name.clone();

        {
            let mut guard = self.by_name.write().await;
            guard.retain(|_, loaded| loaded.record.id != script_id);
            if record.enabled {
                guard.insert(script_name.clone(), Arc::new(LoadedScript { record }));
            }
        }

        bus.publish(
            ScriptReloaded {
                script_id,
                script_name,
            }
            .into_event(EventSource::Core, None),
        );

        Ok(())
    }

    pub async fn remove(&self, id: ScriptId) -> bool {
        let mut guard = self.by_name.write().await;
        let before = guard.len();
        guard.retain(|_, loaded| loaded.record.id != id);
        guard.len() != before
    }

    pub async fn current(
        &self,
        name: &str,
        repo: &dyn ScriptRepo,
    ) -> Result<Option<Arc<LoadedScript>>, StorageError> {
        let runnable = repo
            .get_by_name(name)
            .await?
            .filter(|record| record.enabled && has_valid_syntax(record));
        let mut guard = self.by_name.write().await;
        guard.remove(name);
        Ok(runnable.map(|record| {
            let loaded = Arc::new(LoadedScript { record });
            guard.insert(name.to_owned(), Arc::clone(&loaded));
            loaded
        }))
    }

    pub async fn get_by_name(&self, name: &str) -> Option<Arc<LoadedScript>> {
        self.by_name.read().await.get(name).cloned()
    }
}

fn has_valid_syntax(record: &ScriptRecord) -> bool {
    match forge_script::validate_syntax(&record.body) {
        Ok(()) => true,
        Err(error) => {
            warn!(
                script_id = %record.id,
                script_name = %record.name,
                error = ?error,
                "script has invalid syntax, skipping"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_storage::DataProvider;
    use forge_storage_sqlite::SqliteBackend;
    use forge_types::{ScriptContract, ScriptId};
    use std::sync::Arc;
    use time::OffsetDateTime;

    async fn make_dp() -> Sandboxed<Arc<SqliteBackend>> {
        sandboxed_backend().await.map(Arc::new)
    }

    fn make_record(name: &str, body: &str, enabled: bool) -> ScriptRecord {
        let ts = OffsetDateTime::now_utc();
        ScriptRecord {
            id: ScriptId::new(),
            name: name.to_owned(),
            body: body.to_owned(),
            contract: ScriptContract::default(),
            enabled,
            created_at: ts,
            last_modified: ts,
        }
    }

    fn bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    async fn catalog_loaded_from(records: Vec<ScriptRecord>) -> ScriptCatalog {
        let dp = make_dp().await;
        for record in records {
            dp.script_repo().save(record).await.unwrap();
        }
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();
        registry
    }

    mod load_all {
        use super::*;

        #[tokio::test]
        async fn loads_enabled_script() {
            let registry =
                catalog_loaded_from(vec![make_record("greet", "let x = 1;", true)]).await;

            assert!(registry.get_by_name("greet").await.is_some());
        }

        #[tokio::test]
        async fn leaves_out_disabled_script() {
            let registry =
                catalog_loaded_from(vec![make_record("disabled_script", "let z = 3;", false)])
                    .await;

            assert!(registry.get_by_name("disabled_script").await.is_none());
        }

        #[tokio::test]
        async fn leaves_out_archived_script() {
            let dp = make_dp().await;
            let shelved = make_record("shelved", "let y = 2;", true);
            let shelved_id = shelved.id;
            dp.script_repo().save(shelved).await.unwrap();
            assert!(dp.script_repo().archive_script(shelved_id).await.unwrap());
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());

            registry.load_all(dp.script_repo().as_ref()).await.unwrap();

            assert!(registry.get_by_name("shelved").await.is_none());
        }

        #[tokio::test]
        async fn skips_script_with_invalid_syntax() {
            let registry = catalog_loaded_from(vec![
                make_record("valid_script", "let x = 1;", true),
                make_record("broken_script", "@@@not valid rhai@@@", true),
            ])
            .await;

            assert_eq!(
                (
                    registry.get_by_name("valid_script").await.is_some(),
                    registry.get_by_name("broken_script").await.is_some()
                ),
                (true, false)
            );
        }
    }

    mod get_by_name {
        use super::*;

        #[tokio::test]
        async fn finds_loaded_script() {
            let registry =
                catalog_loaded_from(vec![make_record("my_script", "let x = 42;", true)]).await;

            let found = registry.get_by_name("my_script").await;

            assert_eq!(
                found.map(|entry| entry.record.name.clone()).as_deref(),
                Some("my_script")
            );
        }

        #[tokio::test]
        async fn returns_none_for_unknown_name() {
            let registry = catalog_loaded_from(Vec::new()).await;

            assert!(registry.get_by_name("nonexistent").await.is_none());
        }
    }

    mod remove {
        use super::*;

        async fn loaded_greet() -> (ScriptCatalog, ScriptId) {
            let record = make_record("greet", "let x = 1;", true);
            let id = record.id;
            (catalog_loaded_from(vec![record]).await, id)
        }

        #[tokio::test]
        async fn takes_loaded_script_out_of_reach() {
            let (registry, id) = loaded_greet().await;

            registry.remove(id).await;

            assert!(registry.get_by_name("greet").await.is_none());
        }

        #[tokio::test]
        async fn reports_whether_script_was_loaded() {
            let (registry, id) = loaded_greet().await;

            let removals = [registry.remove(id).await, registry.remove(id).await];

            assert_eq!(removals, [true, false]);
        }
    }

    mod reload {
        use super::*;

        #[tokio::test]
        async fn adds_new_entry() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());

            registry
                .reload(make_record("fresh_script", "let x = 1;", true), &bus())
                .await
                .unwrap();

            assert!(registry.get_by_name("fresh_script").await.is_some());
        }

        #[tokio::test]
        async fn publishes_script_reloaded_naming_script() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
            let bus = bus();
            let mut sub = bus.subscribe();

            registry
                .reload(make_record("fresh_script", "let x = 1;", true), &bus)
                .await
                .unwrap();

            let event = tokio::time::timeout(forge_test_support::HANG_GUARD, sub.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (event.kind.as_str(), event.payload["script_name"].as_str()),
                ("script.reloaded", Some("fresh_script"))
            );
        }

        #[tokio::test]
        async fn replaces_existing_entry() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
            let bus = bus();
            let original = make_record("editable", "let x = 1;", true);
            registry.reload(original.clone(), &bus).await.unwrap();

            registry
                .reload(
                    ScriptRecord {
                        body: "let x = 2;".to_owned(),
                        ..original
                    },
                    &bus,
                )
                .await
                .unwrap();

            let found = registry.get_by_name("editable").await.unwrap();
            assert_eq!(found.record.body, "let x = 2;");
        }

        #[tokio::test]
        async fn concurrent_reads_do_not_deadlock() {
            let registry = Arc::new(ScriptCatalog::new(crate::ScriptApiDeps::default()));
            registry
                .reload(
                    make_record("concurrent_script", "let v = 99;", true),
                    &bus(),
                )
                .await
                .unwrap();

            let readers: Vec<_> = (0..10)
                .map(|_| {
                    let reg = Arc::clone(&registry);
                    tokio::spawn(async move {
                        for _ in 0..50 {
                            reg.get_by_name("concurrent_script").await;
                        }
                    })
                })
                .collect();
            let writer = {
                let reg = Arc::clone(&registry);
                tokio::spawn(async move {
                    let bus = bus();
                    for i in 0..10u32 {
                        let r = make_record("concurrent_script", &format!("let v = {i};"), true);
                        reg.reload(r, &bus).await.unwrap();
                    }
                })
            };
            for handle in readers {
                handle.await.unwrap();
            }
            writer.await.unwrap();

            assert!(registry.get_by_name("concurrent_script").await.is_some());
        }

        #[tokio::test]
        async fn rejects_invalid_syntax_with_compile_error() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());

            let result = registry
                .reload(make_record("broken", "@@@invalid@@@", true), &bus())
                .await;

            assert!(
                matches!(result, Err(EngineError::ScriptCompile(_))),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn publishes_nothing_on_compile_failure() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
            let bus = bus();
            let mut sub = bus.subscribe();

            let rejected = registry
                .reload(make_record("broken", "@@@invalid@@@", true), &bus)
                .await;

            assert!(rejected.is_err());
            assert!(matches!(sub.try_recv(), Ok(None)));
        }

        #[tokio::test]
        async fn takes_disabled_script_out_of_reach() {
            let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
            let bus = bus();
            let enabled = make_record("greet", "1", true);
            registry.reload(enabled.clone(), &bus).await.unwrap();

            registry
                .reload(
                    ScriptRecord {
                        enabled: false,
                        ..enabled
                    },
                    &bus,
                )
                .await
                .unwrap();

            assert!(registry.get_by_name("greet").await.is_none());
        }
    }

    mod action_scheduler {
        use super::*;

        #[test]
        fn is_none_without_scheduling() {
            let registry = ScriptCatalog::new(ScriptApiDeps::default());

            let scheduler =
                registry.action_scheduler(SchedulingContext::outside_any_run(ArgStack::new()));

            assert!(scheduler.is_none());
        }
    }

    mod host_outside_any_run {
        use super::*;

        struct RecordingSpeaker(std::sync::Mutex<Vec<(String, Option<String>)>>);

        #[async_trait::async_trait]
        impl SpeakRequester for RecordingSpeaker {
            async fn speak(
                &self,
                text: String,
                voice: Option<String>,
            ) -> Result<(), forge_script::ScriptError> {
                self.0.lock().unwrap().push((text, voice));
                Ok(())
            }

            async fn skip(&self) {}

            async fn clear(&self) {}
        }

        struct DonationReader;

        impl LatestValueReader for DonationReader {
            fn latest(
                &self,
                slot: &str,
                _: forge_types::LatestScope<'_>,
            ) -> Option<forge_types::LatestValue> {
                (slot == forge_types::LATEST_DONATION_SLOT).then(|| {
                    forge_types::LatestValue::new(
                        "donatello",
                        OffsetDateTime::UNIX_EPOCH,
                        std::collections::BTreeMap::from([(
                            forge_types::latest_fields::USER_NAME.to_owned(),
                            forge_types::Variant::String("ice".to_owned()),
                        )]),
                    )
                })
            }
        }

        struct TwitchDisabled;

        impl IntegrationAvailability for TwitchDisabled {
            fn is_disabled(&self, integration: &forge_types::IntegrationId) -> bool {
                integration.as_str() == "twitch"
            }
        }

        async fn run_outside_any_run(
            catalog: &ScriptCatalog,
            body: &str,
        ) -> Result<forge_script::RunResult, forge_script::ScriptError> {
            let dp = make_dp().await;
            let host = catalog.host_outside_any_run(
                OutsideRunParts {
                    globals: dp.globals_repo(),
                    settings: dp.settings_repo(),
                    publisher: Arc::new(forge_events::test_support::NullPublisher),
                    integrations: Arc::new(TwitchDisabled),
                },
                ArgStack::new(),
            );
            forge_script::run_inline(
                body.to_owned(),
                ScriptContract::default(),
                ArgStack::new(),
                host,
                ScriptId::new(),
            )
            .await
        }

        #[tokio::test]
        async fn speaks_through_catalog_speaker() {
            let speaker = Arc::new(RecordingSpeaker(std::sync::Mutex::default()));
            let catalog = ScriptCatalog::new(ScriptApiDeps {
                speak_requester: Some(Arc::clone(&speaker) as Arc<dyn SpeakRequester>),
                ..ScriptApiDeps::default()
            });

            let run =
                run_outside_any_run(&catalog, r#"forge::tts::speak_as("alto", "hello")"#).await;

            assert!(run.is_ok(), "{run:?}");
            assert_eq!(
                *speaker.0.lock().unwrap(),
                [("hello".to_owned(), Some("alto".to_owned()))]
            );
        }

        #[tokio::test]
        async fn reads_latest_values_from_catalog_reader() {
            let catalog = ScriptCatalog::new(ScriptApiDeps {
                latest_values: Some(Arc::new(DonationReader)),
                ..ScriptApiDeps::default()
            });

            let run = run_outside_any_run(&catalog, r#"forge::latest::get("donation").user_name"#)
                .await
                .unwrap();

            assert_eq!(run.output_display.as_deref(), Some("ice"));
        }

        #[tokio::test]
        async fn refuses_send_to_disabled_integration() {
            let catalog = ScriptCatalog::new(ScriptApiDeps::default());

            let run =
                run_outside_any_run(&catalog, r#"forge::chat::send("twitch", "hello")"#).await;

            let expected = format!("{} (integration=twitch)", forge_types::INTEGRATION_DISABLED);
            assert!(
                matches!(&run, Err(forge_script::ScriptError::Runtime { reason, .. }) if reason.contains(&expected)),
                "{run:?}"
            );
        }
    }
}
