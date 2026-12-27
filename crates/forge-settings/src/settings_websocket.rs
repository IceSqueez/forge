use forge_components::design_rems;
use std::future::Future;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, DISABLED_OPACITY, Density, FONT_SM, FONT_XS, ForgePalette, Icon,
    InputEvent, SaveState, Spacing, TextArea, TextInput, TypeToConfirm, error_row_with_retry,
    ghost_button_with_icon, grow_cell, save_indicator, setting_row, setting_rows, setting_sections,
    spacing, toggle, tr,
};
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_server::{DEFAULT_PORT, ServerHandle, ServerSettings};
use forge_storage::{DataProvider, SettingsRepo};
use forge_types::Secret;
use gpui::{
    ClickEvent, Context, Entity, Rems, SharedString, Subscription, Task, Window, div, prelude::*,
    px,
};

use crate::settings_pane_header::SettingsPaneHeader;
use forge_server_console::restart_ignoring_disabled;
use forge_server_console::server_failure;
use forge_ui_base::RepoFailure;
use forge_ui_base::SettingsSection;

mod bind;
mod origins;
mod overlay_folder;
mod tokens;

pub(crate) use origins::host_is_valid;

const ORIGINS_AREA_HEIGHT: Rems = design_rems(72.0);
const PORT_COLUMN_MIN_W: Rems = design_rems(140.0);
const TOKEN_COLUMN_MIN_W: Rems = design_rems(230.0);

enum TokenRegenerateNote {
    Clean,
    RewriteFailed(String),
    RestoreFailed(String),
}

#[derive(Debug)]
enum AfterSave {
    Nothing,
    ReloadServer,
    ApplyEnabled(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindChoice {
    Localhost,
    Lan,
}

struct WebSocketSnapshot {
    enabled: bool,
    lan_bind_enabled: bool,
    port: u16,
    require_ws_token: bool,
    require_overlay_token: bool,
    cors_any_origin: bool,
    overlay_root: Option<String>,
    additional_origins: Vec<String>,
    additional_origins_unreadable: bool,
}

pub(crate) struct SettingsWebSocketView {
    backend: Arc<dyn DataProvider>,
    rt_handle: tokio::runtime::Handle,
    server: Option<ServerHandle>,
    overlays: OverlayServiceHandle,
    overlay_samples: Arc<dyn OverlaySampleSource>,

    enable_server: bool,
    bind_choice: BindChoice,
    port: u16,
    require_ws_token: bool,
    require_overlay_token: bool,
    cors_any_origin: bool,
    overlay_root: Option<String>,
    additional_origins: Vec<String>,
    additional_origins_unreadable: bool,

    bearer_token: Secret,
    token_revealed: bool,
    overlay_token: Option<Secret>,
    overlay_token_regenerating: bool,
    overlay_token_confirm_open: bool,

    loading: bool,
    load_failure: Option<SharedString>,
    save_state: SaveState,
    restarting: bool,
    restart_queued: bool,
    running: bool,
    origins_error: Option<SharedString>,

    port_input: Entity<TextInput>,
    origins_input: Entity<TextArea>,
    origins_blur: Option<Subscription>,
    regenerate_pending: bool,
    default_overlay_root: String,
    lan_modal: Option<Entity<TypeToConfirm>>,
    lan_sub: Option<Subscription>,
    _subs: Vec<Subscription>,
    _run_state_bridge: Option<Task<()>>,
}

impl SettingsWebSocketView {
    pub(crate) fn new(
        backend: Arc<dyn DataProvider>,
        rt_handle: tokio::runtime::Handle,
        server: Option<ServerHandle>,
        overlays: OverlayServiceHandle,
        overlay_samples: Arc<dyn OverlaySampleSource>,
        cx: &mut Context<Self>,
    ) -> Self {
        let port_input =
            cx.new(|cx| TextInput::new(DEFAULT_PORT.to_string(), cx).with_font_size(FONT_SM));

        let origins_input = cx.new(|cx| {
            TextArea::new(tr!("settings_ws_origins_placeholder"), cx)
                .with_font_size(FONT_XS)
                .with_height(ORIGINS_AREA_HEIGHT)
                .mono()
        });

        let mut subs = Vec::new();
        subs.push(
            cx.subscribe(&port_input, |this, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Submitted(_) | InputEvent::Blurred(_)) {
                    this.commit_port(cx);
                }
            }),
        );
        subs.push(
            cx.subscribe(&origins_input, |this, _input, event: &InputEvent, cx| {
                if let InputEvent::Changed(_) = event {
                    this.clear_origins_error(cx);
                }
            }),
        );
        subs.push(cx.on_release(|this, cx| this.persist_origins_on_release(cx)));

        subs.push(forge_server_console::follow_link_token(
            server.as_ref(),
            &rt_handle,
            |this: &mut Self, token| this.overlay_token = token,
            cx,
        ));
        let overlay_token = forge_server_console::current_link_token(cx);

        let running = server
            .as_ref()
            .is_some_and(|handle| handle.run_state().is_running());
        let mut view = Self {
            backend,
            rt_handle,
            server,
            overlays,
            overlay_samples,
            enable_server: true,
            bind_choice: BindChoice::Localhost,
            port: DEFAULT_PORT,
            require_ws_token: true,
            require_overlay_token: forge_storage::SERVER_HTTP_OVERLAY_REQUIRE_TOKEN_DEFAULT,
            cors_any_origin: true,
            overlay_root: None,
            additional_origins: Vec::new(),
            additional_origins_unreadable: false,
            bearer_token: Secret::new(""),
            token_revealed: false,
            overlay_token,
            overlay_token_regenerating: false,
            overlay_token_confirm_open: false,
            loading: false,
            load_failure: None,
            save_state: SaveState::default(),
            restarting: false,
            restart_queued: false,
            running,
            origins_error: None,
            port_input,
            origins_input,
            origins_blur: None,
            regenerate_pending: false,
            default_overlay_root: forge_ui_base::app_paths()
                .overlays_dir()
                .display()
                .to_string(),
            lan_modal: None,
            lan_sub: None,
            _subs: subs,
            _run_state_bridge: None,
        };
        forge_ui_base::attach_to_window(Self::attach_origins_blur, cx);
        view.load(cx);
        view.fetch_token(cx);
        view.start_run_state_bridge(cx);
        view
    }

