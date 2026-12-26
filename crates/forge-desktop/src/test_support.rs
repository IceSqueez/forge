mod actions_screen;
mod setup_transfer;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use forge_registry::TriggerRegistry;
use forge_storage::DataProvider;
use forge_types::{ActionId, EventId};

pub(crate) use actions_screen::{ActionsRepos, actions_deps, actions_screen};
pub(crate) use forge_audio_screens::test_support::alias_shape;
pub(crate) use forge_binding_capture::test_support::stored_shortcut_overrides;
pub(crate) use forge_bus::NullEventLogRepo;
pub(crate) use forge_host::test_support::{
    NeutralOverlaySamples, NoOverlayPages, ReadFault, RecordingSink, SETTINGS_READ_FAILED,
    SETTINGS_WRITE_FAILED, SettingWrite, StubActions, StubHistory, StubOverlays, TestBackend,
    alive_tasks, default_twitch_bot, every_registry_entry, held_queue_scheduler, idle_supervisor,
    overlay_definition, overlay_named, paused_runtime, pump, pump_until, runtime,
    sandboxed_provider, spawn_speak_queue, stopped_handle, stub_action_engine, stub_catalog,
    test_backend, test_backend_with_actions_and_triggers, test_backend_with_media,
    wait_until_worker_drains_to, within_hang_guard, worker_runtime, writes_to,
};
pub(crate) use forge_integration_lifecycle::test_support::start_failure;
pub(crate) use forge_integration_presence::test_support::{
    FakeCollections, hub_crumb_targets, lifecycle_switch, owned_reward, switch_lifecycle,
};
pub(crate) use forge_registry::{
    Declares, StubTrigger, owned_sub_actions, owned_triggers, trigger_registry,
};
pub(crate) use forge_storage::test_support::{
    MemoryScripts, link, seed_action, seed_trigger, stored_clip, trigger_of,
};
pub(crate) use forge_test_support::{action_running, toggled_step};
pub(crate) use forge_ui_base::test_support::{
    ClickArea, FORMAT_ISOLATES, blank_window, click_grid, click_outside_the_list, click_selector,
    error_toasts, install_presentation, nav_log, open_under_root, press_undo, quiet_bus,
    settle_focus, settle_paused_runtime_work, settle_runtime_work, settle_until,
    settle_until_tasks_drain_to,
};

pub(crate) fn shown_in_english<F>(failure: F) -> String
where
    F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
{
    forge_ui_base::test_support::shown_in_english(crate::app::i18n::install_language, failure)
}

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

pub(crate) const STORAGE_KEY: [u8; 32] = [0x11; 32];

pub(crate) fn platform_event_catalog() -> crate::audience::event_categories::EventCategories {
    let mut registry = TriggerRegistry::new();
    forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
    forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
    forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
    crate::audience::event_categories::EventCategories::from_registry(&registry)
}

pub(crate) use forge_storage_sqlite::test_support::{Sandboxed, sandboxed_backend_at};

pub(crate) fn sandboxed_over(provider: Arc<dyn DataProvider>) -> Sandboxed<Arc<dyn DataProvider>> {
    Sandboxed::new(
        provider,
        tempfile::tempdir().expect("a temporary media root"),
    )
}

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

pub(crate) fn click_until(
    vcx: &mut gpui::VisualTestContext,
    area: &ClickArea,
    mut done: impl FnMut(&mut gpui::VisualTestContext) -> bool,
) -> bool {
    let mut y = area.y.start + area.step_y / 2.0;
    while y < area.y.end {
        let mut x = area.x.start + area.step_x / 2.0;
        while x < area.x.end {
            vcx.simulate_click(
                gpui::point(gpui::px(x), gpui::px(y)),
                gpui::Modifiers::none(),
            );
            settle_focus(vcx);
            if done(vcx) {
                return true;
            }
            x += area.step_x;
        }
        y += area.step_y;
    }
    false
}

