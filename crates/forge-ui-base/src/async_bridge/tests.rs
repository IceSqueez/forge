use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use forge_components::{ToastKind, Toasts};
use gpui::{AppContext, Entity, TestAppContext};

use super::*;
use crate::repo_failure::RepoFailure;
use forge_host::test_support::{pump, pump_until, runtime};

struct Probe;

type Reported = Vec<(ToastKind, String)>;

const PERSIST_FAILED: &str = "could not save";
const DEBOUNCE: Duration = Duration::from_millis(1);
const DEBOUNCE_SETTLE: Duration = Duration::from_millis(15);

fn reported(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
    cx.update(|cx| {
        cx.global::<Toasts>()
            .items()
            .iter()
            .map(|t| (t.kind, t.message.to_string()))
            .collect()
    })
}

fn paused_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("paused current-thread runtime")
}

fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    for _ in 0..2 {
        rt.block_on(async { tokio::time::sleep(DEBOUNCE_SETTLE).await });
        pump(rt);
        cx.run_until_parked();
    }
}

#[derive(Default)]
struct SettledWrites(Vec<(usize, WriteOutcome)>);

const WRITE_FAILED: &str = "disk gone";

fn write_through(
    writer: &SnapshotWriter,
    writes: &Entity<SettledWrites>,
    index: usize,
    write: impl Future<Output = Result<(), RepoFailure>> + Send + 'static,
    cx: &mut TestAppContext,
) {
    writes.update(cx, |_, cx| {
        writer.write(
            write,
            move |settled: &mut SettledWrites, outcome, _| settled.0.push((index, outcome)),
            cx,
        );
    });
}

fn settled_writes(
    writes: &Entity<SettledWrites>,
    cx: &mut TestAppContext,
) -> Vec<(usize, WriteOutcome)> {
    writes.read_with(cx, |settled, _| {
        let mut outcomes = settled.0.clone();
        outcomes.sort_by_key(|(index, _)| *index);
        outcomes
    })
}

fn counted(
    ran: &Arc<AtomicU64>,
    mark: u64,
    result: Result<(), RepoFailure>,
) -> impl Future<Output = Result<(), RepoFailure>> + Send + 'static {
    let ran = Arc::clone(ran);
    async move {
        ran.fetch_add(mark, Ordering::SeqCst);
        result
    }
}

type Marks = Arc<std::sync::Mutex<Vec<&'static str>>>;

fn mark(marks: &Marks, step: &'static str) {
    marks.lock().unwrap().push(step);
}

fn marked(marks: &Marks) -> Vec<&'static str> {
    marks.lock().unwrap().clone()
}

fn toasted() -> Reported {
    vec![(ToastKind::Error, PERSIST_FAILED.to_owned())]
}

mod debounced {
    use super::*;

    fn debounced_reports(
        cx: &mut TestAppContext,
        write_result: Result<(), RepoFailure>,
    ) -> Reported {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = paused_runtime();
        let probe = cx.new(|_| Probe);
        let debounce = Debounced::new(DEBOUNCE);

        probe.update(cx, |_, cx| {
            debounce.schedule_reporting(
                rt.handle(),
                PERSIST_FAILED,
                async move { write_result },
                ErrorSink::Toast,
                cx,
            );
        });
        settle(cx, &rt);
        reported(cx)
    }

    #[gpui::test]
    fn successful_write_stays_silent(cx: &mut TestAppContext) {
        assert_eq!(debounced_reports(cx, Ok(())), Vec::new());
    }

    #[gpui::test]
    fn failed_write_toasts_its_context(cx: &mut TestAppContext) {
        assert_eq!(
            debounced_reports(cx, Err(RepoFailure::operation("disk gone"))),
            toasted()
        );
    }

