use forge_components::design_rems;
use forge_integration_presence::{identity_of, sign_in_texts_of, tint_color};
use forge_types::MessageRef;
use forge_ui_base::resolve_message;
use gpui::Rems;
mod device_code;
mod local_callback;

use std::sync::Arc;

use forge_components::{
    ActivePresentation, Density, ForgePalette, Spacing, platform_hero, spacing, tr,
};
use forge_types::PlatformId;
use gpui::{AnyElement, App, Context, EventEmitter, Rgba, Window, div, prelude::*};

use forge_host::BuiltinObject;
use forge_integration_lifecycle::IntegrationSlot;
use forge_ui_base::ErrorSink;

use device_code::DeviceCodeState;
use forge_platform_core::{DeviceCodeSignIn, LoopbackSignIn};
use local_callback::LocalCallbackState;

const DOT_RADIUS: Rems = design_rems(4.0);
const STATUS_DOT: Rems = design_rems(8.0);

pub(crate) enum ConnectFlowEvent {
    Connected(BuiltinObject),
    AccountRoleSignedIn,
    Leave,
}

pub(crate) enum SignInTarget {
    Integration(Option<IntegrationSlot<BuiltinObject>>),
    AccountRole { refused: String },
}

pub(crate) enum ConnectSignIn {
    DeviceCode(Option<Arc<dyn DeviceCodeSignIn>>),
    LocalCallback(Option<Arc<dyn LoopbackSignIn>>),
}

pub(crate) struct ConnectFlowLaunch {
    pub(crate) platform: PlatformId,
    pub(crate) display_name: String,
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) target: SignInTarget,
    pub(crate) sign_in: ConnectSignIn,
}

enum FlowState {
    DeviceCode(DeviceCodeState),
    LocalCallback(LocalCallbackState),
}

pub(crate) struct ConnectFlow {
    platform: PlatformId,
    display_name: String,
    rt_handle: tokio::runtime::Handle,
    target: SignInTarget,
    state: FlowState,
}

impl EventEmitter<ConnectFlowEvent> for ConnectFlow {}

impl Drop for ConnectFlow {
    fn drop(&mut self) {
        match &self.state {
            FlowState::DeviceCode(state) => state.cancel(),
            FlowState::LocalCallback(state) => state.cancel(),
        }
    }
}

impl ConnectFlow {
    pub(crate) fn new(launch: ConnectFlowLaunch, cx: &mut Context<Self>) -> Self {
        let starts_at_once = matches!(launch.sign_in, ConnectSignIn::DeviceCode(_))
            || matches!(launch.target, SignInTarget::AccountRole { .. });
        if starts_at_once {
            cx.spawn(async move |this, cx| {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the view may close before the result arrives"
                )]
                let _ = this.update(cx, |this, cx| this.begin_sign_in(cx));
            })
            .detach();
        }
        Self::idle(launch)
    }

    fn idle(launch: ConnectFlowLaunch) -> Self {
        let ConnectFlowLaunch {
            platform,
            display_name,
            rt_handle,
            target,
            sign_in,
        } = launch;
        Self {
            platform,
            display_name,
            rt_handle,
            target,
            state: match sign_in {
                ConnectSignIn::DeviceCode(sign_in) => {
                    FlowState::DeviceCode(DeviceCodeState::new(sign_in))
                }
                ConnectSignIn::LocalCallback(sign_in) => {
                    FlowState::LocalCallback(LocalCallbackState::new(sign_in))
                }
            },
        }
    }

    pub(crate) fn status_indicator(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        match &self.state {
            FlowState::DeviceCode(_) => self.device_code_status(palette, density, cx),
            FlowState::LocalCallback(_) => self.connect_status(palette, density, cx),
        }
    }

    fn open_url(&self, url: String, cx: &mut Context<Self>) {
        forge_ui_base::open_external(
            &self.rt_handle,
            url,
            ErrorSink::Toast,
            tr!("integration_open_url_failed"),
            cx,
        );
    }

    fn begin_sign_in(&mut self, cx: &mut Context<Self>) {
        match &self.state {
            FlowState::DeviceCode(_) => self.begin_device_sign_in(cx),
            FlowState::LocalCallback(_) => self.start_connect(cx),
        }
    }

    fn signs_in_account_role(&self) -> bool {
        matches!(self.target, SignInTarget::AccountRole { .. })
    }

    fn signed_in(&mut self, cx: &mut Context<Self>) -> Option<IntegrationSlot<BuiltinObject>> {
        match &self.target {
            SignInTarget::Integration(slot) => {
                if slot.is_none() {
                    tracing::error!(
                        integration = %self.platform.integration_id(),
                        "integration absent at sign-in; its client configuration was missing at boot"
                    );
                }
                slot.clone()
            }
            SignInTarget::AccountRole { .. } => {
                cx.emit(ConnectFlowEvent::AccountRoleSignedIn);
                None
            }
        }
    }

    fn leave_label(&self) -> String {
        if self.signs_in_account_role() {
            tr!("common_cancel")
        } else {
            tr!("oauth_footer_choose_different")
        }
    }

    fn finish(&mut self, object: BuiltinObject, cx: &mut Context<Self>) {
        cx.emit(ConnectFlowEvent::Connected(object));
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(local) = self.local_mut() {
            local.abandon();
        }
        cx.emit(ConnectFlowEvent::Leave);
    }
}

impl Render for ConnectFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let accent = sign_in_accent(self.platform, &palette);
        let column = match &self.state {
            FlowState::DeviceCode(_) => self.device_code_column(accent, &palette, density, cx),
            FlowState::LocalCallback(_) => {
                self.local_callback_column(accent, &palette, density, cx)
            }
        };
        if self.signs_in_account_role() {
            return div().w_full().child(column);
        }
        let (letter, desc) = connect_copy(self.platform);
        let hero = platform_hero(letter, accent, self.display_name.clone(), desc, &palette)
            .density(density);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .child(hero)
            .child(div().w_full().flex().justify_center().child(column))
    }
}

fn sign_in_accent(platform: PlatformId, palette: &ForgePalette) -> Rgba {
    identity_of(&platform.integration_id()).map_or(palette.text_muted, |identity| {
        tint_color(identity.accent, palette)
    })
}

fn connect_copy(platform: PlatformId) -> (&'static str, String) {
    let letter = identity_of(&platform.integration_id()).map_or("", |identity| identity.monogram);
    let description = sign_in_texts_of(&platform.integration_id())
        .map_or_else(String::new, |texts| declared_text(texts.description));
    (letter, description)
}

fn credentials_missing(platform: PlatformId) -> String {
    sign_in_texts_of(&platform.integration_id()).map_or_else(String::new, |texts| {
        declared_text(texts.credentials_missing)
    })
}

fn declared_text(code: forge_types::MessageCode) -> String {
    resolve_message(&MessageRef::from(code)).primary
}

fn status_dot(color: Rgba) -> impl IntoElement {
    div()
        .flex_none()
        .size(STATUS_DOT)
        .rounded(DOT_RADIUS)
        .bg(color)
}