#[gpui::test]
fn a_quiet_runtime_proves_slow_blocking_work_and_its_awaiting_task_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    rt.spawn(async move {
        tokio::task::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(20)))
            .await
            .expect("first job");
        tokio::task::spawn_blocking(move || recorded.store(1, Ordering::SeqCst))
            .await
            .expect("second job");
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_quiet_runtime_lets_a_chain_longer_than_any_pump_run_to_its_end(cx: &mut gpui::TestAppContext) {
    const NESTED_SPAWNS: usize = 300;

    fn descend(depth: usize, bottom: Arc<AtomicUsize>) {
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            if depth == 0 {
                bottom.store(1, Ordering::SeqCst);
            } else {
                descend(depth - 1, bottom);
            }
        });
    }

    let rt = runtime();
    let reached_the_bottom = Arc::new(AtomicUsize::new(0));
    {
        let _entered = rt.enter();
        descend(NESTED_SPAWNS, Arc::clone(&reached_the_bottom));
    }

    settle_runtime_work(cx, &rt);

    assert_eq!(reached_the_bottom.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_task_parked_on_a_gate_does_not_keep_the_runtime_from_going_quiet(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let (gate, gated) = tokio::sync::oneshot::channel::<()>();
    let waiting = rt.spawn(gated);

    settle_runtime_work(cx, &rt);

    assert!(!waiting.is_finished());
    drop(gate);
}

const BLOCKING_HOPS: usize = 5;
const SLOW_BLOCKING_JOB: std::time::Duration = std::time::Duration::from_millis(20);

#[gpui::test]
fn a_quiet_paused_runtime_proves_a_detached_slow_blocking_job_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = paused_runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    drop(rt.spawn_blocking(move || {
        std::thread::sleep(SLOW_BLOCKING_JOB);
        recorded.store(1, Ordering::SeqCst);
    }));

    settle_paused_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_quiet_runtime_proves_every_blocking_hop_of_a_task_that_stays_alive_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let hops = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&hops);
    let (gate, gated) = tokio::sync::oneshot::channel::<()>();
    rt.spawn(async move {
        for _ in 0..BLOCKING_HOPS {
            let hop = Arc::clone(&counted);
            tokio::task::spawn_blocking(move || {
                std::thread::sleep(SLOW_BLOCKING_JOB);
                hop.fetch_add(1, Ordering::SeqCst);
            })
            .await
            .expect("hop");
        }
        drop(gated.await);
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(hops.load(Ordering::SeqCst), BLOCKING_HOPS);
    drop(gate);
}

#[gpui::test]
fn a_quiet_runtime_lets_an_exchange_between_the_ui_and_a_live_task_run_to_its_end(
    cx: &mut gpui::TestAppContext,
) {
    const EXCHANGES: usize = 5;

    let rt = runtime();
    let (ask, mut asked) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (answer, mut answered) = tokio::sync::mpsc::unbounded_channel::<()>();
    rt.spawn(async move {
        while asked.recv().await.is_some() {
            if answer.send(()).is_err() {
                break;
            }
        }
    });
    let exchanged = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&exchanged);
    cx.update(|cx| {
        cx.spawn(async move |_| {
            for _ in 0..EXCHANGES {
                if ask.send(()).is_err() || answered.recv().await.is_none() {
                    return;
                }
                counted.fetch_add(1, Ordering::SeqCst);
            }
            std::future::pending::<()>().await;
        })
        .detach();
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(exchanged.load(Ordering::SeqCst), EXCHANGES);
}

#[gpui::test]
fn a_blocking_job_waiting_on_a_runtime_task_settles_instead_of_deadlocking(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    let (reply, replied) = tokio::sync::oneshot::channel();
    rt.spawn(async move { reply.send(()) });
    let handle = rt.handle().clone();
    drop(rt.spawn_blocking(move || {
        handle.block_on(replied).expect("reply");
        recorded.store(1, Ordering::SeqCst);
    }));

    settle_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}
