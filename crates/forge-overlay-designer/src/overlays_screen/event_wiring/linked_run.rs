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
