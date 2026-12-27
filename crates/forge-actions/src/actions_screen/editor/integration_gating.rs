use super::*;
use forge_components::{ActivePresentation, integration_disabled_notice};
use forge_integration_presence::{ClosedGate, IntegrationSwitch};
use forge_types::IntegrationId;
use forge_ui_base::integration_name;

impl ActionEditor {
    pub(in crate::actions_screen) fn attach_integration_switch(
        &mut self,
        switch: IntegrationSwitch,
        cx: &mut Context<Self>,
    ) {
        self.integrations = Some(switch.watch(cx, |this: &mut Self, off, cx| {
            if let Some(integrations) = &mut this.integrations {
                integrations.replace(off, cx);
            }
            this.recompute_step_health();
        }));
        self.recompute_step_health();
    }

    fn switched_off_step_owner(&self, step: &SubActionStep) -> Option<IntegrationId> {
        if !step.enabled {
            return None;
        }
        let integrations = self.integrations.as_ref()?;
        integrations
            .off_owner(
                self.deps
                    .sub_action_registry
                    .owning_integration(&step.kind_id),
            )
            .cloned()
    }

    fn failed_step_owner(&self, step: &SubActionStep) -> Option<IntegrationId> {
        if !step.enabled {
            return None;
        }
        let integrations = self.integrations.as_ref()?;
        integrations
            .failed_owner(
                self.deps
                    .sub_action_registry
                    .owning_integration(&step.kind_id),
            )
            .cloned()
    }

    pub(super) fn closed_step_gate(&self, step: &SubActionStep) -> Option<ClosedGate> {
        if let Some(owner) = self.switched_off_step_owner(step) {
            return Some(ClosedGate::SwitchedOff(owner));
        }
        self.failed_step_owner(step).map(ClosedGate::Failed)
    }

    pub(super) fn uncovered_trigger_category(
        &self,
        kind_id: &str,
    ) -> Option<forge_platform_core::IntegrationCategory> {
        self.integrations.as_ref()?.uncovered_category(kind_id)
    }

    pub(super) fn switched_off_trigger_owner(&self, kind_id: &str) -> Option<IntegrationId> {
        let integrations = self.integrations.as_ref()?;
        integrations
            .off_owner(self.deps.trigger_registry.owning_integration(kind_id))
            .cloned()
    }

    fn enable_integration(&mut self, owner: &IntegrationId, cx: &mut Context<Self>) {
        if let Some(integrations) = &self.integrations {
            integrations.enable(owner);
        }
        cx.notify();
    }

