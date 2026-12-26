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
