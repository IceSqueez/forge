use std::sync::Arc;

use forge_integration_lifecycle::{
    IntegrationFactory, IntegrationGate, IntegrationStartError, IntegrationSupervisor,
    RunningIntegration,
};
use forge_storage::{SettingsRepo, StorageError};
use forge_types::IntegrationId;

use crate::integrations::{BuiltinObject, BuiltinRegistry};

struct IdleFactory(IntegrationId);

#[async_trait::async_trait]
impl IntegrationFactory<BuiltinObject> for IdleFactory {
    fn id(&self) -> IntegrationId {
        self.0.clone()
    }

    async fn is_configured(&self) -> Result<bool, StorageError> {
        Ok(true)
    }

    async fn start(&self) -> Result<RunningIntegration<BuiltinObject>, IntegrationStartError> {
        Ok(RunningIntegration::idle())
    }
}

pub fn idle_supervisor(
    rt: &tokio::runtime::Runtime,
    settings: Arc<dyn SettingsRepo>,
    ids: &[IntegrationId],
) -> IntegrationSupervisor<BuiltinObject> {
    let _entered = rt.enter();
    IntegrationSupervisor::launch(
        ids.iter()
            .map(|id| {
                Arc::new(IdleFactory(id.clone())) as Arc<dyn IntegrationFactory<BuiltinObject>>
            })
            .collect(),
        settings,
        IntegrationGate::new(),
        Arc::new(BuiltinRegistry::default()),
        forge_audience_state::spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
    )
}
