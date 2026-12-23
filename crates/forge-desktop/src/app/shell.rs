use std::collections::HashMap;
use std::mem::Discriminant;
use std::sync::Arc;

mod detail_screens;
mod handle_groups;
mod routes;

use forge_components::{
    FocusNextField, FocusPreviousField, Toasts, client_corners, reveal_focus_after_tab, toast_layer,
};
use forge_events::EventPublisher;
use forge_types::IntegrationId;
use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Window, div, prelude::*,
};

use crate::ui_base::navigable_list::forward_root_focus_to_list;

use crate::app::chrome::Chrome;
use crate::app::first_run;
use crate::app::navigation_guard::{
    LeaveDialogHandlers, LeaveTarget, NavigationGuard, leave_dialog,
};
use crate::app::runtime_handles::RuntimeHandles;
use crate::app::runtime_status::RuntimeStatus;
use crate::app::topics::Topics;
use crate::audience::home_stats_refresh::refresh_dashboard_stats;
use crate::automation::hotkeys_screen::HotkeysScreenView;
use crate::automation::midi_screen::MidiScreenView;
use crate::automation::scheduled_runs_section::ScheduledRunsView;
use crate::data_flows::restore_close::{RestoreClose, RestoreCloseEvent, RestoreRoute};
use crate::data_flows::schedule_key_renewal::schedule_key_renewal_view;
use crate::data_flows::transfer_flows::{TransferFlows, TransferImported, TransferRoute};
use crate::data_flows::update_flow::{CloseDecision, UpdateFlowEvent};
use crate::integration_presence::integration_disabled::{DisabledLaunch, IntegrationDisabledView};
use crate::integration_presence::integration_failed::{IntegrationFailedView, LiveDetailRequested};
use crate::integration_presence::integration_lifecycle::IntegrationLifecycle;
use crate::integration_presence::integration_switch::IntegrationSwitch;
use crate::integration_presence::unavailable_builtin::unavailable_builtin;
use crate::integrations::detail_route::{DetailRoute, is_detail_of};
use crate::integrations::discord_screen::DiscordScreenView;
use crate::integrations::integration_detail::{
    DetailServices, IntegrationDetail, IntegrationSignedOut,
};
use crate::integrations::integrations_hub::HubLaunch;
use crate::integrations::obs_connect::ObsConnectView;
use crate::integrations::obs_credentials_form::ObsConnected;
use crate::integrations::vtube_connect::VTubeConnectView;
use crate::integrations::vtube_connect_form::VTubeConnected;
use crate::shared::unsaved_work::{UnsavedWork, UnsavedWorkHandle};
use crate::ui_base::actions::{
    FocusContent, GoActions, GoChat, GoHome, GoSettings, GoTriggers, GoTwitch, NewAction, Quit,
    ResetZoom, RunFocused, SHELL_CONTEXT, SaveFocused, ToggleEventFeed, ToggleLiveChat, ZoomIn,
    ZoomOut,
};
use crate::ui_base::navigation::{NavRequested, Navigator, Screen};
use crate::ui_base::screen_shortcuts::{
    ScreenShortcuts, ScreenShortcutsHandle, ToggleReturn, toggle_destination,
};
use crate::ui_base::transfer_port::{TransferPort, TransferRequest};
use crate::ui_base::zoom_control::{ZoomStep, step_interface_zoom, zoom_indicator_view};
use forge_components::{ActivePresentation, Presentation};
use forge_host::integrations::SeededClient;
use forge_hotkey::HotkeyReconciler;
use forge_integration_lifecycle::{LifecycleState, LifecycleStates};

fn settled_kinds(states: &LifecycleStates) -> HashMap<IntegrationId, Discriminant<LifecycleState>> {
    states
        .iter()
        .filter(|(_, state)| state.is_settled())
        .map(|(id, state)| (id.clone(), std::mem::discriminant(state)))
        .collect()
}

struct Router {
    screen: Screen,
    content: AnyView,
    guard: NavigationGuard,
    shortcuts: Option<ScreenShortcutsHandle>,
    toggle_return: Option<ToggleReturn>,
}

struct RoutedContent {
    view: AnyView,
    work: Option<UnsavedWorkHandle>,
    shortcuts: Option<ScreenShortcutsHandle>,
}

