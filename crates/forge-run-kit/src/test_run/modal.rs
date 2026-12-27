use forge_bus::EventBus;
use forge_components::Icon;
use forge_components::{PushToast, ToastKind, tr};
use forge_engine::QueueSchedulerHandle;
use forge_engine::{QueueAdmission, RunCanceller, RunCompletion, RunEnd, WatchedRun};
use forge_types::{ActionId, QueueId};
use forge_types::{ArgStack, EventId, ExecutionOutcome};
use forge_ui_base::RepoFailure;
use forge_ui_base::resolve_user_text;
use forge_ui_base::{BridgeFlow, drain_subscription};
use gpui::{Context, EventEmitter, FocusHandle, Pixels, Point, SharedString};
use gpui::{Rgba, Task};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

mod row_look;
mod run_events;
mod view;

const TRIGGER_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) enum RowStatus {
    Queued,
    Running,
    Ok { ms: u64 },
    Failed { message: SharedString },
    Skipped,
}

impl RowStatus {
    fn is_terminal(&self) -> bool {
        matches!(
            self,
            RowStatus::Ok { .. } | RowStatus::Failed { .. } | RowStatus::Skipped
        )
    }
}

pub(super) struct TestRunRow {
    pub(super) index: usize,
    pub(super) name: SharedString,
    pub(super) icon: Icon,
    pub(super) color: Rgba,
    pub(super) status: RowStatus,
}

pub(super) struct TestTriggerChoice {
    pub(super) name: SharedString,
    pub(super) kind_label: SharedString,
}

pub(super) enum TestRunNote {
    NoSchema,
    NoTriggers,
}

enum TestRunPhase {
    Awaiting,
    Running,
    Done { errors: usize },
    Halted { step: usize },
    NotStarted,
    Stopped,
}

impl TestRunPhase {
    fn is_terminal(&self) -> bool {
        matches!(
            self,
            TestRunPhase::Done { .. }
                | TestRunPhase::Halted { .. }
                | TestRunPhase::NotStarted
                | TestRunPhase::Stopped
        )
    }
}

enum FireOutcome {
    StartTimeout,
    Repaint,
    Error(String),
}

enum RunControl {
    Dispatching,
    Live(RunCanceller),
    Ended,
    Refused,
}

#[derive(PartialEq)]
enum AfterClose {
    Stop,
    Report,
}

pub struct TestRunLaunch {
    pub(super) action_id: ActionId,
    pub(super) action_name: SharedString,
    pub(super) queue_id: QueueId,
    pub(super) admission: QueueAdmission,
    pub(super) rows: Vec<TestRunRow>,
    pub(super) triggers: Vec<TestTriggerChoice>,
    pub(super) selected_trigger: Option<usize>,
    pub(super) trigger_kind: Option<String>,
    pub(super) initial_args: ArgStack,
    pub(super) note: Option<TestRunNote>,
}

pub enum TestRunEvent {
    Relaunch {
        action_id: ActionId,
        selected: Option<usize>,
    },
    DetailChanged(ActionId),
    Closed(ActionId),
    Failed(String),
}

pub struct TestRunModal {
    action_id: ActionId,
    action_name: SharedString,
    rows: Vec<TestRunRow>,
    triggers: Vec<TestTriggerChoice>,
    selected_trigger: Option<usize>,
    note: Option<TestRunNote>,
    trigger_menu: Option<Point<Pixels>>,
    menu_focus: FocusHandle,
    menu_focus_restore: Option<FocusHandle>,
    dispatched: EventId,
    root: Option<EventId>,
    top_run_ids: HashMap<EventId, usize>,
    phase: TestRunPhase,
    run: RunControl,
    close_prompt: bool,
    after_close: Option<AfterClose>,
    _bridge: Task<()>,
    _timeout: Option<Task<()>>,
}

impl EventEmitter<TestRunEvent> for TestRunModal {}

