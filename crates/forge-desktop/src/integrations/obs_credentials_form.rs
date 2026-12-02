use forge_components::design_rems;
use gpui::Rems;
use std::sync::Arc;

use forge_components::{ActivePresentation, Icon, KeyActivated, TextInput, icon, scaled, tr};
use forge_events::EventPublisher;
use forge_storage::{CredentialsRepo, SettingsRepo, write_setting};
use forge_types::Secret;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, Focusable, Subscription, Window, div,
    prelude::*,
};

use crate::app::async_bridge;
use crate::integrations::connect_scaffold::{
    AttemptStatus, BOX_PAD_H, ConnectFlag, ConnectFlagSpec, ConnectFlags, EndpointFields,
    FIELD_BLOCK_GAP, FormButtons, StripLook, endpoint_input, endpoint_row, field_label, flag_rows,
    form_buttons, input_box, persist_flag, read_endpoint,
};
use crate::shared::repo_failure::RepoFailure;
use forge_host::integrations::ObsInstallSeed;
use forge_obs::{OBS_AUTO_RECONNECT, OBS_CONNECT_ON_LAUNCH};

pub(crate) const DEFAULT_HOST: &str = "localhost";
pub(crate) const DEFAULT_PORT: u16 = 4455;

const EYE_GLYPH: Rems = design_rems(13.0);

const BANNER_LOOK: StripLook = StripLook {
    gap: design_rems(9.0),
    pad_v: design_rems(8.0),
    pad_h: design_rems(11.0),
};

const FLAGS: ConnectFlagSpec = ConnectFlagSpec {
    auto_reconnect: &OBS_AUTO_RECONNECT,
    connect_on_launch: &OBS_CONNECT_ON_LAUNCH,
    auto_reconnect_id: "obs-connect-auto-reconnect",
    connect_on_launch_id: "obs-connect-on-launch",
    auto_reconnect_label: || tr!("obs_connect_auto_reconnect_label"),
    auto_reconnect_hint: || tr!("obs_connect_auto_reconnect_hint"),
    connect_on_launch_label: || tr!("obs_connect_on_launch_label"),
    connect_on_launch_hint: || tr!("obs_connect_on_launch_hint"),
    save_failed: || tr!("obs_connect_settings_save_failed"),
};

pub(crate) struct ObsConnected;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObsSubmit {
    Connect,
    SaveAndReconnect,
}

impl ObsSubmit {
    fn glyph(self) -> Icon {
        match self {
            ObsSubmit::Connect => Icon::Plug,
            ObsSubmit::SaveAndReconnect => Icon::Refresh,
        }
    }

    fn label(self) -> String {
        match self {
            ObsSubmit::Connect => tr!("obs_connect_btn_connect"),
            ObsSubmit::SaveAndReconnect => tr!("obs_connect_btn_save_reconnect"),
        }
    }
}

struct Prefill {
    host: String,
    port: String,
    password: Secret,
    flags: ConnectFlags,
}

struct ProbeReport {
    websocket_version: String,
    scene_count: usize,
    round_trip_ms: u64,
}

struct FormValues {
    host: String,
    port: u16,
    password: Secret,
}

impl FormValues {
    fn endpoint(&self) -> forge_obs::ObsEndpoint {
        forge_obs::ObsEndpoint::new(&self.host, self.port, self.password.expose())
    }
}

pub(crate) struct ObsCredentialsForm {
    rt_handle: tokio::runtime::Handle,
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
    bus: Arc<dyn EventPublisher>,
    seed: ObsInstallSeed,
    submit: ObsSubmit,
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    password: Entity<TextInput>,
    password_visible: bool,
    flags: ConnectFlags,
    banner: Option<AttemptStatus>,
    busy: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ObsConnected> for ObsCredentialsForm {}

impl ObsCredentialsForm {
    pub(crate) fn new(
        rt_handle: tokio::runtime::Handle,
        credentials: Arc<dyn CredentialsRepo>,
        settings: Arc<dyn SettingsRepo>,
        bus: Arc<dyn EventPublisher>,
        seed: ObsInstallSeed,
        submit: ObsSubmit,
        cx: &mut Context<Self>,
    ) -> Self {
        let host = cx.new(|cx| endpoint_input(DEFAULT_HOST, cx));
        let port = cx.new(|cx| endpoint_input(DEFAULT_PORT.to_string(), cx));
        let password = cx.new(|cx| endpoint_input("", cx).secure(true));

        let subs = vec![
            cx.observe(&host, |_, _, cx| cx.notify()),
            cx.observe(&port, |_, _, cx| cx.notify()),
            cx.observe(&password, |_, _, cx| cx.notify()),
        ];

        let mut form = Self {
            rt_handle,
            credentials,
            settings,
            bus,
            seed,
            submit,
            host,
            port,
            password,
            password_visible: false,
            flags: ConnectFlags::default(),
            banner: None,
            busy: false,
            _subs: subs,
        };
        form.load_prefill(cx);
        form
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.host.update(cx, |input, cx| input.focus(window, cx));
    }

