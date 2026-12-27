use super::IntegrationDetail;
use forge_components::{PushToast, ToastKind, tr};
use forge_platform_core::{ControlFailure, HeaderAction};
use forge_ui_base::{NavRequested, Screen};
use gpui::{Context, Window};

enum ControlVerb {
    Reconnect,
    Disconnect,
    RefreshToken,
}

impl IntegrationDetail {
    pub(crate) fn navigate_to(&mut self, screen: Screen, cx: &mut Context<Self>) {
        cx.emit(NavRequested(screen));
    }

    pub(super) fn on_header_action(
        &mut self,
        action: HeaderAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            HeaderAction::Disconnect => self.request_disconnect(cx),
            HeaderAction::Reconnect => self.dispatch_control(ControlVerb::Reconnect, cx),
            HeaderAction::RefreshToken => self.dispatch_control(ControlVerb::RefreshToken, cx),
            HeaderAction::Settings if self.has_setup() => self.open_setup_settings(window, cx),
            HeaderAction::Settings => {
                cx.push_toast(ToastKind::Info, tr!("integration_settings_coming_soon"));
            }
        }
    }

    pub(super) fn request_disconnect(&mut self, cx: &mut Context<Self>) {
        if self.live.signing_out {
            return;
        }
        self.modals.pending_disconnect.request(());
        cx.notify();
    }

    fn dispatch_control(&mut self, verb: ControlVerb, cx: &mut Context<Self>) {
        let Some(ctrl) = self.ports.control.clone() else {
            return;
        };
        let refreshing = matches!(verb, ControlVerb::RefreshToken);
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                match verb {
                    ControlVerb::Reconnect => ctrl.reconnect().await,
                    ControlVerb::Disconnect => ctrl.disconnect().await,
                    ControlVerb::RefreshToken => ctrl.refresh_token().await,
                }
            },
            move |this, result, cx| match result {
                Ok(()) => this.reload(cx),
                Err(ControlFailure::Unauthorized) if refreshing => this.reload(cx),
                Err(err) => {
                    tracing::warn!(error = %err, "integration control failed");
                    cx.push_toast(ToastKind::Error, tr!("integration_control_failed"));
                    this.reload(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn cancel_disconnect(&mut self, cx: &mut Context<Self>) {
        self.modals.pending_disconnect.cancel();
        cx.notify();
    }

    pub(super) fn confirm_disconnect(&mut self, cx: &mut Context<Self>) {
        if self.modals.pending_disconnect.take().is_some() {
            if self
                .services
                .sign_out
                .entry(self.ports.status.id())
                .is_some()
            {
                self.sign_out(cx);
            } else {
                self.dispatch_control(ControlVerb::Disconnect, cx);
            }
        }
        cx.notify();
    }
}
