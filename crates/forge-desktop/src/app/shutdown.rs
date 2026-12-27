use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Global};
use tokio::runtime::Runtime;

const _: () = assert!(forge_host::GRACEFUL_BUDGET.as_millis() < gpui::SHUTDOWN_TIMEOUT.as_millis());

pub(crate) const RUNTIME_SHUTDOWN_BUDGET: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct RuntimeSlot(Rc<RefCell<Option<Runtime>>>);

impl Global for RuntimeSlot {}

impl RuntimeSlot {
    pub(crate) fn new(runtime: Runtime) -> Self {
        Self(Rc::new(RefCell::new(Some(runtime))))
    }

    pub(crate) fn take(&self) -> Option<Runtime> {
        self.0.borrow_mut().take()
    }
}

pub(crate) fn silence_logging() {
    log::set_max_level(log::LevelFilter::Off);
}

pub(crate) struct QuitTeardown(Option<Runtime>);

impl QuitTeardown {
    pub(crate) fn claim(cx: &App) -> Self {
        if cfg!(target_os = "macos") {
            Self(cx.try_global::<RuntimeSlot>().and_then(RuntimeSlot::take))
        } else {
            Self(None)
        }
    }

    pub(crate) fn finish(self) {
        let Some(runtime) = self.0 else {
            return;
        };
        if std::thread::spawn(move || runtime.shutdown_timeout(RUNTIME_SHUTDOWN_BUDGET))
            .join()
            .is_err()
        {
            tracing::warn!("runtime shutdown thread panicked");
        }
        silence_logging();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod finish {
        use super::*;

        fn teardown_with_stuck_blocking_task() -> (QuitTeardown, std::sync::mpsc::Sender<()>) {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .build()
                .unwrap();
            let (release, parked) = std::sync::mpsc::channel::<()>();
            let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
            runtime.spawn_blocking(move || {
                started_tx.send(()).unwrap();
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "recv returns once the sender is dropped"
                )]
                let _ = parked.recv();
            });
            started_rx.recv().unwrap();
            (QuitTeardown(Some(runtime)), release)
        }

        fn finished_past_stuck_task() -> std::sync::mpsc::Sender<()> {
            let (teardown, release) = teardown_with_stuck_blocking_task();
            let (finished, returned) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                teardown.finish();
                finished.send(()).unwrap();
            });
            returned
                .recv_timeout(forge_test_support::HANG_GUARD)
                .expect("finish waited on the stuck task");
            release
        }

        #[test]
        fn abandons_stuck_blocking_task() {
            let release = finished_past_stuck_task();

            assert!(release.send(()).is_ok(), "the task was not stuck any more");
        }

        #[test]
        fn silences_logging() {
            log::set_max_level(log::LevelFilter::Info);

            let _release = finished_past_stuck_task();

            assert_eq!(log::max_level(), log::LevelFilter::Off);
        }
    }

    mod claim {
        use super::*;

        fn installed_slot(cx: &mut gpui::TestAppContext) -> RuntimeSlot {
            let slot = RuntimeSlot::new(
                tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap(),
            );
            cx.update(|cx| cx.set_global(slot.clone()));
            slot
        }

        #[gpui::test]
        fn takes_runtime_out_of_slot_only_on_macos(cx: &mut gpui::TestAppContext) {
            let slot = installed_slot(cx);

            let claimed = cx.update(|cx| QuitTeardown::claim(cx));

            let macos = cfg!(target_os = "macos");
            assert_eq!(
                (claimed.0.is_some(), slot.take().is_some()),
                (macos, !macos)
            );
        }

        #[gpui::test]
        fn second_claim_is_empty(cx: &mut gpui::TestAppContext) {
            installed_slot(cx);

            let second = cx.update(|cx| {
                drop(QuitTeardown::claim(cx));
                QuitTeardown::claim(cx)
            });

            assert!(second.0.is_none());
        }

        #[gpui::test]
        fn yields_nothing_without_installed_slot(cx: &mut gpui::TestAppContext) {
            let claimed = cx.update(|cx| QuitTeardown::claim(cx));

            assert!(claimed.0.is_none());
        }
    }
}