    pub(super) fn render_closed_gate_notice(
        &self,
        gate: &ClosedGate,
        id: SharedString,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = gate.owner().clone();
        let name = integration_name(&owner).to_string();
        let (message, action_label) = match gate {
            ClosedGate::SwitchedOff(_) => (
                div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(tr!(
                        "action_editor_step_disabled_prefix",
                        name = name.clone()
                    ))
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_color(palette.danger)
                            .child(tr!("integration_disable_reason")),
                    ),
                tr!("integration_disabled_enable", name = name),
            ),
            ClosedGate::Failed(_) => (
                div()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(tr!("action_editor_step_failed_notice", name = name)),
                tr!("integration_retry"),
            ),
        };
        integration_disabled_notice(id, message, action_label, palette)
            .on_enable(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.enable_integration(&owner, cx)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
pub(in crate::actions_screen) mod tests {
    use forge_components::ThemeId;
    use forge_storage::MockQueueRepo;
    use forge_storage::MockSoundboardClipsRepo;
    use forge_storage::MockTriggerInstanceRepo;
    use forge_storage::QueueRepo;
    use forge_storage::{DataProvider, SoundboardClipsRepo};

    use super::*;
    use crate::test_support::{
        ActionsRepos, StubActions, action_running, actions_deps, actions_screen, lifecycle_switch,
        owned_sub_actions, owned_triggers, runtime, switch_lifecycle, test_backend, toggled_step,
    };
    use forge_components::Presentation;
    use forge_integration_lifecycle::{LifecycleState, LifecycleStates};
    use rstest::rstest;

    const OBS_SCENE: &str = "obs.scene.set";
    const OBS_SCENE_CHANGED: &str = "obs.scene.changed";
    const CORE_LOG: &str = "core.log";

    pub(in crate::actions_screen) fn obs() -> IntegrationId {
        IntegrationId::new("obs")
    }

    fn obs_in(state: LifecycleState) -> LifecycleStates {
        LifecycleStates::from([(obs(), state)])
    }

    pub(in crate::actions_screen) fn detail(steps: Vec<SubActionStep>) -> ActionDetail {
        ActionDetail {
            action: action_running("Scene", steps),
            trigger_instances: Vec::new(),
            sub_action_avg_ms: Vec::new(),
            last_step_outcomes: Vec::new(),
        }
    }

    pub(in crate::actions_screen) struct Rig {
        pub(in crate::actions_screen) view: Entity<ActionEditor>,
        pub(in crate::actions_screen) host: Entity<ScreenActionsView>,
        lifecycle: Entity<forge_integration_presence::IntegrationLifecycle>,
        _rt: tokio::runtime::Runtime,
    }

    impl Rig {
        pub(in crate::actions_screen) fn open(
            cx: &mut gpui::TestAppContext,
            initial: LifecycleState,
            open: Option<ActionDetail>,
        ) -> Self {
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = runtime();
            let (lifecycle, switch) = lifecycle_switch(cx, &rt, obs_in(initial));
            let action_repo: Arc<dyn ActionRepo> = Arc::new(StubActions);
            let queue_repo: Arc<dyn QueueRepo> = Arc::new(MockQueueRepo::new());
            let trigger_repo: Arc<dyn TriggerInstanceRepo> =
                Arc::new(MockTriggerInstanceRepo::new());
            let clips: Arc<dyn SoundboardClipsRepo> = Arc::new(MockSoundboardClipsRepo::new());
            let (backend, _writes) = test_backend();
            let deps = actions_deps(
                &rt,
                ActionsRepos {
                    actions: action_repo,
                    queues: queue_repo,
                    triggers: trigger_repo,
                    scripts: backend.script_repo(),
                    clips,
                    media: backend.media_repo(),
                    globals: backend.globals_repo(),
                    sub_actions: owned_sub_actions(&[(OBS_SCENE, "obs")]),
                    trigger_kinds: owned_triggers(&[(OBS_SCENE_CHANGED, "obs")]),
                },
            );
            let host = cx.update(|cx| {
                cx.new(|cx| {
                    let view = actions_screen(deps, backend.settings_repo(), cx);
                    view.editor.update(cx, |editor, _| editor.detail = open);
                    view.with_integration_switch(switch, cx)
                })
            });
            let view = host.read_with(cx, |host, _| host.editor.clone());
            Self {
                view,
                host,
                lifecycle,
                _rt: rt,
            }
        }

        fn flagged(&self, cx: &mut gpui::TestAppContext) -> Vec<Option<IntegrationId>> {
            self.view.read_with(cx, |view, _| {
                view.step_health
                    .iter()
                    .map(|health| health.disabled_integration().cloned())
                    .collect()
            })
        }

        fn flagged_failed(&self, cx: &mut gpui::TestAppContext) -> Vec<Option<IntegrationId>> {
            self.view.read_with(cx, |view, _| {
                view.step_health
                    .iter()
                    .map(|health| health.failed_integration().cloned())
                    .collect()
            })
        }
    }

    fn failed() -> LifecycleState {
        LifecycleState::Failed(crate::test_support::start_failure("token revoked"))
    }

    mod step_health {
        use super::*;

        #[gpui::test]
        fn flags_open_action_once_switch_attached(cx: &mut gpui::TestAppContext) {
            let rig = Rig::open(
                cx,
                LifecycleState::Disabled,
                Some(detail(vec![
                    toggled_step(CORE_LOG, true),
                    toggled_step(OBS_SCENE, true),
                ])),
            );

            assert_eq!(rig.flagged(cx), vec![None, Some(obs())]);
        }

        fn running_scene_step(cx: &mut gpui::TestAppContext) -> Rig {
            Rig::open(
                cx,
                LifecycleState::Running,
                Some(detail(vec![
                    toggled_step(CORE_LOG, true),
                    toggled_step(OBS_SCENE, true),
                ])),
            )
        }

        #[gpui::test]
        fn flags_step_when_owner_switches_off(cx: &mut gpui::TestAppContext) {
            let rig = running_scene_step(cx);

            switch_lifecycle(cx, &rig.lifecycle, obs_in(LifecycleState::Stopping));

            assert_eq!(rig.flagged(cx), vec![None, Some(obs())]);
        }

        #[gpui::test]
        fn clears_switched_off_flag_when_owner_runs_again(cx: &mut gpui::TestAppContext) {
            let rig = running_scene_step(cx);
            switch_lifecycle(cx, &rig.lifecycle, obs_in(LifecycleState::Stopping));

            switch_lifecycle(cx, &rig.lifecycle, obs_in(LifecycleState::Running));

            assert_eq!(rig.flagged(cx), vec![None, None]);
        }

        #[gpui::test]
        fn flags_step_when_owner_fails(cx: &mut gpui::TestAppContext) {
            let rig = running_scene_step(cx);

            switch_lifecycle(cx, &rig.lifecycle, obs_in(failed()));

            assert_eq!(rig.flagged_failed(cx), vec![None, Some(obs())]);
        }

        #[gpui::test]
        fn clears_failed_flag_when_owner_recovers(cx: &mut gpui::TestAppContext) {
            let rig = running_scene_step(cx);
            switch_lifecycle(cx, &rig.lifecycle, obs_in(failed()));

            switch_lifecycle(cx, &rig.lifecycle, obs_in(LifecycleState::Running));

            assert_eq!(rig.flagged_failed(cx), vec![None, None]);
        }
    }

    #[rstest]
    #[case::enabled_owned_step(toggled_step(OBS_SCENE, true), Some(obs()))]
    #[case::disabled_owned_step(toggled_step(OBS_SCENE, false), None)]
    #[case::ownerless_step(toggled_step(CORE_LOG, true), None)]
    fn switched_off_step_owner_marks_only_enabled_owned_step(
        #[case] step: SubActionStep,
        #[case] expected: Option<IntegrationId>,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let rig = Rig::open(&mut cx, LifecycleState::Disabled, None);

        let owner = rig
            .view
            .read_with(&cx, |view, _| view.switched_off_step_owner(&step));

        assert_eq!(owner, expected);
    }

    #[rstest]
    #[case::owned_trigger(OBS_SCENE_CHANGED, Some(obs()))]
    #[case::ownerless_trigger("core.timer", None)]
    fn switched_off_trigger_owner_marks_owned_trigger(
        #[case] kind: &str,
        #[case] expected: Option<IntegrationId>,
    ) {
        let mut cx = gpui::TestAppContext::single();
        let rig = Rig::open(&mut cx, LifecycleState::Disabled, None);

        let owner = rig
            .view
            .read_with(&cx, |view, _| view.switched_off_trigger_owner(kind));

        assert_eq!(owner, expected);
    }

    mod closed_step_gate {
        use super::*;

        #[rstest]
        #[case::switched_off_owner(
            LifecycleState::Disabled,
            toggled_step(OBS_SCENE, true),
            Some(ClosedGate::SwitchedOff(obs()))
        )]
        #[case::failed_owner(
            failed(),
            toggled_step(OBS_SCENE, true),
            Some(ClosedGate::Failed(obs()))
        )]
        #[case::disabled_step_of_failed_owner(failed(), toggled_step(OBS_SCENE, false), None)]
        #[case::ownerless_step(failed(), toggled_step(CORE_LOG, true), None)]
        #[case::running_owner(LifecycleState::Running, toggled_step(OBS_SCENE, true), None)]
        fn follows_owner_lifecycle(
            #[case] state: LifecycleState,
            #[case] probe: SubActionStep,
            #[case] expected: Option<ClosedGate>,
        ) {
            let mut cx = gpui::TestAppContext::single();
            let rig = Rig::open(&mut cx, state, None);

            let gate = rig
                .view
                .read_with(&cx, |view, _| view.closed_step_gate(&probe));

            assert_eq!(gate, expected);
        }

        #[gpui::test]
        fn closes_when_owner_fails_after_screen_opened(cx: &mut gpui::TestAppContext) {
            let rig = Rig::open(cx, LifecycleState::Running, None);

            switch_lifecycle(cx, &rig.lifecycle, obs_in(failed()));
            let gate = rig.view.read_with(cx, |view, _| {
                view.closed_step_gate(&toggled_step(OBS_SCENE, true))
            });

            assert_eq!(gate, Some(ClosedGate::Failed(obs())));
        }
    }
}
