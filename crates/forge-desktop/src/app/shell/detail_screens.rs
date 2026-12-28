use super::*;

impl AppShell {
    pub(super) fn builtin_detail_screen(
        id: &IntegrationId,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        let builtin = match id.as_str() {
            forge_midi::vocabulary::INTEGRATION_ID => return Self::midi_screen(handles, cx),
            forge_hotkey::vocabulary::INTEGRATION_ID => {
                return Self::hotkeys_screen(
                    handles,
                    handles.integrations.hotkey_reconciler.clone(),
                    cx,
                );
            }
            _ => handles.integrations.builtins.get(id),
        };
        if builtin.is_none()
            && let Some(setup) = handles.integrations.pre_connection.setup(id)
        {
            return Self::setup_screen(id, setup, handles, cx);
        }
        let registered = builtin.is_some();
        let object = builtin.unwrap_or_else(|| unavailable_builtin(id));

        let services = Self::detail_services(id, handles);
        let detail = cx.new(|cx| {
            let mut detail = IntegrationDetail::new(object, services, cx);
            if registered {
                detail.follow_registry(handles.integrations.builtins.clone(), cx);
            }
            detail
        });
        Self::follow_nav(&detail, cx);
        Self::follow_setup_commit(&detail, id, cx);
        cx.subscribe(&detail, |this, _view, _: &IntegrationSignedOut, cx| {
            this.rebuild_current(cx);
        })
        .detach();
        cx.subscribe(&detail, |this, _view, _: &IntegrationClientRetired, cx| {
            this.rebuild_current(cx);
        })
        .detach();
        detail.into()
    }

    fn detail_services(id: &IntegrationId, handles: &Arc<RuntimeHandles>) -> DetailServices {
        let history = handles.backend.history_repo();
        let trigger_registry = handles.automation.trigger_registry.clone();
        let sub_actions = Arc::clone(&handles.automation.sub_action_registry);
        let actions = handles.backend.action_repo();
        let rt_handle = handles.rt_handle.clone();
        let action_engine = handles.automation.action_engine.clone();
        let slot = handles.integrations.supervisor.slot(id);
        let sign_out = handles.integrations.sign_out.clone();
        DetailServices {
            rt_handle,
            action_engine,
            history,
            trigger_registry,
            sub_actions,
            actions,
            slot,
            pre_connection: handles.integrations.pre_connection.clone(),
            sign_out,
        }
    }

    pub(super) fn failed_screen(
        id: &IntegrationId,
        topics: &Topics,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        let lifecycle = topics.integration_lifecycle.clone();
        let slot = handles.integrations.supervisor.slot(id);
        let rt_handle = handles.rt_handle.clone();
        let id = id.clone();
        let view =
            cx.new(|cx| IntegrationFailedView::new(id.clone(), lifecycle, slot, rt_handle, cx));
        Self::follow_nav(&view, cx);
        Self::follow_live_detail(&view, cx);
        view.into()
    }

    pub(super) fn disabled_screen(
        id: &IntegrationId,
        topics: &Topics,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        let launch = DisabledLaunch {
            slot: handles.integrations.supervisor.slot(id),
            backend: Arc::clone(&handles.backend),
            sub_actions: Arc::clone(&handles.automation.sub_action_registry),
            triggers: Arc::clone(&handles.automation.trigger_registry),
            rt_handle: handles.rt_handle.clone(),
        };
        let lifecycle = topics.integration_lifecycle.clone();
        let id = id.clone();
        let view = cx.new(|cx| IntegrationDisabledView::new(id, lifecycle, launch, cx));
        Self::follow_nav(&view, cx);
        view.into()
    }

    fn setup_screen(
        id: &IntegrationId,
        setup: Arc<dyn IntegrationSetup>,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        let rt_handle = handles.rt_handle.clone();
        let integration = id.clone();
        let page = cx.new(|cx| SetupPage::connect(integration, setup, rt_handle, cx));
        Self::follow_nav(&page, cx);
        Self::follow_setup_commit(&page, id, cx);
        page.into()
    }

    fn follow_setup_commit<V: EventEmitter<SetupCommitted>>(
        view: &Entity<V>,
        id: &IntegrationId,
        cx: &mut Context<Self>,
    ) {
        let id = id.clone();
        cx.subscribe(view, move |this, _view, _: &SetupCommitted, cx| {
            this.enable_integration(&id);
            this.rebuild_current(cx);
        })
        .detach();
    }

    fn hotkeys_screen(
        handles: &Arc<RuntimeHandles>,
        reconciler: Arc<HotkeyReconciler>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        let backend = Arc::clone(&handles.backend);
        let settings = handles.backend.settings_repo();
        let bus = Arc::clone(&handles.core.bus);
        let rt_handle = handles.rt_handle.clone();
        let engine = handles
            .integrations
            .supervisor
            .slot(&forge_hotkey::HOTKEY_INTEGRATION.id);
        let view = cx.new(|cx| {
            HotkeysScreenView::new(reconciler, engine, backend, settings, bus, rt_handle, cx)
        });
        Self::routed(view, cx)
    }