impl From<AnyView> for RoutedContent {
    fn from(view: AnyView) -> Self {
        Self {
            view,
            work: None,
            shortcuts: None,
        }
    }
}

impl RoutedContent {
    fn with_shortcuts<V: ScreenShortcuts>(mut self, view: &Entity<V>) -> Self {
        self.shortcuts = Some(ScreenShortcutsHandle::new(view.clone()));
        self
    }
}

impl<V: Render> From<Entity<V>> for RoutedContent {
    fn from(view: Entity<V>) -> Self {
        AnyView::from(view).into()
    }
}

pub(crate) struct AppShell {
    router: Router,
    chrome: Chrome,
    focus: FocusHandle,
    topics: Topics,
    handles: Arc<RuntimeHandles>,
}

impl AppShell {
    pub(crate) fn new(
        status: Entity<RuntimeStatus>,
        topics: Topics,
        handles: Arc<RuntimeHandles>,
        initial_screen: Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::install_transfer_route(&topics, &handles, cx);
        let screen = initial_screen;
        let RoutedContent {
            view: content,
            work,
            shortcuts,
        } = Self::content_for(&screen, &topics, &handles, cx);
        let mut guard = NavigationGuard::new(window.window_handle());
        guard.watch(work);
        let focus = cx.focus_handle();
        let chrome = Chrome::new(
            status,
            topics.platforms.clone(),
            topics.event_loss.clone(),
            topics.awake.clone(),
            topics.integration_lifecycle.clone(),
            screen.clone(),
            cx,
        );

        Self::follow_nav(&chrome.sidebar, cx);

        cx.observe_global::<Presentation>(|_, cx| cx.notify())
            .detach();

        cx.observe_global::<Toasts>(|_, cx| cx.notify()).detach();

        cx.subscribe(
            &topics.update_flow,
            |this, _flow, event: &UpdateFlowEvent, cx| match event {
                UpdateFlowEvent::RestartRequested => this.request_close(cx),
                UpdateFlowEvent::CloseApproved => this.router.guard.close_window(cx),
            },
        )
        .detach();

        Self::install_restore_route(&topics, &handles, cx);

        Self::spawn_lifecycle_bridge(&handles, topics.integration_lifecycle.clone(), cx);

        window.focus(&focus, cx);
        cx.on_focus_lost(window, Self::restore_focus).detach();
        forward_root_focus_to_list(&focus, window, cx).detach();

        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            shell
                .update(cx, |shell, cx| shell.allow_window_close(cx))
                .unwrap_or(true)
        });

        Self {
            router: Router {
                screen,
                content,
                guard,
                shortcuts,
                toggle_return: None,
            },
            chrome,
            focus,
            topics,
            handles,
        }
    }

    fn install_transfer_route(
        topics: &Topics,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) {
        let transfers = cx.new(|cx| {
            TransferFlows::new(
                handle_groups::pack_services(handles),
                crate::ui_base::app_paths::app_paths().data_dir(),
                cx,
            )
            .with_setup_live(handle_groups::setup_live_handles(handles), cx)
            .with_shared_exclusivity(
                handles.core.transfer_exclusivity.clone(),
                handles.core.scheduled_backups.clone(),
            )
            .watching_scheduled(cx)
        });
        let home_stats = topics.home_stats.clone();
        let backend = Arc::clone(&handles.backend);
        let triggers = Arc::clone(&handles.automation.trigger_registry);
        let rt_handle = handles.rt_handle.clone();
        cx.subscribe(&transfers, move |_, _, _: &TransferImported, cx| {
            let stats = home_stats.clone();
            let backend = Arc::clone(&backend);
            let triggers = Arc::clone(&triggers);
            let rt_handle = rt_handle.clone();
            cx.spawn(async move |_, cx| {
                refresh_dashboard_stats(stats, backend, triggers, rt_handle, cx).await;
            })
            .detach();
        })
        .detach();
        cx.set_global(TransferRoute(transfers));
    }

    fn transfer_port(cx: &mut Context<Self>) -> Option<TransferPort> {
        TransferFlows::route(cx).map(|transfers| TransferFlows::port(&transfers, cx))
    }

    fn follow_transfer_requests<V: EventEmitter<TransferRequest>>(
        view: &Entity<V>,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe(view, |_, _view, request: &TransferRequest, cx| {
            if let Some(transfers) = TransferFlows::route(cx) {
                transfers.update(cx, |transfers, cx| transfers.request(request, cx));
            }
        })
        .detach();
    }

    fn install_restore_route(
        topics: &Topics,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) {
        let restore_close = cx.new(|_| {
            RestoreClose::new(
                topics.update_flow.clone(),
                crate::ui_base::app_paths::app_paths().data_dir(),
                handles.rt_handle.clone(),
            )
            .with_scheduled_backups(handles.core.scheduled_backups.clone())
        });
        cx.subscribe(
            &restore_close,
            |this, _close, event: &RestoreCloseEvent, cx| match event {
                RestoreCloseEvent::CloseRequested => this.request_close(cx),
            },
        )
        .detach();
        cx.set_global(RestoreRoute(restore_close));
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = window
            .focus_lost_restore_target(cx)
            .unwrap_or_else(|| self.focus.clone());
        let lost = window.focused(cx);
        cx.defer_in(window, move |_, window, cx| {
            if window.focused(cx) == lost {
                window.focus(&target, cx);
            }
        });
    }

    fn content_for(
        screen: &Screen,
        topics: &Topics,
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> RoutedContent {
        match screen {
            Screen::Home => Self::home_route(topics, handles, cx),
            Screen::Chat => Self::chat_route(topics, handles, cx),
            Screen::EventFeed => Self::event_feed_route(topics, handles, cx),
            Screen::Globals => Self::globals_route(topics, handles, cx),
            Screen::Welcome => Self::welcome_route(topics, handles, cx),
            Screen::Integrations(focus) => Self::integrations_route(*focus, topics, handles, cx),
            Screen::BuiltinDetail(id) => match Self::detail_route(id, topics, cx) {
                DetailRoute::Disabled => Self::disabled_screen(id, topics, handles, cx).into(),
                DetailRoute::Failed => Self::failed_screen(id, topics, handles, cx).into(),
                DetailRoute::Live => Self::builtin_detail_screen(id, topics, handles, cx).into(),
            },
            Screen::Settings(preselect) => Self::settings_route(*preselect, topics, handles, cx),
            Screen::Queues => Self::queues_route(topics, handles, cx),
            Screen::Soundboard => Self::soundboard_route(topics, handles, cx),
            Screen::Tts(preselect) => Self::tts_route(*preselect, topics, handles, cx),
            Screen::Overlays => Self::overlays_route(handles, cx),
            Screen::Server => Self::server_route(handles, cx),
            Screen::Actions(preselect) => Self::actions_route(*preselect, topics, handles, cx),
            Screen::Triggers(preselect) => Self::triggers_route(*preselect, topics, handles, cx),
            Screen::Scripts => Self::scripts_route(handles, cx),
        }
    }

    fn follow_live_detail<V: EventEmitter<LiveDetailRequested>>(
        view: &Entity<V>,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe(view, |this, _view, event: &LiveDetailRequested, cx| {
            this.navigate(Screen::BuiltinDetail(event.0.clone()), cx);
            this.show_detail_despite_failure(&event.0, cx);
        })
        .detach();
    }

    fn follow_nav<V: EventEmitter<NavRequested>>(view: &Entity<V>, cx: &mut Context<Self>) {
        cx.subscribe(view, |this, _view, event: &NavRequested, cx| {
            this.navigate(event.0.clone(), cx);
        })
        .detach();
    }

    fn routed<V: Render + EventEmitter<NavRequested>>(
        view: Entity<V>,
        cx: &mut Context<Self>,
    ) -> AnyView {
        Self::follow_nav(&view, cx);
        view.into()
    }

    fn guarded<V: Render + EventEmitter<NavRequested> + UnsavedWork>(
        view: Entity<V>,
        cx: &mut Context<Self>,
    ) -> RoutedContent {
        cx.observe(&view, |this, _view, cx| this.settle_pending_leave(cx))
            .detach();
        let work = UnsavedWorkHandle::new(view.clone());
        RoutedContent {
            view: Self::routed(view, cx),
            work: Some(work),
            shortcuts: None,
        }
    }

    fn scheduled_runs_section(
        handles: &Arc<RuntimeHandles>,
        cx: &mut Context<Self>,
    ) -> Entity<ScheduledRunsView> {
        let repo = handles.backend.scheduled_run_repo();
        let changes = handles.backend.scheduled_run_revision().subscribe();
        let catalog_changes = handles.backend.catalog_revision().subscribe();
        let action_repo = handles.backend.action_repo();
        let runs = handles.automation.scheduled_runs.clone();
        let rt_handle = handles.rt_handle.clone();
        cx.new(|cx| {
            ScheduledRunsView::new(
                repo,
                changes,
                catalog_changes,
                action_repo,
                runs,
                rt_handle,
                cx,
            )
        })
    }

    fn integration_switch(topics: &Topics, handles: &Arc<RuntimeHandles>) -> IntegrationSwitch {
        IntegrationSwitch::new(
            topics.integration_lifecycle.clone(),
            handles.integrations.supervisor.clone(),
        )
    }

    fn hub_launch(handles: &Arc<RuntimeHandles>) -> HubLaunch {
        HubLaunch {
            supervisor: handles.integrations.supervisor.clone(),
            builtins: handles.integrations.builtins.clone(),
            backend: Arc::clone(&handles.backend),
            sub_actions: Arc::clone(&handles.automation.sub_action_registry),
            triggers: Arc::clone(&handles.automation.trigger_registry),
            rt_handle: handles.rt_handle.clone(),
            obs_install_seed: handles.integrations.obs_install_seed.clone(),
            vtube_install_seed: handles.integrations.vtube_install_seed.clone(),
        }
    }

    fn detail_route(id: &IntegrationId, topics: &Topics, cx: &Context<Self>) -> DetailRoute {
        DetailRoute::resolve(topics.integration_lifecycle.read(cx), id)
    }

    fn enable_integration(&self, id: &IntegrationId) {
        if let Some(slot) = self.handles.integrations.supervisor.slot(id) {
            slot.request_enable();
        }
    }

    fn spawn_lifecycle_bridge(
        handles: &Arc<RuntimeHandles>,
        topic: Entity<IntegrationLifecycle>,
        cx: &mut Context<Self>,
    ) {
        let mut lifecycle = handles.integrations.supervisor.watch();
        let mut settled = settled_kinds(&lifecycle.current());
        cx.spawn(async move |this, cx| {
            while let Some(states) = lifecycle.changed().await {
                topic.update(cx, |topic, cx| {
                    if topic.replace(states.clone()) {
                        cx.notify();
                    }
                });
                let next = settled_kinds(&states);
                let changed: Vec<IntegrationId> = next
                    .iter()
                    .filter(|(id, kind)| settled.get(*id) != Some(*kind))
                    .map(|(id, _)| id.clone())
                    .collect();
                settled.extend(next);
                if changed.is_empty() {
                    continue;
                }
                if this
                    .update(cx, |shell, cx| shell.on_lifecycle_settled(&changed, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_lifecycle_settled(&mut self, changed: &[IntegrationId], cx: &mut Context<Self>) {
        if let Screen::BuiltinDetail(id) = &self.router.screen
            && changed.contains(id)
        {
            self.rebuild_current(cx);
        }
    }

    fn show_detail_despite_failure(&mut self, id: &IntegrationId, cx: &mut Context<Self>) {
        if !is_detail_of(&self.router.screen, id) {
            return;
        }
        let content = Self::builtin_detail_screen(id, &self.topics, &self.handles, cx);
        self.show(content.into());
        cx.notify();
    }

    fn rebuild_current(&mut self, cx: &mut Context<Self>) {
        let screen = self.router.screen.clone();
        let content = Self::content_for(&screen, &self.topics, &self.handles, cx);
        self.show(content);
        cx.notify();
    }

    fn show(&mut self, content: RoutedContent) {
        self.router.content = content.view;
        self.router.guard.watch(content.work);
        self.router.shortcuts = content.shortcuts;
    }

    pub(crate) fn navigator(shell: &Entity<Self>) -> Navigator {
        let shell = shell.downgrade();
        Navigator::new(move |screen, cx| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the shell may close before the request arrives"
            )]
            let _ = shell.update(cx, |shell, cx| shell.navigate(screen, cx));
        })
    }

    pub(crate) fn route_quit(shell: &Entity<Self>, cx: &mut App) {
        let shell = shell.downgrade();
        cx.on_action(move |_: &Quit, cx| {
            if shell
                .update(cx, |shell, cx| shell.request_close(cx))
                .is_err()
            {
                cx.quit();
            }
        });
    }

    fn navigate(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if self.router.screen == screen {
            return;
        }
        if self.router.guard.blocks(cx) {
            self.router.guard.ask(LeaveTarget::Screen(screen));
            cx.notify();
            return;
        }
        self.enter(screen, cx);
    }

    fn allow_window_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.router.guard.blocks(cx) {
            return self.update_close_decision(cx) == CloseDecision::Proceed;
        }
        self.router.guard.ask(LeaveTarget::CloseWindow);
        cx.notify();
        false
    }

    fn request_close(&mut self, cx: &mut Context<Self>) {
        if self.router.guard.blocks(cx) {
            self.router.guard.ask(LeaveTarget::CloseWindow);
            cx.notify();
            return;
        }
        self.close_window_now(cx);
    }

    fn close_window_now(&mut self, cx: &mut Context<Self>) {
        if self.update_close_decision(cx) == CloseDecision::Proceed {
            self.router.guard.close_window(cx);
        }
    }

    fn update_close_decision(&mut self, cx: &mut Context<Self>) -> CloseDecision {
        let decision = self
            .topics
            .update_flow
            .update(cx, |flow, cx| flow.close_decision(cx));
        if decision == CloseDecision::Hold
            && let Some(restore_close) = RestoreClose::route(cx)
        {
            restore_close.update(cx, |close, cx| close.yield_to_update(cx));
        }
        decision
    }

    fn leave_to(&mut self, target: LeaveTarget, cx: &mut Context<Self>) {
        match target {
            LeaveTarget::Screen(screen) => self.enter(screen, cx),
            LeaveTarget::ToggledScreen(recorded) => {
                self.enter(recorded.toggled.clone(), cx);
                self.router.toggle_return = Some(recorded);
            }
            LeaveTarget::CloseWindow => self.close_window_now(cx),
        }
    }

    fn cancel_leave(&mut self, cx: &mut Context<Self>) {
        self.router.guard.cancel();
        self.topics
            .update_flow
            .update(cx, |flow, cx| flow.abort_restart(cx));
        if let Some(restore_close) = RestoreClose::route(cx) {
            restore_close.update(cx, |close, cx| close.abort(cx));
        }
        cx.notify();
    }

    fn discard_and_leave(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.router.guard.discard(cx) {
            self.leave_to(target, cx);
        }
        cx.notify();
    }

    fn save_and_leave(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.router.guard.save(cx) {
            self.leave_to(target, cx);
        }
        cx.notify();
    }

    fn settle_pending_leave(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.router.guard.settle(cx) {
            self.leave_to(target, cx);
            cx.notify();
        }
    }

    fn enter(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if self.router.screen == Screen::Welcome {
            first_run::spawn_record_completed(
                self.handles.backend.settings_repo(),
                &self.handles.rt_handle,
            );
        }
        let content = Self::content_for(&screen, &self.topics, &self.handles, cx);
        self.show(content);
        self.chrome.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_current(screen.clone());
            cx.notify();
        });
        self.router.screen = screen;
        self.router.toggle_return = None;
        cx.notify();
    }

    fn go_home(&mut self, _: &GoHome, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Screen::Home, cx);
    }

    fn go_chat(&mut self, _: &GoChat, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Screen::Chat, cx);
    }

    fn go_actions(&mut self, _: &GoActions, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Screen::Actions(None), cx);
    }

    fn go_triggers(&mut self, _: &GoTriggers, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Screen::Triggers(None), cx);
    }

    fn go_twitch(&mut self, _: &GoTwitch, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(
            Screen::BuiltinDetail(forge_platform_twitch::TWITCH_INTEGRATION.id),
            cx,
        );
    }

    fn go_settings(&mut self, _: &GoSettings, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Screen::Settings(None), cx);
    }

    fn screen_shortcuts(&self) -> Option<ScreenShortcutsHandle> {
        if self.router.guard.is_asking() {
            return None;
        }
        self.router.shortcuts.clone()
    }

    fn save_focused(&mut self, _: &SaveFocused, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(shortcuts) = self.screen_shortcuts() {
            shortcuts.save(cx);
        }
    }

    fn run_focused(&mut self, _: &RunFocused, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(shortcuts) = self.screen_shortcuts() {
            shortcuts.run(cx);
        }
    }

    fn new_action(&mut self, _: &NewAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.router.guard.is_asking() {
            return;
        }
        if !matches!(self.router.screen, Screen::Actions(_)) {
            self.navigate(Screen::Actions(None), cx);
        }
        if !matches!(self.router.screen, Screen::Actions(_)) {
            return;
        }
        if let Some(shortcuts) = self.router.shortcuts.clone() {
            shortcuts.new_action(window, cx);
        }
    }

    fn toggle_live_chat(&mut self, _: &ToggleLiveChat, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_screen(Screen::Chat, cx);
    }

    fn toggle_event_feed(&mut self, _: &ToggleEventFeed, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_screen(Screen::EventFeed, cx);
    }

    fn toggle_screen(&mut self, target: Screen, cx: &mut Context<Self>) {
        if self.router.guard.is_asking() {
            return;
        }
        let from = self.router.screen.clone();
        let Some(destination) =
            toggle_destination(&from, &target, self.router.toggle_return.as_ref())
        else {
            return;
        };
        self.navigate(destination.clone(), cx);
        if destination != target {
            return;
        }
        let recorded = ToggleReturn {
            toggled: target.clone(),
            back_to: from,
        };
        if self.router.screen == target {
            self.router.toggle_return = Some(recorded);
        } else if self.router.guard.is_asking() {
            self.router.guard.ask(LeaveTarget::ToggledScreen(recorded));
        }
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        step_interface_zoom(ZoomStep::In, cx);
    }

    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        step_interface_zoom(ZoomStep::Out, cx);
    }

    fn reset_zoom(&mut self, _: &ResetZoom, _: &mut Window, cx: &mut Context<Self>) {
        step_interface_zoom(ZoomStep::Reset, cx);
    }

    fn focus_content(&mut self, _: &FocusContent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn focus_next_stop(&mut self, _: &FocusNextField, window: &mut Window, cx: &mut Context<Self>) {
        let before = window.focused(cx);
        window.focus_next(cx);
        if window.focused(cx) == before {
            window.focus(&self.focus, cx);
        }
    }

    fn focus_previous_stop(
        &mut self,
        _: &FocusPreviousField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus_prev(cx);
    }

    fn leave_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.router.guard.is_asking() {
            return None;
        }
        let palette = cx.palette();
        let weak = cx.entity().downgrade();
        Some(leave_dialog(
            self.router.guard.work_name(cx),
            &palette,
            LeaveDialogHandlers {
                cancel: cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_leave(cx)),
                save: cx.listener(|this, _: &ClickEvent, _, cx| this.save_and_leave(cx)),
                discard: cx.listener(|this, _: &ClickEvent, _, cx| this.discard_and_leave(cx)),
                dismiss: move |_window: &mut Window, cx: &mut App| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel_leave(cx));
                },
            },
        ))
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let corners = client_corners(window);

        let welcome = self.router.screen == Screen::Welcome;
        let body = div()
            .w_full()
            .flex_1()
            .flex()
            .flex_row()
            .overflow_hidden()
            .when(!welcome, |body| body.child(self.chrome.sidebar.clone()))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .child(self.router.content.clone()),
            );

        let root = reveal_focus_after_tab(div())
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::go_home))
            .on_action(cx.listener(Self::go_chat))
            .on_action(cx.listener(Self::go_actions))
            .on_action(cx.listener(Self::go_triggers))
            .on_action(cx.listener(Self::go_twitch))
            .on_action(cx.listener(Self::go_settings))
            .on_action(cx.listener(Self::save_focused))
            .on_action(cx.listener(Self::run_focused))
            .on_action(cx.listener(Self::new_action))
            .on_action(cx.listener(Self::toggle_live_chat))
            .on_action(cx.listener(Self::toggle_event_feed))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(cx.listener(Self::focus_content))
            .on_action(cx.listener(Self::focus_next_stop))
            .on_action(cx.listener(Self::focus_previous_stop))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(palette.base)
            .rounded_tl(corners.top_left)
            .rounded_tr(corners.top_right)
            .rounded_bl(corners.bottom_left)
            .rounded_br(corners.bottom_right)
            .child(self.chrome.titlebar.clone())
            .child(body)
            .when(!welcome, |root| root.child(self.chrome.footer.clone()));

        root.child(self.topics.problem_report.clone())
            .children(self.leave_confirm(cx))
            .children(schedule_key_renewal_view(cx))
            .children(toast_layer(&cx.palette(), cx))
            .children(zoom_indicator_view(cx))
    }
}