    fn start_run_state_bridge(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.server.as_ref() else {
            return;
        };
        let mut run_state = handle.run_state();
        self._run_state_bridge = Some(cx.spawn(async move |this, cx| {
            loop {
                let running = run_state.latest();
                if this
                    .update(cx, |this, cx| this.apply_run_state(running, cx))
                    .is_err()
                    || run_state.changed().await.is_none()
                {
                    break;
                }
            }
        }));
    }

    fn apply_run_state(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running == running {
            return;
        }
        self.running = running;
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.load_failure = None;
        self.save_state = SaveState::Saved;
        let repo = self.backend.settings_repo();
        forge_ui_base::run_async(
            &self.rt_handle,
            load_websocket_settings(repo),
            |this, result, cx| this.apply_loaded(result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_loaded(
        &mut self,
        result: Result<WebSocketSnapshot, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        match result {
            Ok(snap) => {
                self.enable_server = snap.enabled;
                self.bind_choice = if snap.lan_bind_enabled {
                    BindChoice::Lan
                } else {
                    BindChoice::Localhost
                };
                self.port = snap.port;
                self.port_input
                    .update(cx, |i, cx| i.set_content(snap.port.to_string(), cx));
                self.require_ws_token = snap.require_ws_token;
                self.require_overlay_token = snap.require_overlay_token;
                self.cors_any_origin = snap.cors_any_origin;
                self.overlay_root = snap.overlay_root.filter(|s| !s.is_empty());
                self.additional_origins = snap.additional_origins;
                self.additional_origins_unreadable = snap.additional_origins_unreadable;
                let joined = self.additional_origins.join("\n");
                self.origins_input
                    .update(cx, |i, cx| i.set_content(joined, cx));
                self.origins_error = None;
                self.save_state = SaveState::Saved;
            }
            Err(message) => {
                tracing::warn!(error = %message, "failed to load websocket settings");
                self.load_failure = Some(message.text().into());
            }
        }
        cx.notify();
    }

    fn fetch_token(&self, cx: &mut Context<Self>) {
        let credentials = self.backend.credentials_repo();
        let server = self.server.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            forge_server_console::current_bearer_token(server, credentials),
            |this, result: Result<Option<Secret>, RepoFailure>, cx| match result {
                Ok(Some(token)) => {
                    this.bearer_token = token;
                    cx.notify();
                }
                Ok(None) => {}
                Err(reason) => forge_server_console::token_load_failed(&reason.text(), cx),
            },
            cx,
        );
    }

    fn persist_field<T: Send + 'static>(
        &mut self,
        prev: T,
        restore: impl FnOnce(&mut Self, T, &mut Context<Self>) + Send + 'static,
        after_save: AfterSave,
        fut: impl Future<Output = Result<(), RepoFailure>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.save_state = SaveState::Saving;
        forge_ui_base::run_async(
            &self.rt_handle,
            fut,
            move |this, result: Result<(), RepoFailure>, cx| {
                if result.is_err() {
                    restore(this, prev, cx);
                }
                this.apply_persist_outcome(result, after_save, cx);
            },
            cx,
        );
        cx.notify();
    }

    fn apply_persist_outcome(
        &mut self,
        result: Result<(), RepoFailure>,
        after_save: AfterSave,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.save_state = SaveState::Saved;
                match after_save {
                    AfterSave::Nothing => {}
                    AfterSave::ReloadServer => self.reload_running_server(cx),
                    AfterSave::ApplyEnabled(enabled) => self.apply_enabled(enabled, cx),
                }
            }
            Err(message) => {
                tracing::warn!(error = %message, "failed to save websocket settings");
                self.save_state = SaveState::Error(message.text().into());
            }
        }
        cx.notify();
    }

    fn reload_running_server(&mut self, cx: &mut Context<Self>) {
        if !self.running && !self.restarting {
            return;
        }
        self.restart_server(cx);
    }

    fn toggle_enable(&mut self, cx: &mut Context<Self>) {
        if !self.settings_loaded() {
            return;
        }
        let prev = self.enable_server;
        let value = !prev;
        self.enable_server = value;
        let repo = self.backend.settings_repo();
        self.persist_field(
            prev,
            |this, prev, _| this.enable_server = prev,
            AfterSave::ApplyEnabled(value),
            async move {
                ServerSettings::save_enabled(repo.as_ref(), value)
                    .await
                    .map_err(RepoFailure::from)
            },
            cx,
        );
    }

    fn apply_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(handle) = self.server.clone() else {
            return;
        };
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                if enabled {
                    restart_ignoring_disabled(&handle).await
                } else {
                    handle.stop().await.map_err(server_failure)
                }
            },
            |this, result: Result<(), RepoFailure>, cx| {
                if let Err(message) = result {
                    tracing::warn!(error = %message, "saved server state could not be applied");
                    this.save_state = SaveState::Error(message.text().into());
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn restart_server(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.server.clone() else {
            return;
        };
        if self.restarting {
            self.restart_queued = true;
            return;
        }
        self.restarting = true;
        self.restart_queued = false;
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { restart_ignoring_disabled(&handle).await },
            |this, result: Result<(), RepoFailure>, cx| this.finish_restart(result, cx),
            cx,
        );
        cx.notify();
    }

    fn finish_restart(&mut self, result: Result<(), RepoFailure>, cx: &mut Context<Self>) {
        self.restarting = false;
        if let Err(message) = result {
            tracing::warn!(error = %message, "failed to restart websocket server");
            self.save_state = SaveState::Error(message.text().into());
        }
        cx.notify();
        if std::mem::take(&mut self.restart_queued) {
            self.restart_server(cx);
        }
    }

    fn restart_disabled(&self) -> bool {
        self.restarting || self.loading || self.server.is_none() || !self.enable_server
    }

    fn restart_button(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let label = if self.restarting {
            tr!("server_btn_restarting")
        } else {
            tr!("server_btn_restart")
        };
        ghost_button_with_icon(Icon::Refresh, label, palette)
            .disabled(self.restart_disabled())
            .busy(self.restarting)
            .on_click(
                "settings-ws-restart",
                cx.listener(|this, _: &ClickEvent, _, cx| this.restart_server(cx)),
            )
    }

    fn lifecycle_controls(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(spacing(Spacing::Xs, density));

        if self.restarting {
            row = row.child(
                div()
                    .flex_none()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.warning)
                    .child(tr!("server_btn_restarting")),
            );
        } else if self.enable_server && !self.running {
            row = row.child(
                div()
                    .flex_none()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_faint)
                    .child(tr!("server_not_running")),
            );
        }

        row.child(toggle(self.enable_server, palette).on_click(
            "settings-ws-enable",
            cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_enable(cx)),
        ))
    }

    fn settings_loaded(&self) -> bool {
        !self.loading && self.load_failure.is_none()
    }

    fn header(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> SettingsPaneHeader {
        let density = cx.density();
        SettingsPaneHeader::new(SettingsSection::WebSocket)
            .subtitle(tr!("settings_ws_subtitle"))
            .trailing(self.restart_button(palette, cx))
            .trailing(
                div()
                    .flex()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .child(save_indicator(&self.save_state, palette, density, cx)),
            )
    }
}

