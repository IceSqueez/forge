#![expect(clippy::unwrap_used, reason = "test fixtures fail loudly by design")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_bus::EventBus;
use forge_engine::QueueScheduler;
use forge_engine::ScriptCatalog;
use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_overlay_delivery::OverlayServiceHandle;
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_storage::settings::core_settings::SERVER_OVERLAY_ROOT;
use forge_storage::{
    DataProvider, OverlayConfig, OverlayDefinition, OverlayId, SettingsCatalog, write_setting,
};
use forge_transfer::{
    PackExportRequest, PackImportPlan, PackMetadata, StagedPack, plan_pack_import,
    resolve_pack_closure, stage_pack, write_pack,
};
use forge_types::{Action, ActionId, Queue, QueueId};
use ulid::Ulid;

use forge_bus::NullEventLogRepo;
use forge_host::test_support::pack_fixture::Store;
use forge_host::test_support::{
    NeutralOverlaySamples, NoOverlayPages, sqlite_database_schema, stub_action_engine,
};
use forge_test_support::action_running;

use crate::PackServices;

pub const PACK_NAME: &str = "Alerts pack";
pub const PACKED_OVERLAY_NAME: &str = "Packed chat";

pub struct PackWorld {
    pub services: PackServices,
    store: Store,
}

impl PackWorld {
    pub fn data_dir(&self) -> PathBuf {
        self.store.data_dir().to_path_buf()
    }

    pub fn overlay_root(&self) -> PathBuf {
        self.store.overlay_root()
    }

    pub fn provider(&self) -> &Arc<dyn DataProvider> {
        &self.services.backend
    }

    pub fn with_runtime(&self, rt: &tokio::runtime::Runtime) -> PackServices {
        PackServices {
            rt_handle: rt.handle().clone(),
            ..self.services.clone()
        }
    }
}

pub fn pack_world(rt: &tokio::runtime::Runtime) -> PackWorld {
    rt.block_on(async {
        let store = Store::open().await;
        let provider = Arc::clone(&store.provider);
        let overlay_root = store.overlay_root();
        write_setting(
            provider.settings_repo().as_ref(),
            &SERVER_OVERLAY_ROOT,
            &Some(overlay_root.display().to_string()),
        )
        .await
        .unwrap();
        let mut kinds = OverlayKindRegistry::new();
        register_builtin_kinds(&mut kinds).unwrap();
        let kinds = Arc::new(kinds);
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let overlays = OverlayServiceHandle::new(forge_overlay_delivery::OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: provider.overlay_repo(),
            settings: provider.settings_repo(),
            kinds: Arc::clone(&kinds),
            bus: Arc::clone(&bus),
            frames: Arc::new(NoOverlayPages),
            media: None,
            speaker: None,
            latest: None,
        });
        let engine = stub_action_engine(Arc::clone(&bus));
        let scheduler = QueueScheduler::spawn(engine, bus, Vec::new());
        PackWorld {
            services: PackServices {
                backend: provider,
                settings_catalog: Arc::new(SettingsCatalog::core()),
                sub_actions: Arc::new(SubActionRegistry::new()),
                triggers: Arc::new(TriggerRegistry::new()),
                overlay_kinds: kinds,
                overlays,
                overlay_samples: Arc::new(NeutralOverlaySamples),
                scheduler,
                scripts: Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
                database_schema: sqlite_database_schema(),
                rt_handle: rt.handle().clone(),
            },
            store,
        }
    })
}

pub fn queue_named(name: &str) -> Queue {
    Queue {
        id: QueueId::new(),
        name: name.to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    }
}

pub fn seed_queued_action(
    rt: &tokio::runtime::Runtime,
    world: &PackWorld,
    action_name: &str,
    queue: &Queue,
) -> ActionId {
    let action = Action {
        queue_id: queue.id,
        ..action_running(action_name, Vec::new())
    };
    rt.block_on(async {
        world.provider().queue_repo().save(queue).await.unwrap();
        world.provider().action_repo().save(&action).await.unwrap();
    });
    action.id
}

pub fn export_pack(rt: &tokio::runtime::Runtime, world: &PackWorld, roots: &[ActionId]) -> PathBuf {
    export_pack_carrying(rt, world, roots, &[])
}

pub fn seed_overlay(
    rt: &tokio::runtime::Runtime,
    world: &PackWorld,
    kind_id: &str,
    config: OverlayConfig,
) -> OverlayDefinition {
    let schema = world
        .services
        .overlay_kinds
        .get(kind_id)
        .unwrap()
        .config_schema_version();
    rt.block_on(async {
        let repo = world.provider().overlay_repo();
        let mut overlay = repo
            .create(PACKED_OVERLAY_NAME, kind_id, schema)
            .await
            .unwrap();
        overlay.config = config;
        repo.save(&overlay).await.unwrap();
        overlay
    })
}

pub fn export_pack_carrying(
    rt: &tokio::runtime::Runtime,
    world: &PackWorld,
    roots: &[ActionId],
    overlays: &[OverlayId],
) -> PathBuf {
    rt.block_on(async {
        let source = world.services.load_source().await.unwrap();
        let mut selection =
            resolve_pack_closure(&source.inventory, world.services.registries(), roots).unwrap();
        selection.overlays.extend(overlays.iter().cloned());
        write_pack(PackExportRequest {
            provider: Arc::clone(world.provider()),
            inventory: source.inventory.as_ref().clone(),
            selection,
            metadata: PackMetadata {
                name: PACK_NAME.to_owned(),
                author: String::new(),
                description: String::new(),
            },
            overlay_root: world.overlay_root(),
            destination: world
                .data_dir()
                .join(format!("{}.forgebundle", Ulid::generate())),
        })
        .await
        .unwrap()
    })
}

pub fn stage_into(
    rt: &tokio::runtime::Runtime,
    world: &PackWorld,
    bundle: &Path,
) -> (StagedPack, PackImportPlan) {
    rt.block_on(async {
        let staged = stage_pack(bundle.to_path_buf(), world.data_dir())
            .await
            .unwrap();
        let source = world.services.load_source().await.unwrap();
        let plan =
            plan_pack_import(&staged, &source.inventory, world.services.registries()).unwrap();
        (staged, plan)
    })
}
