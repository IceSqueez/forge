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