impl Render for SettingsWebSocketView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        let port_token = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(spacing(Spacing::Md, density))
            .child(grow_cell(self.port_column(&palette, density, cx), 1.0).min_w(PORT_COLUMN_MIN_W))
            .child(
                grow_cell(self.token_column(&palette, density, cx), 1.6).min_w(TOKEN_COLUMN_MIN_W),
            );

        let enable_row = setting_rows(&palette).row(
            setting_row(
                tr!("settings_ws_enable_label"),
                Some(tr!("settings_ws_enable_description").into()),
                self.lifecycle_controls(&palette, density, cx),
                &palette,
                density,
            )
            .leading(Icon::Power, palette.success),
        );

        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .children(forge_server_console::unavailable_banner(cx, &palette))
            .children(self.load_failure.clone().map(|reason| {
                error_row_with_retry(
                    "settings-ws-load-retry",
                    tr!("settings_ws_load_failed", reason = reason.as_ref()),
                    &palette,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.load(cx)),
                    density,
                    cx,
                )
            }))
            .child(
                div()
                    .when(!self.settings_loaded(), |d| d.opacity(DISABLED_OPACITY))
                    .child(setting_sections(
                        [
                            enable_row.into_any_element(),
                            self.bind_section(&palette, density, cx).into_any_element(),
                            self.origins_section(&palette, density, cx)
                                .into_any_element(),
                            port_token.into_any_element(),
                            self.auth_section(&palette, density, cx).into_any_element(),
                            self.overlay_section(&palette, density, cx)
                                .into_any_element(),
                        ],
                        &palette,
                        density,
                    )),
            );

        let mut root = div()
            .flex()
            .flex_col()
            .child(self.header(&palette, cx))
            .child(body);
        if let Some(modal) = &self.lan_modal {
            root = root.child(self.lan_overlay(modal.clone(), &palette, cx));
        }
        if self.overlay_token_confirm_open {
            root = root.child(self.overlay_token_confirm(&palette, cx));
        }
        if self.regenerate_pending {
            root = root.child(forge_server_console::regenerate_confirm(
                &palette,
                Self::cancel_regenerate,
                Self::confirm_regenerate,
                cx,
            ));
        }
        root
    }
}

