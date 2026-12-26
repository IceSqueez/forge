use std::sync::Arc;

use forge_engine::QueueSchedulerHandle;
use forge_engine::ScriptCatalog;
use forge_overlay::OverlayKindRegistry;
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_storage::{DataProvider, DatabaseFileSchema, SettingsCatalog};
use forge_transfer::{ClosureRegistries, PackInventory, load_pack_inventory};
use tokio::runtime::Handle;

use crate::maintenance_failure::transfer_failure;
use forge_ui_base::RepoFailure;

#[derive(Clone)]
pub struct PackServices {
    pub backend: Arc<dyn DataProvider>,
    pub settings_catalog: Arc<SettingsCatalog>,
    pub sub_actions: Arc<SubActionRegistry>,
    pub triggers: Arc<TriggerRegistry>,
    pub overlay_kinds: Arc<OverlayKindRegistry>,
    pub overlays: OverlayServiceHandle,
    pub overlay_samples: Arc<dyn OverlaySampleSource>,
    pub scheduler: QueueSchedulerHandle,
    pub scripts: Arc<ScriptCatalog>,
    pub database_schema: Arc<dyn DatabaseFileSchema>,
    pub rt_handle: Handle,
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