    fn midi_screen(handles: &Arc<RuntimeHandles>, cx: &mut Context<Self>) -> AnyView {
        let sink = Arc::clone(&handles.integrations.midi_sink);
        let integration = handles
            .integrations
            .supervisor
            .slot(&forge_midi::MIDI_INTEGRATION.id);
        let trigger_repo = handles.backend.trigger_instance_repo();
        let action_repo = handles.backend.action_repo();
        let settings = handles.backend.settings_repo();
        let bus = Arc::clone(&handles.core.bus);
        let rt_handle = handles.rt_handle.clone();
        let view = cx.new(|cx| {
            MidiScreenView::new(
                sink,
                integration,
                trigger_repo,
                action_repo,
                settings,
                bus,
                rt_handle,
                cx,
            )
        });
        Self::routed(view, cx)
    }
}

#[cfg(test)]
mod tests {
    use forge_audience_screens::{BotSenderChoice, ChatFeed, EventLog, EventLoss, HomeStats};
    use forge_audio_screens::SpeakState;
    use forge_automation_data::{Globals, QueueHealth};
    use forge_host::{BuiltinObject, BuiltinRegistry};
    use forge_integration_screens::PlatformConnectivity;
    use forge_maintenance::{GithubArtifactDownloader, ProblemReport, UpdateFlow};
    use forge_types::PlatformId;
    use forge_ui_base::AwakeState;
    use gpui::{EntityId, TestAppContext, VisualTestContext};

    use super::*;

    const SCRIPTED: &str = "scripted";

    struct OpenedShell<'a> {
        shell: Entity<AppShell>,
        handles: Arc<RuntimeHandles>,
        vcx: &'a mut VisualTestContext,
    }

    impl OpenedShell<'_> {
        fn shown(&mut self) -> EntityId {
            self.shell
                .read_with(self.vcx, |shell, _| shell.router.content.entity_id())
        }

        fn change_registry(&mut self, change: impl FnOnce(&BuiltinRegistry)) {
            change(&self.handles.integrations.builtins);
            self.vcx.run_until_parked();
        }
    }

    fn outlive_the_test_scheduler(rt: tokio::runtime::Runtime) {
        std::mem::forget(rt);
    }

    fn scripted() -> IntegrationId {
        IntegrationId::new(SCRIPTED)
    }

    fn topics(handles: &Arc<RuntimeHandles>, cx: &mut App) -> Topics {
        let lifecycle = handles.integrations.supervisor.watch().current();
        Topics::new(
            cx.new(|_| ChatFeed::default()),
            cx.new(|_| HomeStats::default()),
            cx.new(|_| EventLog::default()),
            cx.new(|_| Globals::empty()),
            cx.new(|_| PlatformConnectivity::default()),
            cx.new(|_| SpeakState::new()),
            cx.new(|_| QueueHealth::default()),
            cx.new(|_| EventLoss::new()),
            cx.new(|_| AwakeState::default()),
            cx.new(|_| IntegrationLifecycle::new(lifecycle)),
            cx.new(|_| {
                UpdateFlow::new(
                    Arc::clone(&handles.backend),
                    Arc::new(GithubArtifactDownloader),
                    handles.rt_handle.clone(),
                    forge_ui_base::app_paths().data_dir(),
                )
            }),
            cx.new(|_| {
                ProblemReport::new(
                    Arc::clone(&handles.backend),
                    handles.integrations.builtins.clone(),
                    handles.rt_handle.clone(),
                )
            }),
            cx.new(|cx| BotSenderChoice::new(PlatformId::Twitch, None, cx)),
        )
    }

    fn open_scripted_detail(
        cx: &mut TestAppContext,
        registered: Option<BuiltinObject>,
    ) -> OpenedShell<'_> {
        crate::test_support::install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = crate::test_support::worker_runtime();
        let handles = Arc::new(rt.block_on(crate::test_support::booted_runtime_handles()));
        if let Some(object) = registered {
            handles.integrations.builtins.install(object);
        }
        let vcx = cx.add_empty_window();
        let shell_handles = Arc::clone(&handles);
        let shell = vcx.update(|window, cx| {
            let status = cx.new(|_| RuntimeStatus::new());
            let topics = topics(&shell_handles, cx);
            cx.new(|cx| {
                AppShell::new(
                    status,
                    topics,
                    shell_handles,
                    Screen::BuiltinDetail(scripted()),
                    window,
                    cx,
                )
            })
        });
        outlive_the_test_scheduler(rt);
        OpenedShell {
            shell,
            handles,
            vcx,
        }
    }

    mod registered_detail {
        use super::*;

        #[gpui::test]
        fn retired_client_rebuilds_the_shown_screen(cx: &mut TestAppContext) {
            if !forge_host::test_support::runs_here_in_isolation(
                "app::shell::detail_screens::tests::registered_detail::retired_client_rebuilds_the_shown_screen",
            ) {
                return;
            }
            let mut opened = open_scripted_detail(cx, Some(unavailable_builtin(&scripted())));
            opened.vcx.run_until_parked();
            let before = opened.shown();

            opened.change_registry(|registry| registry.remove(&scripted()));

            assert_ne!(opened.shown(), before);
        }
    }

    mod unavailable_detail {
        use super::*;

        #[gpui::test]
        fn ignores_a_client_registered_after_it_opened(cx: &mut TestAppContext) {
            if !forge_host::test_support::runs_here_in_isolation(
                "app::shell::detail_screens::tests::unavailable_detail::ignores_a_client_registered_after_it_opened",
            ) {
                return;
            }
            let mut opened = open_scripted_detail(cx, None);
            let before = opened.shown();

            opened.change_registry(|registry| registry.install(unavailable_builtin(&scripted())));

            assert_eq!(opened.shown(), before);
        }
    }
}