impl TestRunModal {
    pub fn new(
        launch: TestRunLaunch,
        bus: Arc<EventBus>,
        scheduler: QueueSchedulerHandle,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let TestRunLaunch {
            action_id,
            action_name,
            queue_id,
            admission,
            rows,
            triggers,
            selected_trigger,
            trigger_kind,
            initial_args,
            note,
        } = launch;

        let subscription = bus.subscribe();
        let bridge = cx.spawn(async move |this, cx| {
            drain_subscription(subscription, cx, move |batch, cx| {
                for event in batch {
                    match this.update(cx, |this, cx| this.on_test_event(event, cx)) {
                        Ok(true) | Err(_) => return BridgeFlow::Stop,
                        Ok(false) => {}
                    }
                }
                BridgeFlow::Continue
            })
            .await;
        });

        let dispatch_root = super::dispatch::manual_test_root(action_id);
        let dispatched = dispatch_root.id;
        let reply = forge_ui_base::on_runtime(&rt_handle, async move {
            super::dispatch::dispatch_test_run(
                &scheduler,
                &bus,
                super::dispatch::TestRunRequest {
                    root: dispatch_root,
                    action_id,
                    queue_id,
                    admission,
                    trigger_kind,
                    initial_args,
                },
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let Some(modal) = this.upgrade() else {
                return;
            };
            let Ok(result) = reply.await else {
                return;
            };
            let completion =
                modal.update(cx, |modal, cx| modal.on_test_fired(action_id, result, cx));
            if let Some(completion) = completion {
                let end = completion.finished().await;
                modal.update(cx, |modal, cx| modal.on_run_end(end, cx));
            }
        })
        .detach();

        TestRunModal {
            action_id,
            action_name,
            rows,
            triggers,
            selected_trigger,
            note,
            trigger_menu: None,
            menu_focus: cx.focus_handle(),
            menu_focus_restore: None,
            dispatched,
            root: None,
            top_run_ids: HashMap::new(),
            phase: TestRunPhase::Awaiting,
            run: RunControl::Dispatching,
            close_prompt: false,
            after_close: None,
            _bridge: bridge,
            _timeout: None,
        }
    }

    fn completed(&self) -> usize {
        self.rows.iter().filter(|r| r.status.is_terminal()).count()
    }

    fn errors(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| matches!(r.status, RowStatus::Failed { .. }))
            .count()
    }

    fn progress_fraction(&self) -> f32 {
        if self.rows.is_empty() {
            if self.phase.is_terminal() { 1.0 } else { 0.0 }
        } else {
            self.completed() as f32 / self.rows.len() as f32
        }
    }

    fn run_test_again(&mut self, cx: &mut Context<Self>) {
        cx.emit(TestRunEvent::Relaunch {
            action_id: self.action_id,
            selected: self.selected_trigger,
        });
    }

    fn pick_test_trigger(&mut self, index: usize, cx: &mut Context<Self>) {
        cx.emit(TestRunEvent::Relaunch {
            action_id: self.action_id,
            selected: Some(index),
        });
    }

    fn toggle_trigger_menu(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.trigger_menu = if self.trigger_menu.is_some() {
            None
        } else {
            Some(pos)
        };
        cx.notify();
    }

    fn close_trigger_menu(&mut self, cx: &mut Context<Self>) {
        self.trigger_menu = None;
        cx.notify();
    }

    fn run_settled(&self) -> bool {
        matches!(self.run, RunControl::Ended | RunControl::Refused)
            || matches!(
                self.phase,
                TestRunPhase::Done { .. } | TestRunPhase::Halted { .. }
            )
    }

    fn request_close(&mut self, cx: &mut Context<Self>) {
        if self.run_settled() {
            cx.emit(TestRunEvent::Closed(self.action_id));
        } else {
            self.close_prompt = true;
            cx.notify();
        }
    }

    fn return_to_test_run(&mut self, cx: &mut Context<Self>) {
        self.close_prompt = false;
        cx.notify();
    }

