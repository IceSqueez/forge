#![expect(clippy::expect_used, reason = "test fixtures")]

use forge_host::test_support::{alive_tasks, pump, run_until_tasks_park, within_hang_guard};
use gpui::TestAppContext;

const QUIET_ROUNDS_TO_SETTLE: usize = 2;
const UNDRIVEN_FENCE_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

pub fn settle_runtime_work(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    settle_until_runtime_quiet(cx, rt, run_until_tasks_park);
}

pub fn settle_paused_runtime_work(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    settle_until_runtime_quiet(cx, rt, pump);
}

pub fn settle_until_tasks_drain_to(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    background_tasks: usize,
) {
    super::settle_until(cx, rt, |_| alive_tasks(rt) <= background_tasks);
    cx.run_until_parked();
}

fn settle_until_runtime_quiet(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    run_tasks: fn(&tokio::runtime::Runtime),
) {
    let deadline = std::time::Instant::now() + forge_test_support::HANG_GUARD;
    let mut quiet_rounds = 0;
    let mut last_alive = usize::MAX;
    while quiet_rounds < QUIET_ROUNDS_TO_SETTLE {
        let stayed_idle = settle_one_runtime_round(cx, rt, run_tasks);
        let alive = alive_tasks(rt);
        quiet_rounds = if stayed_idle && alive == last_alive {
            quiet_rounds + 1
        } else {
            0
        };
        last_alive = alive;
        assert!(
            std::time::Instant::now() < deadline,
            "the runtime never went quiet"
        );
    }
}

fn settle_one_runtime_round(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    run_tasks: fn(&tokio::runtime::Runtime),
) -> bool {
    let gpui_was_idle = gpui_drained_without_work(cx);
    run_tasks(rt);
    let blocking_pool_was_idle = blocking_pool_drained_without_wakes(rt);
    run_tasks(rt);
    let gpui_stayed_idle = gpui_drained_without_work(cx);
    gpui_was_idle && blocking_pool_was_idle && gpui_stayed_idle
}

fn gpui_drained_without_work(cx: &mut TestAppContext) -> bool {
    let worked = cx.executor().tick();
    cx.run_until_parked();
    !worked
}

fn blocking_pool_drained_without_wakes(rt: &tokio::runtime::Runtime) -> bool {
    let (reached, fenced) = std::sync::mpsc::channel();
    let fence = rt.spawn_blocking(move || reached.send(()));
    if fenced.recv_timeout(UNDRIVEN_FENCE_WAIT).is_ok() {
        return rt.metrics().global_queue_depth() == 0;
    }
    let reached_fence = rt.block_on(within_hang_guard(fence)).expect("fence");
    assert!(reached_fence.is_ok(), "the fence lost its waiter");
    false
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_host::test_support::{paused_runtime, runtime};

    use super::{settle_paused_runtime_work, settle_runtime_work};

    const SLOW_BLOCKING_JOB: std::time::Duration = std::time::Duration::from_millis(20);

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

    mod settle_paused_runtime_work {
        use super::*;

        #[gpui::test]
        fn waits_for_detached_slow_blocking_job(cx: &mut gpui::TestAppContext) {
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
    }
}
