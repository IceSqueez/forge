use std::sync::Arc;

use forge_engine::QueueSchedulerHandle;
use forge_overlay::OverlayKindRegistry;
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_runtime::ScriptCatalog;
use forge_storage::{DataProvider, DatabaseFileSchema, SettingsCatalog};
use forge_transfer::{ClosureRegistries, PackInventory, load_pack_inventory};
use tokio::runtime::Handle;

use crate::data_flows::maintenance_failure::transfer_failure;
use crate::shared::repo_failure::RepoFailure;

#[derive(Clone)]
pub(crate) struct PackServices {
    pub(crate) backend: Arc<dyn DataProvider>,
    pub(crate) settings_catalog: Arc<SettingsCatalog>,
    pub(crate) sub_actions: Arc<SubActionRegistry>,
    pub(crate) triggers: Arc<TriggerRegistry>,
    pub(crate) overlay_kinds: Arc<OverlayKindRegistry>,
    pub(crate) overlays: OverlayServiceHandle,
    pub(crate) overlay_samples: Arc<dyn OverlaySampleSource>,
    pub(crate) scheduler: QueueSchedulerHandle,
    pub(crate) scripts: Arc<ScriptCatalog>,
    pub(crate) database_schema: Arc<dyn DatabaseFileSchema>,
    pub(crate) rt_handle: Handle,
}

#[derive(Clone)]
pub(crate) struct PackSource {
    pub(crate) inventory: Arc<PackInventory>,
}

impl PackServices {
    pub(crate) fn registries(&self) -> ClosureRegistries<'_> {
        ClosureRegistries {
            sub_actions: &self.sub_actions,
            triggers: &self.triggers,
            overlays: &self.overlay_kinds,
        }
    }

    pub(crate) async fn load_source(&self) -> Result<PackSource, RepoFailure> {
        let inventory = load_pack_inventory(self.backend.as_ref())
            .await
            .map_err(transfer_failure)?;
        Ok(PackSource {
            inventory: Arc::new(inventory),
        })
    }
}