    #[gpui::test]
    fn superseded_write_never_runs_or_reports(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = paused_runtime();
        let probe = cx.new(|_| Probe);
        let debounce = Debounced::new(DEBOUNCE);
        let ran = Arc::new(AtomicU64::new(0));

        probe.update(cx, |_, cx| {
            let first_ran = Arc::clone(&ran);
            debounce.schedule_reporting(
                rt.handle(),
                PERSIST_FAILED,
                async move {
                    first_ran.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>("first".to_owned())
                },
                ErrorSink::Toast,
                cx,
            );
            let second_ran = Arc::clone(&ran);
            debounce.schedule_reporting(
                rt.handle(),
                PERSIST_FAILED,
                async move {
                    second_ran.fetch_add(10, Ordering::SeqCst);
                    Ok::<(), RepoFailure>(())
                },
                ErrorSink::Toast,
                cx,
            );
        });
        settle(cx, &rt);

        assert_eq!((ran.load(Ordering::SeqCst), reported(cx)), (10, Vec::new()));
    }
}

mod report_failure {
    use super::*;

    fn reports_of(cx: &mut TestAppContext, write_result: Result<(), RepoFailure>) -> Reported {
        let rt = paused_runtime();
        let probe = cx.new(|_| Probe);
        cx.update(|cx| cx.set_global(Toasts::new()));

        probe.update(cx, |_, cx| {
            report_failure(
                rt.handle(),
                async move { write_result },
                ErrorSink::Toast,
                PERSIST_FAILED,
                cx,
            );
        });
        settle(cx, &rt);
        reported(cx)
    }

    #[gpui::test]
    fn successful_write_stays_silent(cx: &mut TestAppContext) {
        assert_eq!(reports_of(cx, Ok(())), Vec::new());
    }

    #[gpui::test]
    fn failed_write_toasts_its_context(cx: &mut TestAppContext) {
        assert_eq!(
            reports_of(cx, Err(RepoFailure::operation("disk gone"))),
            toasted()
        );
    }
}

mod snapshot_writer {
    use super::*;

    fn single_write_outcome(
        cx: &mut TestAppContext,
        result: Result<(), RepoFailure>,
    ) -> Vec<(usize, WriteOutcome)> {
        let rt = runtime();
        let writer = SnapshotWriter::new(rt.handle());
        let writes = cx.new(|_| SettledWrites::default());

        write_through(&writer, &writes, 0, async move { result }, cx);
        pump(&rt);
        cx.run_until_parked();
        settled_writes(&writes, cx)
    }

    #[gpui::test]
    fn successful_write_settles_written(cx: &mut TestAppContext) {
        assert_eq!(
            single_write_outcome(cx, Ok(())),
            vec![(0, WriteOutcome::Written)]
        );
    }

    #[gpui::test]
    fn failed_write_settles_failed_with_write_error(cx: &mut TestAppContext) {
        assert_eq!(
            single_write_outcome(cx, Err(RepoFailure::operation(WRITE_FAILED))),
            vec![(
                0,
                WriteOutcome::Failed(RepoFailure::operation(WRITE_FAILED))
            )]
        );
    }

    #[gpui::test]
    fn rapid_writes_run_only_newest_settling_rest_superseded(cx: &mut TestAppContext) {
        let rt = runtime();
        let writer = SnapshotWriter::new(rt.handle());
        let writes = cx.new(|_| SettledWrites::default());
        let ran = Arc::new(AtomicU64::new(0));

        for (index, mark) in [(0, 1), (1, 10), (2, 100)] {
            write_through(&writer, &writes, index, counted(&ran, mark, Ok(())), cx);
        }
        pump(&rt);
        cx.run_until_parked();

        assert_eq!(
            (ran.load(Ordering::SeqCst), settled_writes(&writes, cx)),
            (
                100,
                vec![
                    (0, WriteOutcome::Superseded),
                    (1, WriteOutcome::Superseded),
                    (2, WriteOutcome::Written),
                ]
            )
        );
    }

