use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{
    EventPublisher, EventSource, GlobalDeleted, GlobalIncremented, GlobalSet, TypedEvent,
};
use forge_script::{GlobalDeletion, GlobalIncrement, ScriptError, ScriptGlobals};
use forge_storage::{GlobalsRepo, StorageError};
use forge_types::{EventId, Variant};

pub(crate) struct GlobalMutation<'a> {
    pub globals: &'a dyn GlobalsRepo,
    pub publisher: &'a dyn EventPublisher,
    pub source: EventSource,
    pub caused_by: EventId,
}

impl GlobalMutation<'_> {
    pub(crate) async fn set(
        &self,
        key: &str,
        value: Variant,
        persisted: bool,
    ) -> Result<Option<Variant>, StorageError> {
        let previous = self.previous(key).await;
        let new_value_json = value.to_plain_json();
        let prev_value_json = previous
            .as_ref()
            .map(Variant::to_plain_json)
            .unwrap_or(serde_json::Value::Null);
        self.globals.set(key, value, persisted).await?;
        self.publish(GlobalSet {
            key: key.to_owned(),
            new_value: new_value_json,
            prev_value: prev_value_json,
            persisted: None,
            via: None,
        });
        Ok(previous)
    }

    pub(crate) async fn increment(
        &self,
        key: &str,
        delta: i64,
    ) -> Result<GlobalIncrement, StorageError> {
        let previous = self.previous(key).await;
        let current = self.globals.incr(key, delta).await?;
        self.publish(GlobalIncremented {
            key: key.to_owned(),
            delta,
            new_value: current.to_plain_json(),
        });
        Ok(GlobalIncrement { previous, current })
    }

    pub(crate) async fn delete(&self, key: &str) -> Result<GlobalDeletion, StorageError> {
        let previous = self.previous(key).await;
        if !self.globals.delete(key).await? {
            return Ok(GlobalDeletion::Missing);
        }
        self.publish(GlobalDeleted {
            key: key.to_owned(),
        });
        Ok(GlobalDeletion::Deleted { previous })
    }

    async fn previous(&self, key: &str) -> Option<Variant> {
        match self.globals.peek(key).await {
            Ok(previous) => previous,
            Err(error) => {
                tracing::warn!(key, %error, "previous global value could not be read");
                None
            }
        }
    }

    fn publish(&self, payload: impl TypedEvent) {
        payload.publish(self.publisher, self.source, Some(self.caused_by));
    }
}

pub struct RuntimeScriptGlobals {
    globals: Arc<dyn GlobalsRepo>,
    publisher: Arc<dyn EventPublisher>,
}

impl RuntimeScriptGlobals {
    pub fn new(globals: Arc<dyn GlobalsRepo>, publisher: Arc<dyn EventPublisher>) -> Self {
        Self { globals, publisher }
    }

    fn mutation(&self, caused_by: EventId) -> GlobalMutation<'_> {
        GlobalMutation {
            globals: self.globals.as_ref(),
            publisher: self.publisher.as_ref(),
            source: EventSource::Rhai,
            caused_by,
        }
    }
}

#[async_trait]
impl ScriptGlobals for RuntimeScriptGlobals {
    async fn get(&self, key: &str) -> Result<Option<Variant>, ScriptError> {
        Ok(self.globals.get(key).await?)
    }

    async fn set(
        &self,
        key: &str,
        value: Variant,
        persisted: bool,
        caused_by: EventId,
    ) -> Result<Option<Variant>, ScriptError> {
        Ok(self.mutation(caused_by).set(key, value, persisted).await?)
    }

    async fn increment(
        &self,
        key: &str,
        delta: i64,
        caused_by: EventId,
    ) -> Result<GlobalIncrement, ScriptError> {
        Ok(self.mutation(caused_by).increment(key, delta).await?)
    }

    async fn delete(&self, key: &str, caused_by: EventId) -> Result<GlobalDeletion, ScriptError> {
        Ok(self.mutation(caused_by).delete(key).await?)
    }
}
