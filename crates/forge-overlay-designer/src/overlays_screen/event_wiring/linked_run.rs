use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::{ActivePresentation, PushToast, ToastKind, tr};
use forge_engine::{ActionDetail, ActionsService, QueueSchedulerHandle};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_types::ActionId;
use gpui::{App, Context, Entity, FocusHandle, Subscription, Window, prelude::*};

use forge_run_kit::{
    TestRunEvent, TestRunLaunch, TestRunModal, TestRunRegistries, default_test_trigger,
};
use forge_ui_base::Generation;
use forge_ui_base::RepoFailure;

pub(in crate::overlays_screen) struct LinkedRunLaunch {
    pub(crate) actions: Arc<ActionsService>,
    pub(crate) triggers: Arc<TriggerRegistry>,
    pub(crate) sub_actions: Arc<SubActionRegistry>,
    pub(crate) bus: Arc<EventBus>,
    pub(crate) scheduler: QueueSchedulerHandle,
    pub(crate) rt_handle: tokio::runtime::Handle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlays_screen) enum LinkedActions {
    Unlinked,
    One(ActionId),
    Several,
}

impl LinkedActions {
    pub(in crate::overlays_screen) fn of(ids: impl IntoIterator<Item = ActionId>) -> Self {
        let mut ids = ids.into_iter();
        match (ids.next(), ids.next()) {
            (None, _) => Self::Unlinked,
            (Some(id), None) => Self::One(id),
            (Some(_), Some(_)) => Self::Several,
        }
    }
}

enum TriggerPick {
    FirstEnabled,
    Chosen(Option<usize>),
}

impl TriggerPick {
    fn resolve(self, detail: &ActionDetail) -> Option<usize> {
        match self {
            Self::FirstEnabled => default_test_trigger(detail),
            Self::Chosen(selected) => selected,
        }
    }
}

pub(in crate::overlays_screen) struct LinkedRunHost {
    handles: LinkedRunLaunch,
    modal: Option<Entity<TestRunModal>>,
    _modal_sub: Option<Subscription>,
    opening: Generation,
    feeds_focus: FocusHandle,
}

