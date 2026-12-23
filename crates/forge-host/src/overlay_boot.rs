use std::sync::Arc;

use forge_bus::{DateNamesHandle, EventBus};
use forge_engine::{ActionsService, Catalog};
use forge_net::TaskOwner;
use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_overlay_delivery::{
    MaterializePass, OverlayConnectFanout, OverlayConnectListener, OverlayDeliveryError,
    OverlaySampleSource, OverlaySamples, OverlayServiceHandle, OverlayWiringService,
    spawn_chat_removal_feed, spawn_latest_overlay_feed,
};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_runtime::{DonationIngest, DonationOverlayAudience};
use forge_server::DeliveryHub;
use forge_storage::DataProvider;
use forge_transfer::{
    SetAsideSweep, sweep_abandoned_overlay_imports, sweep_set_aside_overlay_files,
};

use crate::boot_warnings::{BootWarning, BootWarnings};
use crate::host_handles::OverlayHandles;

pub(crate) fn build_overlay_kinds(warnings: &mut BootWarnings) -> Arc<OverlayKindRegistry> {
    let mut kinds = OverlayKindRegistry::new();
    if let Err(e) = register_builtin_kinds(&mut kinds) {
        tracing::error!(error = %e, "overlay type registration failed");
        warnings.record(BootWarning::OverlayTypes);
    }
    Arc::new(kinds)
}

pub(crate) struct OverlayInputs<'a> {
    pub(crate) backend: &'a Arc<dyn DataProvider>,
    pub(crate) bus: &'a Arc<EventBus>,
    pub(crate) services: &'a TaskOwner,
    pub(crate) catalog: &'a Arc<Catalog>,
    pub(crate) sub_actions: &'a Arc<SubActionRegistry>,
    pub(crate) triggers: &'a Arc<TriggerRegistry>,
    pub(crate) donations: &'a Arc<DonationIngest>,
    pub(crate) delivery_hub: &'a DeliveryHub,
    pub(crate) service: OverlayServiceHandle,
    pub(crate) kinds: Arc<OverlayKindRegistry>,
    pub(crate) date_names: DateNamesHandle,
}

pub(crate) async fn start_overlays(
    inputs: OverlayInputs<'_>,
) -> (
    OverlayHandles,
    Result<MaterializePass, OverlayDeliveryError>,
) {
    let OverlayInputs {
        backend,
        bus,
        services,
        catalog,
        sub_actions,
        triggers,
        donations,
        delivery_hub,
        service,
        kinds,
        date_names,
    } = inputs;
    let actions = Arc::new(ActionsService::new(
        backend.action_repo(),
        backend.queue_repo(),
        backend.history_repo(),
        backend.trigger_instance_repo(),
    ));
    let wiring = Arc::new(OverlayWiringService::new(
        backend.action_repo(),
        backend.queue_repo(),
        backend.trigger_instance_repo(),
    ));
    let samples: Arc<dyn OverlaySampleSource> = Arc::new(OverlaySamples::new(
        Arc::clone(&wiring),
        Arc::clone(sub_actions),
        Arc::clone(triggers),
        date_names,
    ));
    spawn_latest_overlay_feed(bus, service.clone(), services);
    spawn_chat_removal_feed(bus, service.clone(), services);
    let donation_audience = DonationOverlayAudience::new(
        Arc::clone(catalog),
        service.clone(),
        Arc::clone(sub_actions),
    );
    let mut connect_listeners = vec![Arc::new(service.clone()) as Arc<dyn OverlayConnectListener>];
    if let Some(waker) = donations.catch_up_waker() {
        donation_audience.forward_changes_to(&waker, services);
        connect_listeners.push(Arc::new(waker) as Arc<dyn OverlayConnectListener>);
    }
    delivery_hub
        .set_overlay_connect_listener(Arc::new(OverlayConnectFanout::new(connect_listeners)));
    donations.spawn_catch_up_release(Arc::new(donation_audience), services);
    let overlay_root = service.root().await;
    match sweep_abandoned_overlay_imports(backend.overlay_repo().as_ref(), &overlay_root).await {
        Ok(0) => {}
        Ok(removed) => tracing::info!(removed, "abandoned overlay imports removed"),
        Err(error) => tracing::warn!(%error, "abandoned overlay imports could not be swept"),
    }
    match sweep_set_aside_overlay_files(&overlay_root).await {
        Ok(sweep) if sweep == SetAsideSweep::default() => {}
        Ok(sweep) => tracing::info!(
            restored = sweep.restored,
            removed = sweep.removed,
            "set-aside overlay files swept"
        ),
        Err(error) => tracing::warn!(%error, "set-aside overlay files could not be swept"),
    }
    let pass = service.materialize_all(samples.as_ref()).await;
    match &pass {
        Ok(pass) => tracing::info!(
            materialized = pass.materialized,
            unavailable = pass.unavailable,
            failed = pass.failed,
            "overlay pages materialized"
        ),
        Err(e) => tracing::error!(error = %e, "overlay materialization pass failed"),
    }
    (
        OverlayHandles {
            service,
            samples,
            actions,
            wiring,
            kinds,
        },
        pass,
    )
}