    fn stop_test(&mut self, cx: &mut Context<Self>) {
        self.close_prompt = false;
        self.after_close = Some(AfterClose::Stop);
        if let RunControl::Live(canceller) = &self.run {
            canceller.cancel();
        }
        cx.emit(TestRunEvent::Closed(self.action_id));
        cx.notify();
    }

    fn keep_running(&mut self, cx: &mut Context<Self>) {
        self.close_prompt = false;
        self.after_close = Some(AfterClose::Report);
        cx.emit(TestRunEvent::Closed(self.action_id));
        cx.notify();
    }

    pub fn continue_in_background(&mut self) {
        if !self.run_settled() && self.after_close.is_none() {
            self.after_close = Some(AfterClose::Report);
        }
    }

    fn on_test_fired(
        &mut self,
        id: ActionId,
        result: Result<WatchedRun, RepoFailure>,
        cx: &mut Context<Self>,
    ) -> Option<RunCompletion> {
        if self.action_id != id {
            return None;
        }
        let (outcome, completion) = match result {
            Ok(WatchedRun {
                canceller,
                completion,
            }) => {
                if self.after_close == Some(AfterClose::Stop) {
                    canceller.cancel();
                }
                self.run = RunControl::Live(canceller);
                let outcome = if matches!(self.phase, TestRunPhase::Awaiting) {
                    FireOutcome::StartTimeout
                } else {
                    FireOutcome::Repaint
                };
                (outcome, Some(completion))
            }
            Err(message) => {
                self.run = RunControl::Refused;
                (FireOutcome::Error(message.text()), None)
            }
        };
        match outcome {
            FireOutcome::StartTimeout => self.start_test_timeout(cx),
            FireOutcome::Repaint => cx.notify(),
            FireOutcome::Error(message) if self.after_close.is_some() => cx.push_toast(
                ToastKind::Error,
                tr!("action_editor_test_failed", error = message.as_str()),
            ),
            FireOutcome::Error(message) => cx.emit(TestRunEvent::Failed(message)),
        }
        completion
    }

    fn on_run_end(&mut self, end: RunEnd, cx: &mut Context<Self>) {
        match self.after_close {
            Some(AfterClose::Report) => {
                let (kind, message) = background_report(&self.action_name, &end);
                cx.push_toast(kind, message);
            }
            Some(AfterClose::Stop) => {}
            None => {
                self.close_prompt = false;
                let ended_early = match &end {
                    RunEnd::NotStarted => Some(TestRunPhase::NotStarted),
                    RunEnd::Finished(ExecutionOutcome::Cancelled) => Some(TestRunPhase::Stopped),
                    RunEnd::Finished(_) => None,
                };
                if let Some(phase) = ended_early
                    && !matches!(
                        self.phase,
                        TestRunPhase::Done { .. } | TestRunPhase::Halted { .. }
                    )
                {
                    self.phase = phase;
                }
            }
        }
        self.run = RunControl::Ended;
        cx.notify();
    }

    fn start_test_timeout(&mut self, cx: &mut Context<Self>) {
        let timeout = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRIGGER_TIMEOUT).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| this.on_test_timeout(cx));
        });
        self._timeout = Some(timeout);
        cx.notify();
    }

    fn on_test_timeout(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, TestRunPhase::Awaiting) {
            self.phase = TestRunPhase::NotStarted;
            cx.notify();
        }
    }
}

fn background_report(action_name: &str, end: &RunEnd) -> (ToastKind, String) {
    match end {
        RunEnd::Finished(ExecutionOutcome::Success) => (
            ToastKind::Success,
            tr!("action_editor_test_run_toast_finished", name = action_name),
        ),
        RunEnd::Finished(ExecutionOutcome::Failed(reason)) => {
            let reason = resolve_user_text(reason).inline();
            (
                ToastKind::Error,
                tr!(
                    "action_editor_test_run_toast_failed",
                    name = action_name,
                    error = reason.as_str()
                ),
            )
        }
        RunEnd::Finished(ExecutionOutcome::Cancelled) => (
            ToastKind::Info,
            tr!("action_editor_test_run_toast_stopped", name = action_name),
        ),
        RunEnd::NotStarted => (
            ToastKind::Warn,
            tr!(
                "action_editor_test_run_toast_notstarted",
                name = action_name
            ),
        ),
    }
}

