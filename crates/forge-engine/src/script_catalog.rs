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