    fn load_prefill(&mut self, cx: &mut Context<Self>) {
        let credentials = Arc::clone(&self.credentials);
        let settings = Arc::clone(&self.settings);
        async_bridge::run_async(
            &self.rt_handle,
            async move { load_prefill(credentials, settings).await },
            |this, prefill, cx| this.apply_prefill(prefill, cx),
            cx,
        );
    }

    fn apply_prefill(&mut self, prefill: Prefill, cx: &mut Context<Self>) {
        self.host
            .update(cx, |input, cx| input.set_content(prefill.host, cx));
        self.port
            .update(cx, |input, cx| input.set_content(prefill.port, cx));
        self.password.update(cx, |input, cx| {
            input.set_content(prefill.password.expose().to_owned(), cx)
        });
        self.flags = prefill.flags;
        cx.notify();
    }

    fn read_form(&mut self, cx: &mut Context<Self>) -> Option<FormValues> {
        let (host, port) = read_endpoint(
            self.host.read(cx).content(),
            self.port.read(cx).content(),
            DEFAULT_HOST,
            DEFAULT_PORT,
        );
        let password = Secret::new(self.password.read(cx).content());

        match port {
            Some(port) => {
                self.port
                    .update(cx, |input, cx| input.set_invalid(false, cx));
                Some(FormValues {
                    host,
                    port,
                    password,
                })
            }
            None => {
                self.port
                    .update(cx, |input, cx| input.set_invalid(true, cx));
                self.banner = Some(AttemptStatus::Failure {
                    title: tr!("obs_connect_error_title"),
                    detail: tr!("obs_connect_error_invalid_port"),
                });
                cx.notify();
                None
            }
        }
    }

    fn on_toggle_password(&mut self, cx: &mut Context<Self>) {
        self.password_visible = !self.password_visible;
        let secure = !self.password_visible;
        self.password
            .update(cx, |input, cx| input.set_secure(secure, cx));
        cx.notify();
    }

    fn on_toggle_flag(&mut self, flag: ConnectFlag, cx: &mut Context<Self>) {
        let value = self.flags.flip(flag);
        if flag == ConnectFlag::AutoReconnect
            && let Some(client) = self.seed.live()
        {
            client.set_auto_reconnect(value);
        }
        persist_flag(&self.rt_handle, &self.settings, &FLAGS, flag, value, cx);
        cx.notify();
    }