#[cfg(any(test, feature = "test-support"))]
mod watched_rig;

#[cfg(any(test, feature = "test-support"))]
pub use watched_rig::{WatchedRig, press_run_again, toasts};

#[cfg(test)]
mod tests {
    use forge_events::{ActionSkipped, TypedEvent};
    use forge_types::{IntegrationId, UserText, integration_disabled_message};
    use gpui::{App, Entity, prelude::*};
    use rstest::rstest;
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::watched_rig::{WatchedRig, engine_over, toasts};
    use super::*;
    use crate::test_support::install_language;
    use forge_host::test_support::{runtime, sandboxed_provider};
    use forge_registry::owned_sub_actions;
    use forge_storage::test_support::seed_action;
    use forge_test_support::toggled_step;

    const OBS_SCENE: &str = "obs.scene.set";

    const RUN_SETTLE: Duration = Duration::from_secs(30);

    fn run_ended(modal: &TestRunModal, _: &App) -> bool {
        matches!(modal.run, RunControl::Ended | RunControl::Refused)
    }

    fn closes_of(
        cx: &mut gpui::TestAppContext,
        modal: &Entity<TestRunModal>,
    ) -> Rc<RefCell<usize>> {
        let closes = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&closes);
        cx.update(|cx| {
            cx.subscribe(modal, move |_, event: &TestRunEvent, _| {
                if matches!(event, TestRunEvent::Closed(_)) {
                    *counted.borrow_mut() += 1;
                }
            })
            .detach();
        });
        closes
    }

    fn failures_of(
        cx: &mut gpui::TestAppContext,
        modal: &Entity<TestRunModal>,
    ) -> Rc<RefCell<usize>> {
        let failures = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&failures);
        cx.update(|cx| {
            cx.subscribe(modal, move |_, event: &TestRunEvent, _| {
                if matches!(event, TestRunEvent::Failed(_)) {
                    *counted.borrow_mut() += 1;
                }
            })
            .detach();
        });
        failures
    }

    fn phase_name(phase: &TestRunPhase) -> &'static str {
        match phase {
            TestRunPhase::Awaiting => "awaiting",
            TestRunPhase::Running => "running",
            TestRunPhase::Done { .. } => "done",
            TestRunPhase::Halted { .. } => "halted",
            TestRunPhase::NotStarted => "not started",
            TestRunPhase::Stopped => "stopped",
        }
    }

    async fn action_done(mut sub: forge_events::EventSubscription) {
        while let Ok(event) = sub.recv().await {
            if event.kind == "action.done" {
                return;
            }
        }
    }

    impl WatchedRig {
        fn launch(&self) -> TestRunLaunch {
            launch(self.action.id, self.action.queue_id)
        }

        fn modal(&self, cx: &mut gpui::TestAppContext) -> Entity<TestRunModal> {
            let launch = self.launch();
            cx.update(|cx| {
                cx.new(|cx| {
                    TestRunModal::new(
                        launch,
                        Arc::clone(&self.bus),
                        self.scheduler.clone(),
                        self.rt.handle().clone(),
                        cx,
                    )
                })
            })
        }
    }

    fn launch(action_id: ActionId, queue_id: QueueId) -> TestRunLaunch {
        TestRunLaunch {
            action_id,
            action_name: "Scene".into(),
            queue_id,
            admission: QueueAdmission::default(),
            rows: vec![TestRunRow {
                index: 0,
                name: OBS_SCENE.into(),
                icon: Icon::Bolt,
                color: gpui::rgba(0),
                status: RowStatus::Queued,
            }],
            triggers: Vec::new(),
            selected_trigger: None,
            trigger_kind: None,
            initial_args: ArgStack::new(),
            note: Some(TestRunNote::NoTriggers),
        }
    }

    mod dispatch {
        use super::*;

        #[gpui::test]
        fn halts_with_reason_when_integration_disabled(cx: &mut gpui::TestAppContext) {
            let rt = runtime();
            let obs = IntegrationId::new("obs");
            let (_provider, engine, action_id) = rt.block_on(async {
                let provider = sandboxed_provider().await;
                let action_id =
                    seed_action(&provider, "Scene", vec![toggled_step(OBS_SCENE, true)]).await;
                let (engine, handle) =
                    engine_over(&provider, owned_sub_actions(&[(OBS_SCENE, "obs")])).await;
                handle.integration_gate().disable(obs.clone());
                (provider, engine, action_id)
            });
            let finished = engine.bus.subscribe();

            let modal = cx.update(|cx| {
                cx.new(|cx| {
                    TestRunModal::new(
                        launch(action_id, engine.queue_id),
                        Arc::clone(&engine.bus),
                        engine.scheduler.clone(),
                        rt.handle().clone(),
                        cx,
                    )
                })
            });
            rt.block_on(async { tokio::time::timeout(RUN_SETTLE, action_done(finished)).await })
                .expect("the engine finishes the refused run");
            cx.run_until_parked();

            let (halted_at, reason) = modal.read_with(cx, |modal, _| {
                let halted_at = match modal.phase {
                    TestRunPhase::Halted { step } => Some(step),
                    _ => None,
                };
                let reason = match &modal.rows[0].status {
                    RowStatus::Failed { message } => Some(message.to_string()),
                    _ => None,
                };
                (halted_at, reason)
            });
            assert_eq!(
                (halted_at, reason),
                (
                    Some(0),
                    Some(
                        forge_ui_base::resolve_user_text(&UserText::from(
                            integration_disabled_message(&obs)
                        ))
                        .inline()
                    )
                )
            );
        }
    }

    mod request_close {
        use super::*;

        fn close_outcome(run: RunControl, phase: TestRunPhase) -> (bool, usize) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            let closes = closes_of(cx, &modal);
            modal.update(cx, |modal, cx| {
                modal.run = run;
                modal.phase = phase;
                modal.request_close(cx);
            });

            let prompt = modal.read_with(cx, |modal, _| modal.close_prompt);
            let closed = *closes.borrow();
            (prompt, closed)
        }

        #[rstest]
        #[case::dispatching(TestRunPhase::Awaiting)]
        #[case::running(TestRunPhase::Running)]
        fn prompts_while_run_open(#[case] phase: TestRunPhase) {
            assert_eq!(close_outcome(RunControl::Dispatching, phase), (true, 0));
        }

        #[rstest]
        #[case::ended(RunControl::Ended, TestRunPhase::Running)]
        #[case::refused(RunControl::Refused, TestRunPhase::Awaiting)]
        #[case::done(RunControl::Dispatching, TestRunPhase::Done { errors: 0 })]
        #[case::halted(RunControl::Dispatching, TestRunPhase::Halted { step: 0 })]
        fn closes_immediately_when_run_settled(
            #[case] run: RunControl,
            #[case] phase: TestRunPhase,
        ) {
            assert_eq!(close_outcome(run, phase), (false, 1));
        }
    }

    mod return_to_test_run {
        use super::*;

        #[gpui::test]
        fn hides_close_prompt_keeping_run_showing(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            let closes = closes_of(cx, &modal);
            modal.update(cx, |modal, cx| {
                modal.phase = TestRunPhase::Running;
                modal.request_close(cx);
                modal.return_to_test_run(cx);
            });

            let state = modal.read_with(cx, |modal, _| {
                (modal.close_prompt, phase_name(&modal.phase))
            });
            assert_eq!((state, *closes.borrow()), ((false, "running"), 0));
        }
    }

    mod stop_test {
        use super::*;

        #[gpui::test]
        fn cancels_waiting_step_without_reporting(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let mut events = rig.bus.subscribe();
            let modal = rig.modal(cx);
            rig.settle_until_step_runs(cx, &modal);

            modal.update(cx, |modal, cx| modal.stop_test(cx));
            rig.settle_until(cx, |cx| modal.read_with(cx, run_ended));

            let mut finished = 0;
            while let Ok(Some(event)) = events.try_recv() {
                if event.kind == "action.done" {
                    finished += 1;
                }
            }
            assert_eq!((finished, toasts(cx)), (0, Vec::new()));
        }

        #[gpui::test]
        fn cancels_run_when_pressed_before_dispatch_answers(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            let dispatching =
                modal.read_with(cx, |modal, _| matches!(modal.run, RunControl::Dispatching));

            modal.update(cx, |modal, cx| modal.stop_test(cx));
            rig.settle_until(cx, |cx| modal.read_with(cx, run_ended));

            let ended = modal.read_with(cx, |modal, _| matches!(modal.run, RunControl::Ended));
            assert_eq!((dispatching, ended), (true, true));
        }
    }

    mod keep_running {
        use super::*;

        #[gpui::test]
        fn reports_finish_in_one_toast(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            rig.settle_until_step_runs(cx, &modal);

            modal.update(cx, |modal, cx| modal.keep_running(cx));
            rig.open_gate();
            rig.settle_until(cx, |cx| modal.read_with(cx, run_ended));

            let kinds: Vec<ToastKind> = toasts(cx).into_iter().map(|(kind, _)| kind).collect();
            assert_eq!(kinds, vec![ToastKind::Success]);
        }

        #[gpui::test]
        fn raises_error_toast_instead_of_modal_error_when_dispatch_fails_after_close(
            cx: &mut gpui::TestAppContext,
        ) {
            let rig = WatchedRig::new(cx);
            let stopped = rig.rt.block_on(rig.scheduler.stopped(RUN_SETTLE));
            assert_eq!(stopped, forge_net::TaskShutdown::Drained);
            let modal = rig.modal(cx);
            let failures = failures_of(cx, &modal);

            modal.update(cx, |modal, cx| modal.keep_running(cx));
            rig.settle_until(cx, |cx| modal.read_with(cx, run_ended));

            let kinds: Vec<ToastKind> = toasts(cx).into_iter().map(|(kind, _)| kind).collect();
            assert_eq!((kinds, *failures.borrow()), (vec![ToastKind::Error], 0));
        }
    }

    mod on_run_end {
        use super::*;

        fn phase_after(before: TestRunPhase, end: RunEnd) -> &'static str {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            modal.update(cx, |modal, cx| {
                modal.phase = before;
                modal.on_run_end(end, cx);
            });

            modal.read_with(cx, |modal, _| phase_name(&modal.phase))
        }

        #[rstest]
        #[case::never_started(TestRunPhase::Awaiting, RunEnd::NotStarted, "not started")]
        #[case::cancelled_while_running(
            TestRunPhase::Running,
            RunEnd::Finished(ExecutionOutcome::Cancelled),
            "stopped"
        )]
        fn marks_early_end(
            #[case] before: TestRunPhase,
            #[case] end: RunEnd,
            #[case] expected: &str,
        ) {
            assert_eq!(phase_after(before, end), expected);
        }

        #[rstest]
        #[case::succeeded_while_running(
            TestRunPhase::Running,
            RunEnd::Finished(ExecutionOutcome::Success),
            "running"
        )]
        #[case::cancelled_after_last_step(
            TestRunPhase::Done { errors: 0 },
            RunEnd::Finished(ExecutionOutcome::Cancelled),
            "done"
        )]
        #[case::not_started_after_halt(TestRunPhase::Halted { step: 0 }, RunEnd::NotStarted, "halted")]
        fn keeps_settled_phase(
            #[case] before: TestRunPhase,
            #[case] end: RunEnd,
            #[case] expected: &str,
        ) {
            assert_eq!(phase_after(before, end), expected);
        }

        #[gpui::test]
        fn hides_close_prompt(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            modal.update(cx, |modal, cx| {
                modal.phase = TestRunPhase::Running;
                modal.request_close(cx);
            });
            let asked = modal.read_with(cx, |modal, _| modal.close_prompt);

            modal.update(cx, |modal, cx| {
                modal.on_run_end(RunEnd::Finished(ExecutionOutcome::Success), cx)
            });

            let prompt = modal.read_with(cx, |modal, _| modal.close_prompt);
            assert_eq!((asked, prompt), (true, false));
        }
    }

    mod on_test_event {
        use super::*;

        fn skip_outcome(foreign: bool) -> (bool, &'static str) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let rig = WatchedRig::new(cx);
            let modal = rig.modal(cx);
            let settled = modal.update(cx, |modal, cx| {
                modal.phase = TestRunPhase::Awaiting;
                let skipped = ActionSkipped {
                    action_id: if foreign {
                        ActionId::new()
                    } else {
                        modal.action_id
                    },
                    reason: "queue busy".to_owned(),
                    queue_id: rig.action.queue_id,
                }
                .into_event(forge_events::EventSource::Core, Some(modal.dispatched));
                modal.on_test_event(&skipped, cx)
            });
            let phase = modal.read_with(cx, |modal, _| phase_name(&modal.phase));
            (settled, phase)
        }

        #[test]
        fn marks_not_started_when_dispatched_run_skipped() {
            assert_eq!(skip_outcome(false), (true, "not started"));
        }

        #[test]
        fn ignores_skip_of_other_action() {
            assert_eq!(skip_outcome(true), (false, "awaiting"));
        }
    }

    mod background_report {
        use super::*;

        fn failed_end() -> RunEnd {
            RunEnd::Finished(ExecutionOutcome::Failed(UserText::from(
                forge_types::VerbatimText::new("scene missing"),
            )))
        }

        fn every_end() -> [RunEnd; 4] {
            [
                RunEnd::Finished(ExecutionOutcome::Success),
                failed_end(),
                RunEnd::Finished(ExecutionOutcome::Cancelled),
                RunEnd::NotStarted,
            ]
        }

        #[rstest]
        #[case::finished(RunEnd::Finished(ExecutionOutcome::Success), ToastKind::Success)]
        #[case::failed(failed_end(), ToastKind::Error)]
        #[case::stopped(RunEnd::Finished(ExecutionOutcome::Cancelled), ToastKind::Info)]
        #[case::not_started(RunEnd::NotStarted, ToastKind::Warn)]
        fn toast_kind_matches_run_end(#[case] end: RunEnd, #[case] expected: ToastKind) {
            install_language(forge_storage::Language::En);

            assert_eq!(background_report("Hydrate", &end).0, expected);
        }

        #[rstest]
        #[case::finished(RunEnd::Finished(ExecutionOutcome::Success))]
        #[case::failed(failed_end())]
        #[case::stopped(RunEnd::Finished(ExecutionOutcome::Cancelled))]
        #[case::not_started(RunEnd::NotStarted)]
        fn names_action(#[case] end: RunEnd) {
            install_language(forge_storage::Language::En);

            let (_, text) = background_report("Hydrate", &end);

            assert!(text.contains("Hydrate"), "{text}");
        }

        #[test]
        fn carries_failure_reason() {
            install_language(forge_storage::Language::En);

            let (_, text) = background_report("Hydrate", &failed_end());

            assert!(text.contains("scene missing"), "{text}");
        }

        #[test]
        fn reads_differently_per_run_end() {
            install_language(forge_storage::Language::En);

            let mut texts: Vec<String> = every_end()
                .iter()
                .map(|end| background_report("Hydrate", end).1)
                .collect();
            texts.sort();
            texts.dedup();

            assert_eq!(texts.len(), 4, "{texts:?}");
        }
    }
}