    #[gpui::test]
    fn running_write_failing_after_newer_queued_settles_superseded(cx: &mut TestAppContext) {
        let rt = runtime();
        let writer = SnapshotWriter::new(rt.handle());
        let writes = cx.new(|_| SettledWrites::default());
        let gate = Arc::new(tokio::sync::Notify::new());
        let ran = Arc::new(AtomicU64::new(0));

        let held = Arc::clone(&gate);
        write_through(
            &writer,
            &writes,
            0,
            async move {
                held.notified().await;
                Err(RepoFailure::operation(WRITE_FAILED))
            },
            cx,
        );
        pump(&rt);
        write_through(&writer, &writes, 1, counted(&ran, 1, Ok(())), cx);
        gate.notify_one();
        pump(&rt);
        cx.run_until_parked();

        assert_eq!(
            (ran.load(Ordering::SeqCst), settled_writes(&writes, cx)),
            (
                1,
                vec![(0, WriteOutcome::Superseded), (1, WriteOutcome::Written)]
            )
        );
    }

    #[gpui::test]
    fn write_after_queue_closed_never_runs_or_settles(cx: &mut TestAppContext) {
        let rt = runtime();
        let writer = SnapshotWriter::new(rt.handle());
        drop(rt);
        let writes = cx.new(|_| SettledWrites::default());
        let ran = Arc::new(AtomicU64::new(0));

        write_through(&writer, &writes, 0, counted(&ran, 1, Ok(())), cx);
        cx.run_until_parked();

        assert_eq!(
            (ran.load(Ordering::SeqCst), settled_writes(&writes, cx)),
            (0, Vec::new())
        );
    }
}

mod keyed_snapshot_writers {
    use super::*;

    #[gpui::test]
    fn same_key_finishes_running_write_before_newest_queued_starts(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let probe = cx.new(|_| Probe);
        let mut writers = KeyedSnapshotWriters::new(rt.handle());
        let marks = Marks::default();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let enqueue =
            |writers: &mut KeyedSnapshotWriters<&str>,
             work: std::pin::Pin<Box<dyn Future<Output = Result<(), RepoFailure>> + Send>>,
             cx: &mut TestAppContext| {
                probe.update(cx, |_, cx| {
                    writers.write_reporting("alpha", work, PERSIST_FAILED, cx);
                });
            };

        let first = Arc::clone(&marks);
        enqueue(
            &mut writers,
            Box::pin(async move {
                mark(&first, "first started");
                held.await.map_err(RepoFailure::operation)?;
                mark(&first, "first finished");
                Ok(())
            }),
            cx,
        );
        pump_until(&rt, || marked(&marks).len() == 1);
        for step in ["middle started", "newest started"] {
            let marks = Arc::clone(&marks);
            enqueue(
                &mut writers,
                Box::pin(async move {
                    mark(&marks, step);
                    Ok(())
                }),
                cx,
            );
        }
        release.send(()).unwrap();
        pump_until(&rt, || marked(&marks).len() == 3);

        assert_eq!(
            marked(&marks),
            ["first started", "first finished", "newest started"]
        );
    }

    #[gpui::test]
    fn different_keys_never_supersede_each_other(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let probe = cx.new(|_| Probe);
        let mut writers = KeyedSnapshotWriters::new(rt.handle());
        let ran = Arc::new(AtomicU64::new(0));

        probe.update(cx, |_, cx| {
            for (key, weight) in [("alpha", 1), ("bravo", 10)] {
                writers.write_reporting(key, counted(&ran, weight, Ok(())), PERSIST_FAILED, cx);
            }
        });
        pump_until(&rt, || ran.load(Ordering::SeqCst) == 11);
        cx.run_until_parked();

        assert_eq!(reported(cx), Vec::new());
    }

