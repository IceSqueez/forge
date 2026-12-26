use super::*;
use forge_run_kit::{
    TestRunEvent, TestRunLaunch, TestRunModal, TestRunRegistries, default_test_trigger,
};
impl ActionEditor {
    pub(in crate::actions_screen) fn start_test_run(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        let selected = default_test_trigger(detail);
        self.launch_test_run(id, selected, cx);
    }

    fn launch_test_run(&mut self, id: ActionId, selected: Option<usize>, cx: &mut Context<Self>) {
        let palette = cx.palette();
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        if detail.action.id != id {
            return;
        }
        let prepared = TestRunLaunch::prepare(
            detail,
            selected,
            TestRunRegistries {
                triggers: &self.deps.trigger_registry,
                sub_actions: &self.deps.sub_action_registry,
            },
            &palette,
        );

        let bus = Arc::clone(&self.deps.bus);
        let scheduler = self.deps.scheduler.clone();
        let rt_handle = self.deps.rt_handle.clone();
        let modal = cx.new(|cx| TestRunModal::new(prepared, bus, scheduler, rt_handle, cx));
        self.modals._test_run_sub = Some(cx.subscribe(&modal, Self::on_test_run_event));
        self.modals.test_run = Some(modal);
        cx.notify();
    }

    pub(super) fn hand_off_test_run(&mut self, cx: &mut App) {
        if let Some(modal) = self.modals.test_run.take() {
            modal.update(cx, |modal, _| modal.continue_in_background());
        }
    }

    fn on_test_run_event(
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
                self.launch_test_run(*action_id, *selected, cx);
            }
            TestRunEvent::DetailChanged(id) => self.load_detail_for(*id, cx),
            TestRunEvent::Closed(id) => {
                self.modals.test_run = None;
                self.modals._test_run_sub = None;
                self.load_detail_for(*id, cx);
                cx.notify();
            }
            TestRunEvent::Failed(message) => {
                self.modals.test_run = None;
                self.modals._test_run_sub = None;
                cx.push_toast(
                    ToastKind::Error,
                    tr!("action_editor_test_failed", error = message.as_str()),
                );
                cx.notify();
            }
        }
    }
}
