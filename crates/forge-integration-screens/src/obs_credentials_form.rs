use forge_components::design_rems;
use gpui::Rems;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, Icon, KeyActivated, PushToast, TextInput, ToastKind, icon, scaled, tr,
};
use forge_obs::vocabulary::setup_fields::{HOST, PASSWORD, PORT};
use forge_obs::{OBS_AUTO_RECONNECT, OBS_CONNECT_ON_LAUNCH};
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDraft, SetupFailure, SetupStep, SetupSuccess,
    StoredSetup,
};
use forge_ui_base::user_text_string;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, Focusable, Subscription, Window, div,
    prelude::*,
};

use crate::connect_scaffold::{
    AttemptStatus, BOX_PAD_H, ConnectFlag, ConnectFlagSpec, ConnectFlags, EndpointFields,
    FIELD_BLOCK_GAP, FormButtons, StripLook, endpoint_input, endpoint_row, field_label, flag_rows,
    form_buttons, input_box,
};
use crate::setup_progress::settled_step;

const DEFAULT_HOST: &str = "localhost";
pub(crate) const DEFAULT_PORT: u16 = 4455;
const LINE_JOINER: &str = " ";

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

pub struct ObsConnected;

#[derive(Clone, Copy)]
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

fn flag_key(flag: ConnectFlag) -> &'static str {
    match flag {
        ConnectFlag::AutoReconnect => FLAGS.auto_reconnect.name(),
        ConnectFlag::ConnectOnLaunch => FLAGS.connect_on_launch.name(),
    }
}

fn stored_text(stored: &StoredSetup, key: &str) -> Option<String> {
    match stored.values.get(key)? {
        QuickActionFieldValue::Text(text) => Some(text.clone()),
        QuickActionFieldValue::Int(number) => Some(number.to_string()),
        QuickActionFieldValue::Toggle(_) => None,
    }
}

fn stored_flag(stored: &StoredSetup, flag: ConnectFlag) -> Option<bool> {
    match stored.live_values.get(flag_key(flag))? {
        QuickActionFieldValue::Toggle(on) => Some(*on),
        _ => None,
    }
}

fn success_detail(success: &SetupSuccess) -> String {
    success
        .lines
        .iter()
        .map(user_text_string)
        .collect::<Vec<_>>()
        .join(LINE_JOINER)
}

pub(crate) struct ObsCredentialsForm {
    rt_handle: tokio::runtime::Handle,
    setup: Arc<dyn IntegrationSetup>,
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
        setup: Arc<dyn IntegrationSetup>,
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
            setup,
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
        let setup = Arc::clone(&self.setup);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { setup.stored().await },
            |this, stored, cx| match stored {
                Ok(stored) => this.apply_prefill(&stored, cx),
                Err(failure) => {
                    tracing::warn!(%failure, "obs stored connection settings could not be read");
                }
            },
            cx,
        );
    }

    fn apply_prefill(&mut self, stored: &StoredSetup, cx: &mut Context<Self>) {
        for (input, key) in [
            (&self.host, HOST),
            (&self.port, PORT),
            (&self.password, PASSWORD),
        ] {
            if let Some(text) = stored_text(stored, key) {
                input.update(cx, |input, cx| input.set_content(text, cx));
            }
        }
        let defaults = ConnectFlags::default();
        self.flags = ConnectFlags {
            auto_reconnect: stored_flag(stored, ConnectFlag::AutoReconnect)
                .unwrap_or(defaults.auto_reconnect),
            connect_on_launch: stored_flag(stored, ConnectFlag::ConnectOnLaunch)
                .unwrap_or(defaults.connect_on_launch),
        };
        cx.notify();
    }

    fn draft(&self, cx: &Context<Self>) -> SetupDraft {
        let text = |input: &Entity<TextInput>| {
            QuickActionFieldValue::Text(input.read(cx).content().to_owned())
        };
        SetupDraft {
            values: [
                (HOST.to_owned(), text(&self.host)),
                (PORT.to_owned(), text(&self.port)),
                (PASSWORD.to_owned(), text(&self.password)),
            ]
            .into(),
            target: None,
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
        let setup = Arc::clone(&self.setup);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                setup
                    .adjust(flag_key(flag), QuickActionFieldValue::Toggle(value))
                    .await
            },
            |_, applied, cx| {
                if let Err(failure) = applied {
                    tracing::warn!(%failure, "obs connection flag could not be changed");
                    cx.push_toast(ToastKind::Error, (FLAGS.save_failed)());
                }
            },
            cx,
        );
        cx.notify();
    }

    fn begin(&mut self, busy_text: String, cx: &mut Context<Self>) {
        self.busy = true;
        self.banner = Some(AttemptStatus::Busy(busy_text));
        cx.notify();
    }

    fn failure_banner(
        &mut self,
        failure: &SetupFailure,
        title: String,
        cx: &mut Context<Self>,
    ) -> AttemptStatus {
        let port_rejected = failure.field.as_deref() == Some(PORT);
        self.port
            .update(cx, |input, cx| input.set_invalid(port_rejected, cx));
        AttemptStatus::Failure {
            title: if failure.field.is_some() {
                tr!("obs_connect_error_title")
            } else {
                title
            },
            detail: user_text_string(&failure.message),
        }
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.port
            .update(cx, |input, cx| input.set_invalid(false, cx));
    }

    fn on_test(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let progress = Arc::clone(&self.setup).probe(self.draft(cx));
        self.begin(tr!("obs_connect_testing"), cx);
        forge_ui_base::run_async(
            &self.rt_handle,
            settled_step(progress),
            |this, step, cx| this.apply_probe(step, cx),
            cx,
        );
    }

    fn apply_probe(&mut self, step: Option<SetupStep>, cx: &mut Context<Self>) {
        self.settle(cx);
        self.banner = match step {
            Some(SetupStep::Succeeded(success)) => Some(AttemptStatus::Success {
                title: tr!("obs_connect_test_successful"),
                detail: success_detail(&success),
            }),
            Some(SetupStep::Failed(failure)) => {
                Some(self.failure_banner(&failure, tr!("obs_connect_test_failed"), cx))
            }
            _ => None,
        };
        cx.notify();
    }

    fn on_connect(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let progress = Arc::clone(&self.setup).commit(self.draft(cx));
        self.begin(tr!("obs_connect_connecting"), cx);
        forge_ui_base::run_async(
            &self.rt_handle,
            settled_step(progress),
            |this, step, cx| this.apply_connect(step, cx),
            cx,
        );
    }

    fn apply_connect(&mut self, step: Option<SetupStep>, cx: &mut Context<Self>) {
        self.settle(cx);
        match step {
            Some(SetupStep::Succeeded(_)) => {
                self.banner = None;
                cx.emit(ObsConnected);
            }
            Some(SetupStep::Failed(failure)) => {
                self.banner = Some(self.failure_banner(&failure, tr!("obs_connect_failed"), cx));
            }
            _ => self.banner = None,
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
        let banner: Option<AnyElement> = self
            .banner
            .as_ref()
            .map(|status| status.strip(BANNER_LOOK, &palette, density, cx));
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