impl LinkedRunHost {
    pub(in crate::overlays_screen) fn new(
        handles: LinkedRunLaunch,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|host: &mut Self, cx| host.hand_off(cx))
            .detach();
        Self {
            handles,
            modal: None,
            _modal_sub: None,
            opening: Generation::default(),
            feeds_focus: cx.focus_handle(),
        }
    }

    pub(in crate::overlays_screen) fn modal(&self) -> Option<Entity<TestRunModal>> {
        self.modal.clone()
    }

    pub(in crate::overlays_screen) fn is_open(&self) -> bool {
        self.modal.is_some()
    }

    pub(in crate::overlays_screen) fn feeds_focus(&self) -> &FocusHandle {
        &self.feeds_focus
    }

    pub(in crate::overlays_screen) fn run(&mut self, action_id: ActionId, cx: &mut Context<Self>) {
        self.open(action_id, TriggerPick::FirstEnabled, cx);
    }

    pub(in crate::overlays_screen) fn run_linked(
        &mut self,
        linked: LinkedActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match linked {
            LinkedActions::One(action_id) => self.run(action_id, cx),
            LinkedActions::Several => {
                window.focus(&self.feeds_focus, cx);
                cx.notify();
            }
            LinkedActions::Unlinked => {}
        }
    }

    fn open(&mut self, action_id: ActionId, pick: TriggerPick, cx: &mut Context<Self>) {
        let ticket = self.opening.next();
        let actions = Arc::clone(&self.handles.actions);
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move {
                actions
                    .load_detail(action_id)
                    .await
                    .map_err(RepoFailure::from)
            },
            move |this, loaded, cx| this.settle_open(ticket, pick, loaded, cx),
            cx,
        );
    }

    fn settle_open(
        &mut self,
        ticket: u64,
        pick: TriggerPick,
        loaded: Result<ActionDetail, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        if !self.opening.is_current(ticket) {
            return;
        }
        match loaded {
            Ok(detail) => {
                let selected = pick.resolve(&detail);
                self.show(&detail, selected, cx);
            }
            Err(failure) => {
                tracing::warn!(error = %failure, "the action to run for this overlay is unreadable");
                cx.push_toast(ToastKind::Error, failure.text());
            }
        }
        cx.notify();
    }

    fn show(&mut self, detail: &ActionDetail, selected: Option<usize>, cx: &mut Context<Self>) {
        self.hand_off(cx);
        let palette = cx.palette();
        let launch = TestRunLaunch::prepare(
            detail,
            selected,
            TestRunRegistries {
                triggers: &self.handles.triggers,
                sub_actions: &self.handles.sub_actions,
            },
            &palette,
        );
        let bus = Arc::clone(&self.handles.bus);
        let scheduler = self.handles.scheduler.clone();
        let rt_handle = self.handles.rt_handle.clone();
        let modal = cx.new(|cx| TestRunModal::new(launch, bus, scheduler, rt_handle, cx));
        self._modal_sub = Some(cx.subscribe(&modal, Self::on_modal_event));
        self.modal = Some(modal);
    }

    fn hand_off(&mut self, cx: &mut App) {
        self._modal_sub = None;
        if let Some(modal) = self.modal.take() {
            modal.update(cx, |modal, _| modal.continue_in_background());
        }
    }

    fn on_modal_event(
        &mut self,
        modal: Entity<TestRunModal>,
        event: &TestRunEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TestRunEvent::Relaunch {
                action_id,
                selected,
            } => {
                modal.update(cx, |modal, _| modal.continue_in_background());
                self.open(*action_id, TriggerPick::Chosen(*selected), cx);
            }
            TestRunEvent::DetailChanged(_) => {}
            TestRunEvent::Closed(_) => {
                self.modal = None;
                self._modal_sub = None;
                cx.notify();
            }
            TestRunEvent::Failed(message) => {
                self.modal = None;
                self._modal_sub = None;
                cx.push_toast(
                    ToastKind::Error,
                    tr!("action_editor_test_failed", error = message.as_str()),
                );
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{Density, Presentation, ThemeId};
    use forge_storage::{MockQueueRepo, MockTriggerInstanceRepo};
    use forge_types::TriggerInstance;

    use super::*;
    use crate::test_support::{StubActions, StubHistory, action_running, trigger_of};
    use forge_run_kit::test_support::{WatchedRig, toasts};

    fn ids(count: usize) -> Vec<ActionId> {
        (0..count).map(|_| ActionId::new()).collect()
    }

    fn detail_with(triggers: Vec<TriggerInstance>) -> ActionDetail {
        ActionDetail {
            action: action_running("Scene", Vec::new()),
            trigger_instances: triggers,
            sub_action_avg_ms: Vec::new(),
            last_step_outcomes: Vec::new(),
        }
    }

    fn disabled(kind_id: &str) -> TriggerInstance {
        TriggerInstance {
            enabled: false,
            ..trigger_of(kind_id)
        }
    }

    mod linked_actions {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::none_unlinked(0, LinkedActions::Unlinked)]
        #[case::two_several(2, LinkedActions::Several)]
        #[case::three_several(3, LinkedActions::Several)]
        fn of_counts_linked_actions(#[case] count: usize, #[case] expected: LinkedActions) {
            assert_eq!(LinkedActions::of(ids(count)), expected);
        }

        #[test]
        fn of_single_action_names_it() {
            let one = ids(1);

            assert_eq!(LinkedActions::of(one.clone()), LinkedActions::One(one[0]));
        }
    }

    mod trigger_pick {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::first_run_takes_first_enabled(TriggerPick::FirstEnabled, Some(1))]
        #[case::relaunch_keeps_chosen(TriggerPick::Chosen(Some(2)), Some(2))]
        #[case::relaunch_keeps_chosen_none(TriggerPick::Chosen(None), None)]
        fn resolve(#[case] pick: TriggerPick, #[case] expected: Option<usize>) {
            let detail = detail_with(vec![disabled("a"), trigger_of("b"), trigger_of("c")]);

            assert_eq!(pick.resolve(&detail), expected);
        }
    }

    fn host_over(cx: &mut gpui::TestAppContext, rig: &WatchedRig) -> Entity<LinkedRunHost> {
        crate::test_support::install_language(forge_storage::Language::En);
        cx.update(|cx| cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy)));
        let handles = LinkedRunLaunch {
            actions: Arc::new(ActionsService::new(
                Arc::new(StubActions),
                Arc::new(MockQueueRepo::new()),
                Arc::new(StubHistory),
                Arc::new(MockTriggerInstanceRepo::new()),
            )),
            triggers: Arc::new(TriggerRegistry::new()),
            sub_actions: Arc::new(SubActionRegistry::new()),
            bus: Arc::clone(&rig.bus),
            scheduler: rig.scheduler.clone(),
            rt_handle: rig.rt.handle().clone(),
        };
        cx.update(|cx| cx.new(|cx| LinkedRunHost::new(handles, cx)))
    }

    fn detail_of(rig: &WatchedRig) -> ActionDetail {
        ActionDetail {
            action: rig.action.clone(),
            trigger_instances: Vec::new(),
            sub_action_avg_ms: Vec::new(),
            last_step_outcomes: Vec::new(),
        }
    }

    fn open_now(
        cx: &mut gpui::TestAppContext,
        host: &Entity<LinkedRunHost>,
        rig: &WatchedRig,
    ) -> Entity<TestRunModal> {
        host.update(cx, |host, cx| {
            let ticket = host.opening.next();
            host.settle_open(ticket, TriggerPick::FirstEnabled, Ok(detail_of(rig)), cx);
        });
        let modal = host
            .read_with(cx, |host, _| host.modal())
            .expect("the run opens");
        rig.settle_until_step_runs(cx, &modal);
        modal
    }

    fn toast_kinds(cx: &mut gpui::TestAppContext) -> Vec<ToastKind> {
        toasts(cx).into_iter().map(|(kind, _)| kind).collect()
    }

    mod linked_run_host {
        use super::*;

        #[gpui::test]
        fn stale_load_shows_no_modal(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);

            host.update(cx, |host, cx| {
                let stale = host.opening.next();
                host.opening.next();
                host.settle_open(stale, TriggerPick::FirstEnabled, Ok(detail_of(&rig)), cx);
            });

            assert!(!host.read_with(cx, |host, _| host.is_open()));
        }

        #[gpui::test]
        fn closed_modal_clears_host(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);
            let modal = open_now(cx, &host, &rig);
            let id = rig.action.id;

            modal.update(cx, |_, cx| cx.emit(TestRunEvent::Closed(id)));

            assert!(!host.read_with(cx, |host, _| host.is_open()));
        }

        #[gpui::test]
        fn closed_modal_raises_no_toast(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);
            let modal = open_now(cx, &host, &rig);
            let id = rig.action.id;

            modal.update(cx, |_, cx| cx.emit(TestRunEvent::Closed(id)));

            assert!(toasts(cx).is_empty());
        }

        fn failed(cx: &mut gpui::TestAppContext) -> (WatchedRig, Entity<LinkedRunHost>) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);
            let modal = open_now(cx, &host, &rig);
            modal.update(cx, |_, cx| {
                cx.emit(TestRunEvent::Failed("disk on fire".to_owned()))
            });
            (rig, host)
        }

        #[gpui::test]
        fn failed_modal_clears_host(cx: &mut gpui::TestAppContext) {
            let (_rig, host) = failed(cx);

            assert!(!host.read_with(cx, |host, _| host.is_open()));
        }

        #[gpui::test]
        fn failed_modal_toasts_reason_as_error(cx: &mut gpui::TestAppContext) {
            let (_rig, _host) = failed(cx);

            let shown: Vec<(ToastKind, bool)> = toasts(cx)
                .into_iter()
                .map(|(kind, text)| (kind, text.contains("disk on fire")))
                .collect();

            assert_eq!(shown, vec![(ToastKind::Error, true)]);
        }

        #[gpui::test]
        fn replaced_run_reports_end_in_background(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);
            let first = open_now(cx, &host, &rig);
            let second = open_now(cx, &host, &rig);
            assert_ne!(first.entity_id(), second.entity_id());

            rig.open_gate();
            rig.settle_until(cx, |cx| !toasts(cx).is_empty());

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }

        #[gpui::test]
        fn released_host_run_reports_end_in_background(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let host = host_over(cx, &rig);
            open_now(cx, &host, &rig);

            drop(host);
            cx.run_until_parked();
            rig.open_gate();
            rig.settle_until(cx, |cx| !toasts(cx).is_empty());

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }
    }
}
