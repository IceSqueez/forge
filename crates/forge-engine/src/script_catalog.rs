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

    #[tokio::test]
    async fn load_all_includes_only_enabled_scripts() {
        let dp = make_dp().await;
        let r1 = make_record("greet", "let x = 1;", true);
        let r2 = make_record("farewell", "let y = 2;", true);
        let r3 = make_record("disabled_script", "let z = 3;", false);

        dp.script_repo().save(r1).await.unwrap();
        dp.script_repo().save(r2).await.unwrap();
        dp.script_repo().save(r3).await.unwrap();

        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        assert!(registry.get_by_name("greet").await.is_some());
        assert!(registry.get_by_name("farewell").await.is_some());
        assert!(registry.get_by_name("disabled_script").await.is_none());
    }

    #[tokio::test]
    async fn load_all_leaves_out_an_archived_script() {
        let dp = make_dp().await;
        let kept = make_record("kept", "let x = 1;", true);
        let shelved = make_record("shelved", "let y = 2;", true);
        let shelved_id = shelved.id;
        dp.script_repo().save(kept).await.unwrap();
        dp.script_repo().save(shelved).await.unwrap();
        assert!(dp.script_repo().archive_script(shelved_id).await.unwrap());

        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        assert_eq!(
            (
                registry.get_by_name("kept").await.is_some(),
                registry.get_by_name("shelved").await.is_some()
            ),
            (true, false)
        );
    }

    #[tokio::test]
    async fn remove_takes_a_loaded_script_out_of_reach_and_reports_whether_it_was_loaded() {
        let dp = make_dp().await;
        let record = make_record("greet", "let x = 1;", true);
        let id = record.id;
        dp.script_repo().save(record).await.unwrap();
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        let removals = [registry.remove(id).await, registry.remove(id).await];

        assert_eq!(
            (removals, registry.get_by_name("greet").await.is_some()),
            ([true, false], false)
        );
    }

    #[tokio::test]
    async fn load_all_skips_scripts_with_invalid_syntax() {
        let dp = make_dp().await;
        let valid = make_record("valid_script", "let x = 1;", true);
        let invalid = make_record("broken_script", "@@@not valid rhai@@@", true);

        dp.script_repo().save(valid).await.unwrap();
        dp.script_repo().save(invalid).await.unwrap();

        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        assert!(registry.get_by_name("valid_script").await.is_some());
        assert!(registry.get_by_name("broken_script").await.is_none());
    }

    #[tokio::test]
    async fn get_by_name_finds_loaded_script() {
        let dp = make_dp().await;
        let record = make_record("my_script", "let x = 42;", true);
        dp.script_repo().save(record).await.unwrap();

        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        let found = registry.get_by_name("my_script").await;
        assert!(found.is_some());
        assert_eq!(found.unwrap().record.name, "my_script");
    }

    #[tokio::test]
    async fn get_by_name_returns_none_for_unknown() {
        let dp = make_dp().await;
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        registry.load_all(dp.script_repo().as_ref()).await.unwrap();

        let found = registry.get_by_name("nonexistent").await;
        assert!(found.is_none());
    }

    #[tokio::test]
    async fn reload_adds_new_entry_and_emits_event() {
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let mut sub = bus.subscribe();

        let record = make_record("fresh_script", "let x = 1;", true);
        let expected_name = record.name.clone();

        registry.reload(record, &bus).await.unwrap();

        assert!(registry.get_by_name(&expected_name).await.is_some());

        let event = tokio::time::timeout(forge_test_support::HANG_GUARD, sub.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(event.kind, "script.reloaded");
        assert_eq!(
            event.payload["script_name"].as_str(),
            Some(expected_name.as_str())
        );
    }

    #[tokio::test]
    async fn reload_replaces_existing_entry() {
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let id = ScriptId::new();
        let ts = OffsetDateTime::now_utc();

        let original = ScriptRecord {
            id,
            name: "editable".to_owned(),
            body: "let x = 1;".to_owned(),
            contract: ScriptContract::default(),
            enabled: true,
            created_at: ts,
            last_modified: ts,
        };
        registry.reload(original, &bus).await.unwrap();

        let updated = ScriptRecord {
            id,
            name: "editable".to_owned(),
            body: "let x = 2;".to_owned(),
            contract: ScriptContract::default(),
            enabled: true,
            created_at: ts,
            last_modified: ts,
        };
        registry.reload(updated, &bus).await.unwrap();

        let found = registry.get_by_name("editable").await.unwrap();
        assert_eq!(found.record.body, "let x = 2;");
    }

    #[tokio::test]
    async fn concurrent_reads_and_reload_do_not_deadlock() {
        let registry = Arc::new(ScriptCatalog::new(crate::ScriptApiDeps::default()));
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );

        let seed = make_record("concurrent_script", "let v = 99;", true);
        registry.reload(seed, &bus).await.unwrap();

        let readers: Vec<_> = (0..10)
            .map(|_| {
                let reg = Arc::clone(&registry);
                tokio::spawn(async move {
                    for _ in 0..50 {
                        let _ = reg.get_by_name("concurrent_script").await;
                    }
                })
            })
            .collect();

        let writer = {
            let reg = Arc::clone(&registry);
            let bus_clone = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            tokio::spawn(async move {
                for i in 0..10u32 {
                    let r = make_record("concurrent_script", &format!("let v = {i};"), true);
                    reg.reload(r, &bus_clone).await.unwrap();
                }
            })
        };

        for handle in readers {
            handle.await.unwrap();
        }
        writer.await.unwrap();

        let found = registry.get_by_name("concurrent_script").await;
        assert!(
            found.is_some(),
            "script must still be present after concurrent access"
        );
    }

    #[tokio::test]
    async fn reload_rejects_invalid_syntax() {
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let mut sub = bus.subscribe();

        let bad = make_record("broken", "@@@invalid@@@", true);
        let result = registry.reload(bad, &bus).await;
        assert!(
            matches!(result, Err(EngineError::ScriptCompile(_))),
            "invalid syntax must return Compile error"
        );
        assert!(registry.get_by_name("broken").await.is_none());

        assert!(
            matches!(sub.try_recv(), Ok(None)),
            "no event should be published on compile failure"
        );
    }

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
    async fn a_run_outside_any_action_speaks_through_the_catalog_speaker() {
        let speaker = Arc::new(RecordingSpeaker(std::sync::Mutex::default()));
        let catalog = ScriptCatalog::new(ScriptApiDeps {
            speak_requester: Some(Arc::clone(&speaker) as Arc<dyn SpeakRequester>),
            ..ScriptApiDeps::default()
        });

        let run = run_outside_any_run(&catalog, r#"forge::tts::speak_as("alto", "hello")"#).await;

        assert!(run.is_ok(), "{run:?}");
        assert_eq!(
            *speaker.0.lock().unwrap(),
            [("hello".to_owned(), Some("alto".to_owned()))]
        );
    }

    #[tokio::test]
    async fn a_run_outside_any_action_reads_latest_values_from_the_catalog_reader() {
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
    async fn a_run_outside_any_action_refuses_a_send_to_a_disabled_integration() {
        let catalog = ScriptCatalog::new(ScriptApiDeps::default());

        let run = run_outside_any_run(&catalog, r#"forge::chat::send("twitch", "hello")"#).await;

        match run {
            Err(forge_script::ScriptError::Runtime { reason, .. }) => assert!(
                reason.contains(&format!(
                    "{} (integration=twitch)",
                    forge_types::INTEGRATION_DISABLED
                )),
                "{reason}"
            ),
            other => panic!("expected the disabled integration to refuse the send, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn reload_of_a_disabled_script_takes_it_out_of_reach() {
        let registry = ScriptCatalog::new(crate::ScriptApiDeps::default());
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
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