    fn on_test(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(form) = self.read_form(cx) else {
            return;
        };
        self.busy = true;
        self.banner = Some(AttemptStatus::Busy(tr!("obs_connect_testing")));
        async_bridge::run_async(
            &self.rt_handle,
            async move { probe(form).await },
            |this, result, cx| this.apply_probe(result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_probe(&mut self, result: Result<ProbeReport, AttemptError>, cx: &mut Context<Self>) {
        self.busy = false;
        self.banner = Some(match result {
            Ok(report) => AttemptStatus::Success {
                title: tr!("obs_connect_test_successful"),
                detail: tr!(
                    "obs_connect_test_detail",
                    version = report.websocket_version,
                    scenes = i64::try_from(report.scene_count).unwrap_or(i64::MAX),
                    rtt = i64::try_from(report.round_trip_ms).unwrap_or(i64::MAX)
                ),
            },
            Err(error) => AttemptStatus::Failure {
                title: tr!("obs_connect_test_failed"),
                detail: error.describe(),
            },
        });
        cx.notify();
    }

    fn on_connect(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(form) = self.read_form(cx) else {
            return;
        };
        self.busy = true;
        self.banner = Some(AttemptStatus::Busy(tr!("obs_connect_connecting")));

        let credentials = Arc::clone(&self.credentials);
        let settings = Arc::clone(&self.settings);
        let bus = Arc::clone(&self.bus);
        let seed = self.seed.clone();
        let flags = self.flags;
        async_bridge::run_async(
            &self.rt_handle,
            async move { connect_obs(credentials, settings, bus, seed, form, flags).await },
            |this, result, cx| this.apply_connect(result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_connect(&mut self, result: Result<(), AttemptError>, cx: &mut Context<Self>) {
        self.busy = false;
        match result {
            Ok(()) => {
                self.banner = None;
                cx.emit(ObsConnected);
            }
            Err(error) => {
                self.banner = Some(AttemptStatus::Failure {
                    title: tr!("obs_connect_failed"),
                    detail: error.describe(),
                });
            }
        }
        cx.notify();
    }
}

impl Render for ObsCredentialsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();

        let password_focused = self.password.focus_handle(cx).is_focused(window);
        let endpoint = endpoint_row(
            EndpointFields {
                host_label: tr!("obs_connect_field_host"),
                port_label: tr!("obs_connect_field_port"),
                host: &self.host,
                port: &self.port,
                host_focused: self.host.focus_handle(cx).is_focused(window),
                port_focused: self.port.focus_handle(cx).is_focused(window),
            },
            &palette,
            density,
            cx,
        );

        let eye_glyph = if self.password_visible {
            Icon::EyeOff
        } else {
            Icon::Eye
        };
        let eye = div()
            .id("obs-connect-password-eye")
            .flex_none()
            .cursor_pointer()
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.on_toggle_password(cx)))
            .child(icon(eye_glyph, EYE_GLYPH, palette.text_faint));

        let password_field = div()
            .w_full()
            .flex()
            .flex_col()
            .mb(scaled(FIELD_BLOCK_GAP, density))
            .child(field_label(
                tr!("obs_connect_field_password"),
                Some(tr!("obs_connect_password_note")),
                &palette,
                density,
                cx,
            ))
            .child(
                input_box(password_focused, &palette, density)
                    .gap(scaled(BOX_PAD_H, density))
                    .child(self.password.clone())
                    .child(eye),
            );

        let flag_rows = flag_rows(&FLAGS, self.flags, &palette, Self::on_toggle_flag, cx);
        let banner: Option<AnyElement> = self.banner.as_ref().map(|status| {
            status.strip(
                "obs-connect-banner-spin",
                BANNER_LOOK,
                &palette,
                density,
                cx,
            )
        });
        let buttons = form_buttons(
            FormButtons {
                test_id: "obs-connect-test",
                submit_id: "obs-connect-submit",
                test_label: tr!("obs_connect_btn_test"),
                submit_glyph: self.submit.glyph(),
                submit_label: self.submit.label(),
                test_disabled: self.busy,
                submit_disabled: self.busy,
            },
            &palette,
            Self::on_test,
            Self::on_connect,
            cx,
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(endpoint)
            .child(password_field)
            .children(flag_rows)
            .children(banner)
            .child(buttons)
    }
}

async fn load_prefill(
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
) -> Prefill {
    let stored = match forge_obs::credentials::load(&*credentials).await {
        Ok(stored) => stored,
        Err(e) => {
            tracing::warn!(error = %e, "obs stored credentials could not be read");
            None
        }
    };
    let (host, port, password) = match stored {
        Some(stored) => (
            stored.host,
            stored.port,
            stored.password.unwrap_or_else(|| Secret::new("")),
        ),
        None => (DEFAULT_HOST.to_owned(), DEFAULT_PORT, Secret::new("")),
    };

    Prefill {
        host,
        port: port.to_string(),
        password,
        flags: ConnectFlags::load(&*settings, &FLAGS).await,
    }
}

enum AttemptError {
    Obs(forge_obs::ObsError),
    Stored(RepoFailure),
}

impl AttemptError {
    fn describe(&self) -> String {
        match self {
            Self::Obs(error) => {
                tracing::warn!(error = %error, "obs connection attempt failed");
                match error {
                    forge_obs::ObsError::Connect(_) => tr!("obs_connect_error_unreachable"),
                    forge_obs::ObsError::Authentication => tr!("obs_connect_error_auth"),
                    forge_obs::ObsError::Timeout => tr!("obs_connect_error_timeout"),
                    _ => tr!("obs_connect_error_unknown"),
                }
            }
            Self::Stored(failure) => failure.text(),
        }
    }
}

async fn probe(form: FormValues) -> Result<ProbeReport, AttemptError> {
    let result = forge_obs::probe_connection(&form.endpoint())
        .await
        .map_err(AttemptError::Obs)?;
    Ok(ProbeReport {
        websocket_version: result.obs_websocket_version,
        scene_count: result.scene_count,
        round_trip_ms: result.round_trip_ms,
    })
}

async fn connect_obs(
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
    bus: Arc<dyn EventPublisher>,
    seed: ObsInstallSeed,
    form: FormValues,
    flags: ConnectFlags,
) -> Result<(), AttemptError> {
    let endpoint = form.endpoint();
    forge_obs::probe_connection(&endpoint)
        .await
        .map_err(AttemptError::Obs)?;

    forge_obs::credentials::store(&*credentials, &endpoint)
        .await
        .map_err(|e| AttemptError::Stored(e.into()))?;
    write_setting(&*settings, &OBS_AUTO_RECONNECT, &flags.auto_reconnect)
        .await
        .map_err(|e| AttemptError::Stored(e.into()))?;
    write_setting(&*settings, &OBS_CONNECT_ON_LAUNCH, &flags.connect_on_launch)
        .await
        .map_err(|e| AttemptError::Stored(e.into()))?;

    seed.disconnect_live().await;

    let client = forge_obs::credentials::load_and_connect(&*credentials, bus)
        .await
        .map_err(AttemptError::Obs)?;
    client.set_auto_reconnect(flags.auto_reconnect);
    seed.install(client);
    Ok(())
}
