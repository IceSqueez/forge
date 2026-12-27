mod setup_transfer;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use forge_types::{ActionId, EventId};

pub(crate) use forge_host::test_support::{
    SettingWrite, held_queue_scheduler, paused_runtime, pump, runtime, test_backend, worker_runtime,
};
pub(crate) use forge_integration_lifecycle::test_support::start_failure;
pub(crate) use forge_ui_base::test_support::{
    FORMAT_ISOLATES, install_presentation, settle_paused_runtime_work, settle_runtime_work,
};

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

mod settle_runtime_work {
    use super::*;

    #[gpui::test]
    fn waits_for_slow_blocking_work_awaited_by_task(cx: &mut gpui::TestAppContext) {
        let rt = runtime();
        let finished = Arc::new(AtomicUsize::new(0));
        let recorded = Arc::clone(&finished);
        rt.spawn(async move {
            tokio::task::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_millis(20))
            })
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
    fn runs_spawn_chain_longer_than_any_pump_to_its_end(cx: &mut gpui::TestAppContext) {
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
    fn returns_while_task_stays_parked_on_gate(cx: &mut gpui::TestAppContext) {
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
    fn waits_for_detached_slow_blocking_job_on_paused_runtime(cx: &mut gpui::TestAppContext) {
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
    fn waits_for_every_blocking_hop_of_task_that_stays_alive(cx: &mut gpui::TestAppContext) {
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
    fn runs_ui_live_task_exchange_to_its_end(cx: &mut gpui::TestAppContext) {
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
    fn settles_blocking_job_waiting_on_runtime_task_without_deadlock(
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
}
