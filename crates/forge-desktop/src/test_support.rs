mod setup_transfer;

use std::sync::Arc;

use forge_types::{ActionId, EventId};

pub(crate) use forge_host::test_support::{
    SettingWrite, held_queue_scheduler, pump, runtime, test_backend, worker_runtime,
};
pub(crate) use forge_integration_lifecycle::test_support::start_failure;
pub(crate) use forge_ui_base::test_support::{FORMAT_ISOLATES, install_presentation};

pub(crate) async fn booted_runtime_handles() -> crate::app::runtime_handles::RuntimeHandles {
    let backend = forge_host::test_support::open_store().await;
    forge_host::test_support::seed_integrations_and_server_off(backend.settings_repo().as_ref())
        .await;
    forge_storage::write_setting(
        backend.settings_repo().as_ref(),
        &forge_ui_base::STAY_AWAKE,
        &false,
    )
    .await
    .unwrap();
    let pre_boot = crate::app::boot::run_pre_boot(&backend).await;
    let booted = forge_host::test_support::boot_host(
        Arc::clone(&backend),
        forge_host::test_support::fake_identities(),
        pre_boot.anonymous_donor.clone(),
    )
    .await;
    crate::app::boot::present_host(
        booted.host,
        backend,
        forge_diagnostics::LogTail::default(),
        pre_boot,
    )
    .await
}

pub(crate) use forge_storage_sqlite::test_support::sandboxed_backend_at;

pub(crate) fn hold_one_dispatch(
    rt: &tokio::runtime::Runtime,
    scheduler: &forge_engine::QueueSchedulerHandle,
    queue_id: forge_types::QueueId,
) {
    scheduler
        .dispatch(forge_engine::SchedulerRequest {
            queue_id,
            action_id: ActionId::new(),
            trigger_event_id: EventId::new(),
            trigger_kind: None,
            manual_test: false,
            initial_args: forge_types::ArgStack::new(),
            admission: forge_engine::QueueAdmission::default(),
        })
        .expect("the scheduler is running");
    pump(rt);
}
