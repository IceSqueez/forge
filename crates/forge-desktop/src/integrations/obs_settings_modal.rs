use forge_components::FONT_META;
use forge_components::design_rems;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, ForgePalette, Icon, OverlayPosition, destructive_button_with_icon, modal,
    overlay, scaled, tr,
};
use forge_events::EventPublisher;
use forge_storage::{CredentialsRepo, SettingsRepo};
use gpui::{
    ClickEvent, Context, Entity, EventEmitter, Pixels, Rems, Subscription, Window, div, prelude::*,
    px,
};

use crate::integrations::obs_credentials_form::{ObsConnected, ObsCredentialsForm, ObsSubmit};
use forge_host::integrations::ObsInstallSeed;

const MODAL_WIDTH: Rems = design_rems(460.0);
const FOOTER_GAP: Pixels = px(12.0);
const HINT_SIZE: Rems = FONT_META;

pub(crate) enum ObsSettingsModalEvent {
    Close,
    Saved,
    Disconnect,
}

pub(crate) struct ObsSettingsModal {
    form: Entity<ObsCredentialsForm>,
    _form_sub: Subscription,
}

impl EventEmitter<ObsSettingsModalEvent> for ObsSettingsModal {}

impl ObsSettingsModal {
    pub(crate) fn new(
        rt_handle: tokio::runtime::Handle,
        credentials: Arc<dyn CredentialsRepo>,
        settings: Arc<dyn SettingsRepo>,
        bus: Arc<dyn EventPublisher>,
        seed: ObsInstallSeed,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = cx.new(|cx| {
            ObsCredentialsForm::new(
                rt_handle,
                credentials,
                settings,
                bus,
                seed,
                ObsSubmit::SaveAndReconnect,
                cx,
            )
        });
        let form_sub = cx.subscribe(&form, |_, _, _: &ObsConnected, cx| {
            cx.emit(ObsSettingsModalEvent::Saved)
        });

        Self {
            form,
            _form_sub: form_sub,
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.update(cx, |form, cx| form.focus(window, cx));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(ObsSettingsModalEvent::Close);
    }

    fn request_disconnect(&mut self, cx: &mut Context<Self>) {
        cx.emit(ObsSettingsModalEvent::Disconnect);
    }

    fn footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let disconnect = destructive_button_with_icon(
            Icon::Logout,
            tr!("widget_header_action_disconnect"),
            palette,
        )
        .on_click(
            "obs-settings-disconnect",
            cx.listener(|this, _: &ClickEvent, _, cx| this.request_disconnect(cx)),
        );

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(scaled(FOOTER_GAP, density))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(HINT_SIZE)
                    .text_color(palette.text_faint)
                    .child(tr!("obs_settings_disconnect_hint")),
            )
            .child(disconnect)
    }
}

impl Render for ObsSettingsModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();

        let card = modal(
            tr!("obs_connect_settings_title"),
            self.form.clone(),
            &palette,
        )
        .header_icon(Icon::Settings, palette.text_secondary)
        .subtitle(tr!("obs_connect_title"))
        .width(MODAL_WIDTH)
        .footer(self.footer(&palette, cx))
        .on_close(
            "obs-settings-close",
            cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
        );

        let view = cx.entity();
        let scrim = overlay(card, &palette)
            .position(OverlayPosition::Center)
            .on_dismiss("obs-settings-scrim", move |_window, cx| {
                view.update(cx, |this, cx| this.close(cx));
            });

        div().absolute().top_0().left_0().size_full().child(scrim)
    }
}