    #[gpui::test]
    fn failed_write_toasts_only_its_own_context(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let probe = cx.new(|_| Probe);
        let mut writers = KeyedSnapshotWriters::new(rt.handle());
        let ran = Arc::new(AtomicU64::new(0));

        probe.update(cx, |_, cx| {
            writers.write_reporting("alpha", counted(&ran, 1, Ok(())), "alpha failed", cx);
            writers.write_reporting(
                "bravo",
                counted(&ran, 10, Err(RepoFailure::operation(WRITE_FAILED))),
                "bravo failed",
                cx,
            );
        });
        pump_until(&rt, || ran.load(Ordering::SeqCst) == 11);
        cx.run_until_parked();

        assert_eq!(
            reported(cx),
            vec![(ToastKind::Error, "bravo failed".to_owned())]
        );
    }
}

mod write_on_release {
    use super::*;

    fn release_reports(cx: &mut TestAppContext, result: Result<(), RepoFailure>) -> Reported {
        let rt = runtime();
        cx.update(|cx| cx.set_global(Toasts::new()));
        let writer = SnapshotWriter::new(rt.handle());
        let ran = Arc::new(AtomicU64::new(0));

        cx.update(|cx| writer.write_on_release(counted(&ran, 1, result), PERSIST_FAILED, cx));
        pump_until(&rt, || ran.load(Ordering::SeqCst) == 1);
        cx.run_until_parked();
        reported(cx)
    }

    #[gpui::test]
    fn successful_write_stays_silent(cx: &mut TestAppContext) {
        assert_eq!(release_reports(cx, Ok(())), Vec::new());
    }

    #[gpui::test]
    fn failed_write_toasts_its_context(cx: &mut TestAppContext) {
        assert_eq!(
            release_reports(cx, Err(RepoFailure::operation(WRITE_FAILED))),
            toasted()
        );
    }

    #[gpui::test]
    fn superseded_write_stays_silent(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let writer = SnapshotWriter::new(rt.handle());
        let ran = Arc::new(AtomicU64::new(0));

        cx.update(|cx| {
            writer.write_on_release(
                counted(&ran, 1, Err(RepoFailure::operation(WRITE_FAILED))),
                PERSIST_FAILED,
                cx,
            );
            writer.write_on_release(counted(&ran, 10, Ok(())), PERSIST_FAILED, cx);
        });
        pump_until(&rt, || ran.load(Ordering::SeqCst) == 10);
        cx.run_until_parked();

        assert_eq!(reported(cx), Vec::new());
    }
}

mod attach_to_window {
    use super::*;

    fn attach_count(cx: &mut TestAppContext, probe: &Entity<Probe>) -> Rc<Cell<usize>> {
        let attached = Rc::new(Cell::new(0));
        let counter = Rc::clone(&attached);
        probe.update(cx, |_, cx| {
            attach_to_window(
                move |_: &mut Probe, _, _| counter.set(counter.get() + 1),
                cx,
            );
        });
        cx.run_until_parked();
        attached
    }

    #[gpui::test]
    fn does_nothing_without_open_window(cx: &mut TestAppContext) {
        let probe = cx.new(|_| Probe);

        assert_eq!(attach_count(cx, &probe).get(), 0);
    }

    #[gpui::test]
    fn runs_once_with_open_window(cx: &mut TestAppContext) {
        let probe = cx.new(|_| Probe);
        crate::test_support::blank_window(cx);

        assert_eq!(attach_count(cx, &probe).get(), 1);
    }

    #[gpui::test]
    fn leaves_view_dropped_before_attach_lands_alone(cx: &mut TestAppContext) {
        let probe = cx.new(|_| Probe);
        crate::test_support::blank_window(cx);
        let attached = Rc::new(Cell::new(0));
        let counter = Rc::clone(&attached);
        probe.update(cx, |_, cx| {
            attach_to_window(
                move |_: &mut Probe, _, _| counter.set(counter.get() + 1),
                cx,
            );
        });

        drop(probe);
        cx.run_until_parked();

        assert_eq!(attached.get(), 0);
    }
}
