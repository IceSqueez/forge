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

#[cfg(test)]
mod tests {
    use forge_components::{Presentation, ThemeId, ToastKind};
    use forge_storage::{
        DataProvider, MockQueueRepo, MockSoundboardClipsRepo, MockTriggerInstanceRepo,
    };

    use super::*;
    use crate::test_support::{ActionsRepos, StubActions, actions_deps, test_backend};
    use forge_run_kit::test_support::{WatchedRig, press_run_again, toasts};

    fn editor_over(cx: &mut gpui::TestAppContext, rig: &WatchedRig) -> Entity<ActionEditor> {
        crate::test_support::install_language(forge_storage::Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let (backend, _writes) = test_backend();
        let mut deps = actions_deps(
            &rig.rt,
            ActionsRepos {
                actions: Arc::new(StubActions),
                queues: Arc::new(MockQueueRepo::new()),
                triggers: Arc::new(MockTriggerInstanceRepo::new()),
                scripts: backend.script_repo(),
                clips: Arc::new(MockSoundboardClipsRepo::new()),
                media: backend.media_repo(),
                globals: backend.globals_repo(),
                sub_actions: SubActionRegistry::new(),
                trigger_kinds: TriggerRegistry::new(),
            },
        );
        deps.bus = Arc::clone(&rig.bus);
        deps.scheduler = rig.scheduler.clone();
        let detail = ActionDetail {
            action: rig.action.clone(),
            trigger_instances: Vec::new(),
            sub_action_avg_ms: Vec::new(),
            last_step_outcomes: Vec::new(),
        };
        let selected = Some(rig.action.id);
        cx.update(|cx| {
            cx.new(|cx| {
                let mut editor = ActionEditor::new(
                    deps,
                    backend.settings_repo(),
                    Arc::new(OverlayKindRegistry::new()),
                    Arc::new(AtomicU64::new(0)),
                    selected,
                    cx,
                );
                editor.show_detail(detail);
                editor
            })
        })
    }

    fn running_test(
        cx: &mut gpui::TestAppContext,
        rig: &WatchedRig,
        editor: &Entity<ActionEditor>,
    ) -> Entity<TestRunModal> {
        editor.update(cx, |editor, cx| editor.start_test_run(cx));
        let modal = editor
            .read_with(cx, |editor, _| editor.test_run_modal())
            .expect("the test run opens");
        rig.settle_until_step_runs(cx, &modal);
        modal
    }

    fn toast_kinds(cx: &mut gpui::TestAppContext) -> Vec<ToastKind> {
        toasts(cx).into_iter().map(|(kind, _)| kind).collect()
    }

    mod run_again_mid_run {
        use super::*;

        #[gpui::test]
        fn opens_new_run(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let editor = editor_over(cx, &rig);
            let first = running_test(cx, &rig, &editor);

            first.update(cx, press_run_again);

            let second = editor.read_with(cx, |editor, _| editor.test_run_modal());
            assert!(second.is_some_and(|second| second.entity_id() != first.entity_id()));
        }

        #[gpui::test]
        fn reports_old_run_in_toast(cx: &mut gpui::TestAppContext) {
            let rig = WatchedRig::new(cx);
            let editor = editor_over(cx, &rig);
            let first = running_test(cx, &rig, &editor);
            first.update(cx, press_run_again);

            rig.open_gate();
            rig.settle_until(cx, |cx| !toasts(cx).is_empty());

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }
    }

    #[gpui::test]
    fn leaving_editor_mid_run_reports_test_end_in_toast(cx: &mut gpui::TestAppContext) {
        let rig = WatchedRig::new(cx);
        let editor = editor_over(cx, &rig);
        running_test(cx, &rig, &editor);

        drop(editor);
        cx.run_until_parked();
        rig.open_gate();
        rig.settle_until(cx, |cx| !toasts(cx).is_empty());

        assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
    }
}
