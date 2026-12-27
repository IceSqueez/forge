#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]

pub(crate) mod stub_provider;

use std::sync::Arc;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::EventPublisher;
use forge_overlay::{OverlayConfig, OverlayKindRegistry, SampleContext, register_builtin_kinds};
use forge_overlay_delivery::{
    LatestValues, OverlayFrameSink, OverlayReceivers, OverlaySampleSource,
};
use forge_registry::SubActionRegistry;
use forge_runtime::{FrozenRuntime, RuntimeWiring, RuntimeWiringParts};
use forge_storage::{DataProvider, OverlayDefinition, OverlayId};
use forge_types::{OverlayCredential, Shared, SubActionStep, SystemWallClock, Variant};
use stub_provider::StubProvider;
use time::OffsetDateTime;

const PAGE_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";

pub(crate) fn log_write_step(message: &str) -> SubActionStep {
    SubActionStep {
        kind_id: "core.log.write".to_owned(),
        config: std::collections::BTreeMap::from([(
            "message".to_owned(),
            Variant::String(message.to_owned()),
        )]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

pub(crate) fn overlay_definition(
    id: &str,
    display_name: &str,
    kind_id: &str,
    config: OverlayConfig,
) -> OverlayDefinition {
    OverlayDefinition {
        id: OverlayId::new(id),
        display_name: display_name.to_owned(),
        kind_id: kind_id.to_owned(),
        enabled: true,
        position: 0,
        config,
        config_schema_version: 1,
        generator_version: 0,
        source_overrides: Vec::new(),
        credential: OverlayCredential::new(PAGE_CREDENTIAL),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    }
}

pub(crate) fn sample_of(definition: &OverlayDefinition) -> OverlayConfig {
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).unwrap();
    let descriptor = kinds
        .get(&definition.kind_id)
        .unwrap_or_else(|| panic!("the kind {} does not ship", definition.kind_id));
    forge_overlay::effective_overlay_config(descriptor, &definition.config)
}

pub(crate) struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

struct NoPages;

#[async_trait]
impl OverlayFrameSink for NoPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

pub(crate) fn no_pages() -> Arc<dyn OverlayFrameSink> {
    Arc::new(NoPages)
}

pub(crate) fn builtin_overlay_kinds() -> Arc<OverlayKindRegistry> {
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).unwrap();
    Arc::new(kinds)
}

pub(crate) async fn wiring_parts(
    provider: Arc<dyn DataProvider>,
    bus: Arc<EventBus>,
) -> RuntimeWiringParts {
    let latest_values = LatestValues::load(
        provider.latest_value_repo(),
        Arc::clone(&bus) as Arc<dyn EventPublisher>,
        Shared::new(String::new()),
    )
    .await;
    RuntimeWiringParts {
        paths: forge_paths::AppPaths::at(std::env::temp_dir().join("forge-tests")),
        config: forge_engine::EngineTunables::default(),
        os: forge_registry::OsPorts::unavailable(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        bus,
        provider,
        latest_values,
        script_speech: None,
        overlay_speech: None,
        overlay_kinds: builtin_overlay_kinds(),
        overlay_frames: no_pages(),
        clock: Arc::new(SystemWallClock),
        chat_echo_bounds: |_| {
            forge_platform_core::ChatEchoBounds::over_gateway(std::time::Duration::from_secs(30))
        },
    }
}

pub(crate) fn with_every_core_step(mut wiring: RuntimeWiring) -> RuntimeWiring {
    wiring.register_core_sub_actions().unwrap();
    wiring.register_scheduled_run_sub_actions().unwrap();
    wiring
}

pub(crate) async fn frozen_runtime(parts: RuntimeWiringParts) -> FrozenRuntime {
    with_every_core_step(RuntimeWiring::new(parts))
        .freeze()
        .await
}

pub(crate) async fn core_steps() -> Arc<SubActionRegistry> {
    let provider: Arc<dyn DataProvider> = Arc::new(StubProvider::idle());
    let bus = EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    );
    frozen_runtime(wiring_parts(provider, bus).await)
        .await
        .sub_action_registry
}

pub(crate) fn core_steps_off_any_runtime() -> Arc<SubActionRegistry> {
    std::thread::spawn(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(core_steps())
    })
    .join()
    .unwrap()
}