async fn load_websocket_settings(
    repo: Arc<dyn SettingsRepo>,
) -> Result<WebSocketSnapshot, RepoFailure> {
    let snap = ServerSettings::load(repo.as_ref())
        .await
        .map_err(RepoFailure::from)?;
    Ok(WebSocketSnapshot {
        enabled: snap.enabled,
        lan_bind_enabled: snap.lan_bind_enabled,
        port: snap.port,
        require_ws_token: snap.auth_required_for_reads,
        require_overlay_token: snap.http_overlay_require_token,
        cors_any_origin: snap.overlay_cors_any_origin,
        overlay_root: snap.overlay_root,
        additional_origins: snap.additional_origins,
        additional_origins_unreadable: snap.additional_origins_unreadable,
    })
}

#[cfg(test)]
mod tests {
    use forge_bus::EventBus;
    use forge_components::ThemeId;
    use forge_overlay::OverlayKindRegistry;
    use forge_server::settings::{
        ADDITIONAL_ORIGINS, AUTH_REQUIRED_FOR_READS, BIND_ADDRESS, ENABLED,
        HTTP_OVERLAY_REQUIRE_TOKEN, OVERLAY_CORS_ANY_ORIGIN, PORT,
    };
    use forge_storage::settings::core_settings::SERVER_OVERLAY_ROOT;
    use gpui::{App, TestAppContext};

    use rstest::rstest;

    use super::*;
    use crate::test_support::{
        NullEventLogRepo, StubOverlays, TestBackend, in_test_app, pump, pump_until, runtime,
        settle_until, stopped_handle, test_backend,
    };

    const STORED_ORIGIN: &str = "http://stored.test:9000";
    const TYPED_ORIGIN: &str = "http://typed.test:9100";
    const RESTART_FAILURE: &str = "address already in use";
    const OVERLAY_PAGE: &str = "page.html";
    const EPHEMERAL_PORT: &str = "0";
    const PAGE_SERVED: &str = "200";
    const PAGE_REFUSED: &str = "404";

    fn settings_view(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        backend: Arc<TestBackend>,
    ) -> Entity<SettingsWebSocketView> {
        settings_view_with_server(cx, rt, backend, None)
    }

    fn settings_view_with_server(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        backend: Arc<TestBackend>,
        server: Option<ServerHandle>,
    ) -> Entity<SettingsWebSocketView> {
        let overlays = OverlayServiceHandle::new(forge_overlay_delivery::OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::new(StubOverlays),
            settings: backend.settings_repo(),
            kinds: Arc::new(OverlayKindRegistry::new()),
            bus: EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
            frames: Arc::new(crate::test_support::NoOverlayPages),
            media: None,
            speaker: None,
            latest: None,
        });
        let handle = rt.handle().clone();
        cx.update(|cx| {
            cx.set_global(forge_components::Presentation::new(
                ThemeId::default(),
                Density::default(),
            ));
        });
        cx.new(|cx| {
            SettingsWebSocketView::new(
                backend as Arc<dyn DataProvider>,
                handle,
                server,
                overlays,
                Arc::new(crate::test_support::NeutralOverlaySamples),
                cx,
            )
        })
    }

    fn type_origins(cx: &mut TestAppContext, view: &Entity<SettingsWebSocketView>, text: &str) {
        let text = text.to_owned();
        view.update(cx, |this, cx| {
            this.origins_input
                .update(cx, |input, cx| input.set_content(text, cx));
        });
    }

    fn release(cx: &mut TestAppContext, view: Entity<SettingsWebSocketView>) {
        drop(view);
        cx.update(|_cx| {});
        cx.run_until_parked();
    }

    mod release {
        use super::*;

        #[gpui::test]
        fn persists_uncommitted_origins(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let view = settings_view(cx, &rt, backend);
            settle(cx, &rt);

            type_origins(cx, &view, TYPED_ORIGIN);
            release(cx, view);
            pump(&rt);

            let written: Vec<Vec<String>> = origin_writes(&mut writes)
                .iter()
                .map(|value| serde_json::from_str(value).expect("origins json"))
                .collect();
            assert_eq!(written, vec![vec![TYPED_ORIGIN.to_owned()]]);
        }

        #[rstest]
        #[case::invalid_origin("http://:not-an-origin")]
        #[case::already_stored(STORED_ORIGIN)]
        fn writes_nothing_without_new_origins(#[case] typed: &'static str) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, mut writes) = test_backend();
                backend.seed_raw(
                    &ADDITIONAL_ORIGINS,
                    &serde_json::to_string(&[STORED_ORIGIN]).unwrap(),
                );
                let view = settings_view(cx, &rt, backend);
                settle(cx, &rt);

                type_origins(cx, &view, typed);
                release(cx, view);
                pump(&rt);

                assert_eq!(origin_writes(&mut writes), Vec::<String>::new());
            });
        }
    }

    fn origin_writes(
        writes: &mut tokio::sync::mpsc::UnboundedReceiver<crate::test_support::SettingWrite>,
    ) -> Vec<String> {
        crate::test_support::writes_to(writes, ADDITIONAL_ORIGINS.name())
    }

    fn commit_and_leave(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        view: Entity<SettingsWebSocketView>,
    ) {
        type_origins(cx, &view, TYPED_ORIGIN);
        view.update(cx, |this, cx| this.commit_origins(cx));
        settle(cx, rt);
        type_origins(cx, &view, STORED_ORIGIN);
        release(cx, view);
        pump(rt);
    }

    mod unreadable_origins {
        use super::*;

        struct Outcome {
            flagged: bool,
            written: Vec<(String, String)>,
            stored: Option<String>,
        }

        impl Outcome {
            fn written_to(&self, key: &str) -> Vec<String> {
                self.written
                    .iter()
                    .filter(|(written, _)| written == key)
                    .map(|(_, value)| value.clone())
                    .collect()
            }
        }

        fn edited(cx: &mut TestAppContext) -> Outcome {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            backend.seed_raw(&ADDITIONAL_ORIGINS, "not json");
            let view = settings_view(cx, &rt, Arc::clone(&backend));
            settle(cx, &rt);

            let flagged = view.read_with(cx, |this, _| this.additional_origins_unreadable);
            view.update(cx, |this, cx| this.toggle_require_ws_token(cx));
            settle(cx, &rt);
            commit_and_leave(cx, &rt, view);
            Outcome {
                flagged,
                written: std::iter::from_fn(|| writes.try_recv().ok()).collect(),
                stored: backend.row(ADDITIONAL_ORIGINS.name()).map(|row| row.value),
            }
        }

        #[gpui::test]
        fn flag_unreadable_list(cx: &mut TestAppContext) {
            assert!(edited(cx).flagged);
        }

        #[gpui::test]
        fn lock_origin_edits(cx: &mut TestAppContext) {
            let outcome = edited(cx);

            assert_eq!(
                (
                    outcome.written_to(ADDITIONAL_ORIGINS.name()),
                    outcome.stored
                ),
                (Vec::<String>::new(), Some("not json".to_owned()))
            );
        }

        #[gpui::test]
        fn other_toggles_still_save(cx: &mut TestAppContext) {
            let outcome = edited(cx);

            assert_eq!(
                outcome.written_to(AUTH_REQUIRED_FOR_READS.name()),
                vec!["false".to_owned()]
            );
        }
    }

    mod origins_unloaded {
        use super::*;

        #[rstest]
        #[case::pending(crate::test_support::ReadFault::Held(Arc::new(
            tokio::sync::Notify::new()
        )))]
        #[case::failed(crate::test_support::ReadFault::Fails)]
        fn edit_writes_nothing(#[case] fault: crate::test_support::ReadFault) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, mut writes) = test_backend();
                backend.fault_reads(ADDITIONAL_ORIGINS.name(), fault);
                let view = settings_view(cx, &rt, backend);
                settle(cx, &rt);

                commit_and_leave(cx, &rt, view);

                assert_eq!(origin_writes(&mut writes), Vec::<String>::new());
            });
        }
    }

    mod restart_disabled {
        use super::*;

        #[rstest]
        #[case::enabled_idle(true, false, false, true, false)]
        #[case::restarting(true, true, false, true, true)]
        #[case::loading(true, false, true, true, true)]
        #[case::switched_off(true, false, false, false, true)]
        #[case::no_server(false, false, false, true, true)]
        fn offered_only_for_loaded_idle_enabled_server(
            #[case] with_server: bool,
            #[case] restarting: bool,
            #[case] loading: bool,
            #[case] enable_server: bool,
            #[case] disabled: bool,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, _writes) = test_backend();
                let server = with_server.then(|| stopped_handle(&rt, &backend));
                let view = settings_view_with_server(cx, &rt, backend, server);

                let shown = view.update(cx, |this, _| {
                    this.restarting = restarting;
                    this.loading = loading;
                    this.enable_server = enable_server;
                    this.restart_disabled()
                });

                assert_eq!(shown, disabled);
            });
        }
    }

    fn restart_rig(
        cx: &mut TestAppContext,
    ) -> (tokio::runtime::Runtime, Entity<SettingsWebSocketView>) {
        let rt = runtime();
        let (backend, _writes) = test_backend();
        let server = stopped_handle(&rt, &backend);
        let view = settings_view_with_server(cx, &rt, backend, Some(server));
        (rt, view)
    }

    fn restart_state(
        view: &Entity<SettingsWebSocketView>,
        cx: &mut TestAppContext,
    ) -> (bool, bool) {
        view.read_with(cx, |this, _| (this.restarting, this.restart_queued))
    }

    mod restart {
        use super::*;

        #[gpui::test]
        fn first_request_goes_out_immediately(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| this.restart_server(cx));

            assert_eq!(restart_state(&view, cx), (true, false));
        }

        #[gpui::test]
        fn mid_flight_changes_queue_rerun(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| {
                this.restart_server(cx);
                this.restart_server(cx);
                this.restart_server(cx);
            });

            assert_eq!(restart_state(&view, cx), (true, true));
        }

        #[gpui::test]
        fn queued_rerun_goes_out_once(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| {
                this.restart_server(cx);
                this.restart_server(cx);
                this.restart_server(cx);
                this.finish_restart(Ok(()), cx);
            });

            assert_eq!(restart_state(&view, cx), (true, false));
        }

        #[gpui::test]
        fn finished_rerun_leaves_restart_idle(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| {
                this.restart_server(cx);
                this.restart_server(cx);
                this.finish_restart(Ok(()), cx);
                this.finish_restart(Ok(()), cx);
            });

            assert_eq!(restart_state(&view, cx), (false, false));
        }
    }

    mod restart_failure {
        use super::*;

        #[gpui::test]
        fn goes_idle_without_mid_flight_change(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| {
                this.restart_server(cx);
                this.finish_restart(Err(RepoFailure::operation(RESTART_FAILURE)), cx);
            });

            assert_eq!(restart_state(&view, cx), (false, false));
        }

        #[gpui::test]
        fn sends_queued_rerun_after_mid_flight_change(cx: &mut TestAppContext) {
            let (_rt, view) = restart_rig(cx);

            view.update(cx, |this, cx| {
                this.restart_server(cx);
                this.restart_server(cx);
                this.finish_restart(Err(RepoFailure::operation(RESTART_FAILURE)), cx);
            });

            assert_eq!(restart_state(&view, cx), (true, false));
        }
    }

    fn overlay_page_status(rt: &tokio::runtime::Runtime, server: &ServerHandle) -> String {
        rt.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};

            let addr = server.bind_addr().await;
            let mut stream = tokio::net::TcpStream::connect(addr)
                .await
                .expect("connect to the running server");
            let request = format!(
                "GET /{}/{OVERLAY_PAGE} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n",
                forge_server::OVERLAY_ROUTE
            );
            stream
                .write_all(request.as_bytes())
                .await
                .expect("send the overlay request");
            let mut response = String::new();
            stream
                .read_to_string(&mut response)
                .await
                .expect("read the overlay response");
            response
                .split_whitespace()
                .nth(1)
                .expect("status code")
                .to_owned()
        })
    }

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        crate::test_support::settle_runtime_work(cx, rt);
    }

    fn running_server_serving_one_overlay_page(
        rt: &tokio::runtime::Runtime,
        backend: &Arc<TestBackend>,
        overlay_root: &std::path::Path,
    ) -> ServerHandle {
        std::fs::write(overlay_root.join(OVERLAY_PAGE), b"<html></html>").expect("overlay page");
        backend.seed_raw(&PORT, EPHEMERAL_PORT);
        backend.seed_raw(&SERVER_OVERLAY_ROOT, &overlay_root.to_string_lossy());
        let server = stopped_handle(rt, backend);
        rt.block_on(server.restart()).expect("server starts");
        server
    }

    type ShownFields = (
        bool,
        bool,
        bool,
        bool,
        BindChoice,
        u16,
        Vec<String>,
        String,
        String,
    );

    fn shown_fields(this: &SettingsWebSocketView, cx: &App) -> ShownFields {
        (
            this.enable_server,
            this.require_ws_token,
            this.require_overlay_token,
            this.cors_any_origin,
            this.bind_choice,
            this.port,
            this.additional_origins.clone(),
            this.port_input.read(cx).content().to_owned(),
            this.origins_input.read(cx).content().to_owned(),
        )
    }

    type Edit = fn(&mut SettingsWebSocketView, &mut Context<SettingsWebSocketView>);

    fn toggle_enable(this: &mut SettingsWebSocketView, cx: &mut Context<SettingsWebSocketView>) {
        this.toggle_enable(cx);
    }

    fn toggle_read_auth(this: &mut SettingsWebSocketView, cx: &mut Context<SettingsWebSocketView>) {
        this.toggle_require_ws_token(cx);
    }

    fn toggle_overlay_token(
        this: &mut SettingsWebSocketView,
        cx: &mut Context<SettingsWebSocketView>,
    ) {
        this.toggle_require_overlay_token(cx);
    }

    fn toggle_cors(this: &mut SettingsWebSocketView, cx: &mut Context<SettingsWebSocketView>) {
        this.toggle_cors(cx);
    }

    fn confirm_lan(this: &mut SettingsWebSocketView, cx: &mut Context<SettingsWebSocketView>) {
        this.confirm_lan(cx);
    }

    fn commit_new_port(this: &mut SettingsWebSocketView, cx: &mut Context<SettingsWebSocketView>) {
        this.port_input
            .update(cx, |input, cx| input.set_content("9321", cx));
        this.commit_port(cx);
    }

    fn commit_new_origins(
        this: &mut SettingsWebSocketView,
        cx: &mut Context<SettingsWebSocketView>,
    ) {
        this.origins_input
            .update(cx, |input, cx| input.set_content(TYPED_ORIGIN, cx));
        this.commit_origins(cx);
    }

    mod save_failure {
        use super::*;

        #[rstest]
        #[case::enabled(ENABLED.name(), toggle_enable as Edit)]
        #[case::read_auth(AUTH_REQUIRED_FOR_READS.name(), toggle_read_auth as Edit)]
        #[case::overlay_token(HTTP_OVERLAY_REQUIRE_TOKEN.name(), toggle_overlay_token as Edit)]
        #[case::cors(OVERLAY_CORS_ANY_ORIGIN.name(), toggle_cors as Edit)]
        #[case::bind_address(BIND_ADDRESS.name(), confirm_lan as Edit)]
        #[case::port(PORT.name(), commit_new_port as Edit)]
        #[case::origins(ADDITIONAL_ORIGINS.name(), commit_new_origins as Edit)]
        fn restores_edited_field(#[case] key: &'static str, #[case] edit: Edit) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, _writes) = test_backend();
                backend.fail_writes(key);
                let view = settings_view(cx, &rt, backend);
                settle(cx, &rt);
                let before = view.read_with(cx, shown_fields);

                view.update(cx, edit);
                pump_until(&rt, || {
                    cx.run_until_parked();
                    view.read_with(cx, |this, _| matches!(this.save_state, SaveState::Error(_)))
                });

                assert_eq!(view.read_with(cx, shown_fields), before);
            });
        }
    }

    mod commit_port {
        use super::*;

        #[gpui::test]
        fn unchanged_port_writes_nothing(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let view = settings_view(cx, &rt, backend);
            settle(cx, &rt);
            let shown = view.read_with(cx, |this, _| this.port.to_string());

            view.update(cx, |this, cx| {
                this.port_input
                    .update(cx, |input, cx| input.set_content(shown.clone(), cx));
                this.commit_port(cx);
            });
            settle(cx, &rt);

            assert_eq!(
                crate::test_support::writes_to(&mut writes, PORT.name()),
                Vec::<String>::new()
            );
        }

        #[gpui::test]
        fn new_port_writes_once(cx: &mut TestAppContext) {
            const NEXT_PORT: &str = "9321";
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let view = settings_view(cx, &rt, backend);
            settle(cx, &rt);

            view.update(cx, |this, cx| {
                this.port_input
                    .update(cx, |input, cx| input.set_content(NEXT_PORT, cx));
                this.commit_port(cx);
            });
            settle(cx, &rt);

            assert_eq!(
                crate::test_support::writes_to(&mut writes, PORT.name()),
                [NEXT_PORT]
            );
        }
    }

    mod enable_start_failure {
        use super::*;

        fn enabled_on_taken_port(cx: &mut TestAppContext) -> (bool, Option<String>) {
            let rt = runtime();
            let squatter = rt
                .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .expect("squatter bind");
            let port = squatter.local_addr().expect("squatter addr").port();
            let (backend, _writes) = test_backend();
            backend.seed_raw(&ENABLED, "false");
            backend.seed_raw(&BIND_ADDRESS, "127.0.0.1");
            backend.seed_raw(&PORT, &port.to_string());
            let server = stopped_handle(&rt, &backend);
            let view = settings_view_with_server(cx, &rt, Arc::clone(&backend), Some(server));
            settle(cx, &rt);

            view.update(cx, |this, cx| this.toggle_enable(cx));
            pump_until(&rt, || {
                cx.run_until_parked();
                view.read_with(cx, |this, _| matches!(this.save_state, SaveState::Error(_)))
            });

            let shown = view.read_with(cx, |this, _| this.enable_server);
            drop(squatter);
            (shown, backend.row(ENABLED.name()).map(|row| row.value))
        }

        #[gpui::test]
        fn keeps_shown_switch_on(cx: &mut TestAppContext) {
            assert!(enabled_on_taken_port(cx).0);
        }

        #[gpui::test]
        fn keeps_saved_switch_on(cx: &mut TestAppContext) {
            assert_eq!(enabled_on_taken_port(cx).1, Some("true".to_owned()));
        }
    }

    mod overlay_token_requirement {
        use super::*;

        #[gpui::test]
        fn switch_off_persists(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let server = stopped_handle(&rt, &backend);
            let view = settings_view_with_server(cx, &rt, backend, Some(server));
            settle(cx, &rt);
            while writes.try_recv().is_ok() {}

            view.update(cx, |this, cx| this.toggle_require_overlay_token(cx));
            settle(cx, &rt);

            assert_eq!(
                crate::test_support::writes_to(&mut writes, HTTP_OVERLAY_REQUIRE_TOKEN.name()),
                vec!["false".to_owned()]
            );
        }

        #[gpui::test]
        fn switch_off_reaches_running_server(cx: &mut TestAppContext) {
            let rt = runtime();
            let overlay_root = tempfile::tempdir().expect("tempdir");
            let (backend, _writes) = test_backend();
            let server =
                running_server_serving_one_overlay_page(&rt, &backend, overlay_root.path());
            let refused_before = overlay_page_status(&rt, &server);
            let view = settings_view_with_server(cx, &rt, backend, Some(server.clone()));
            settle(cx, &rt);

            view.update(cx, |this, cx| this.toggle_require_overlay_token(cx));
            settle(cx, &rt);

            assert_eq!(
                (refused_before, overlay_page_status(&rt, &server)),
                (PAGE_REFUSED.to_owned(), PAGE_SERVED.to_owned())
            );
            rt.block_on(server.stop()).expect("server stops");
        }
    }

    mod read_auth {
        use super::*;

        fn toggled_with_server(cx: &mut TestAppContext) -> (bool, ServerHandle, Vec<String>) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let server = stopped_handle(&rt, &backend);
            let before = server.reads_require_auth();
            let view = settings_view_with_server(cx, &rt, backend, Some(server.clone()));
            settle(cx, &rt);
            while writes.try_recv().is_ok() {}

            view.update(cx, |this, cx| this.toggle_require_ws_token(cx));
            settle(cx, &rt);
            let written =
                crate::test_support::writes_to(&mut writes, AUTH_REQUIRED_FOR_READS.name());
            (before, server, written)
        }

        #[gpui::test]
        fn toggle_persists(cx: &mut TestAppContext) {
            assert_eq!(toggled_with_server(cx).2, vec!["false".to_owned()]);
        }

        #[gpui::test]
        fn toggle_flips_live_policy(cx: &mut TestAppContext) {
            let (before, server, _) = toggled_with_server(cx);

            assert_eq!((before, server.reads_require_auth()), (true, false));
        }
    }

    mod regenerate {
        use super::*;

        fn confirmed_with_root(
            cx: &mut TestAppContext,
            overlay_root: &std::path::Path,
        ) -> (ServerHandle, Secret, Entity<SettingsWebSocketView>) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            backend.seed_raw(&SERVER_OVERLAY_ROOT, &overlay_root.to_string_lossy());
            let server = stopped_handle(&rt, &backend);
            let before = server.overlay_token();
            cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
            let view = settings_view_with_server(cx, &rt, backend, Some(server.clone()));
            settle(cx, &rt);

            view.update(cx, |this, cx| {
                this.request_overlay_token_regenerate(cx);
                this.confirm_overlay_token_regenerate(cx);
            });
            settle_until(cx, &rt, |cx| {
                view.read_with(cx, |this, _| !this.overlay_token_regenerating)
            });
            (server, before, view)
        }

        #[gpui::test]
        fn request_waits_for_confirmation(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let server = stopped_handle(&rt, &backend);
            let view = settings_view_with_server(cx, &rt, backend, Some(server));

            view.update(cx, |this, cx| this.request_overlay_token_regenerate(cx));

            assert!(view.read_with(cx, |this, _| this.overlay_token_confirm_open));
        }

        #[gpui::test]
        fn cancel_keeps_token(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let server = stopped_handle(&rt, &backend);
            let before = server.overlay_token();
            let view = settings_view_with_server(cx, &rt, backend, Some(server.clone()));

            view.update(cx, |this, cx| {
                this.request_overlay_token_regenerate(cx);
                this.cancel_overlay_token_regenerate(cx);
            });
            settle(cx, &rt);

            assert_eq!(
                (
                    view.read_with(cx, |this, _| this.overlay_token_confirm_open),
                    server.overlay_token()
                ),
                (false, before)
            );
        }

        #[gpui::test]
        fn unavailable_without_server(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let view = settings_view(cx, &rt, backend);

            view.update(cx, |this, cx| this.request_overlay_token_regenerate(cx));

            assert!(!view.read_with(cx, |this, _| this.overlay_token_confirm_open));
        }

        #[gpui::test]
        fn confirm_rotates_live_token(cx: &mut TestAppContext) {
            let overlay_root = tempfile::tempdir().expect("tempdir");

            let (server, before, _view) = confirmed_with_root(cx, overlay_root.path());

            assert_ne!(server.overlay_token(), before);
        }

        #[gpui::test]
        fn confirm_shows_rotated_token(cx: &mut TestAppContext) {
            let overlay_root = tempfile::tempdir().expect("tempdir");

            let (server, _before, view) = confirmed_with_root(cx, overlay_root.path());

            assert_eq!(
                view.read_with(cx, |this, _| this.overlay_token.clone()),
                Some(server.overlay_token())
            );
        }

        #[gpui::test]
        fn shows_live_token_when_page_rewrite_fails(cx: &mut TestAppContext) {
            let scratch = tempfile::tempdir().expect("tempdir");
            let not_a_directory = scratch.path().join("overlays-file");
            std::fs::write(&not_a_directory, b"x").expect("write file");

            let (server, _before, view) = confirmed_with_root(cx, &not_a_directory);

            assert_eq!(
                view.read_with(cx, |this, _| this.overlay_token.clone()),
                Some(server.overlay_token())
            );
        }
    }
}
