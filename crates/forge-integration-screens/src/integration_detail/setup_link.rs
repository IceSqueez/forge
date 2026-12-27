use std::sync::Arc;

use forge_events::ConnectionState;
use forge_platform_core::HeaderAction;
use forge_ui_base::NavRequested;
use gpui::{Context, Entity, Window, prelude::*};

use super::{IntegrationDetail, SetupLink};
use crate::setup_page::{
    SetupCommitted, SetupLaunch, SetupMode, SetupPage, SetupPageEvent, lacks_required_secret,
};

impl IntegrationDetail {
    pub(super) fn has_setup(&self) -> bool {
        self.services
            .pre_connection
            .setup(self.ports.status.id())
            .is_some()
    }

    fn disconnect_lives_in_settings(&self) -> bool {
        self.ports.control.is_some()
            && self.shown.connection != ConnectionState::Disconnected
            && !self
                .shown
                .header_actions
                .contains(&HeaderAction::Disconnect)
    }

    pub(super) fn open_setup_when_unconfigured(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = self.services.pre_connection.setup(self.ports.status.id()) else {
            return;
        };
        let declaration = setup.declaration();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move { setup.stored().await },
            move |this, stored, cx| match stored {
                Ok(stored) if lacks_required_secret(&declaration, &stored) => {
                    if this.sign_in.setup.is_none() {
                        this.open_setup(SetupMode::Connect, cx);
                    }
                }
                Ok(_) => {}
                Err(failure) => {
                    tracing::warn!(%failure, "stored integration setup could not be read");
                }
            },
            cx,
        );
    }

    pub(super) fn open_setup_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.open_setup(SetupMode::Settings, cx) {
            page.update(cx, |page, cx| page.focus_first_field(window, cx));
        }
    }

    fn open_setup(&mut self, mode: SetupMode, cx: &mut Context<Self>) -> Option<Entity<SetupPage>> {
        let setup = self.services.pre_connection.setup(self.ports.status.id())?;
        let launch = SetupLaunch {
            integration: self.ports.status.id().clone(),
            setup: Arc::clone(&setup),
            rt_handle: self.services.rt_handle.clone(),
            mode,
            offers_disconnect: self.disconnect_lives_in_settings(),
        };
        let page = cx.new(|cx| SetupPage::new(launch, cx));
        let subs = vec![
            cx.subscribe(&page, |_, _, event: &NavRequested, cx| {
                cx.emit(NavRequested(event.0.clone()));
            }),
            cx.subscribe(&page, |this, _, _: &SetupCommitted, cx| {
                this.close_setup(cx);
                cx.emit(SetupCommitted);
            }),
            cx.subscribe(&page, Self::on_setup_event),
        ];
        self.sign_in.setup = Some(SetupLink {
            page: page.clone(),
            _subs: subs,
        });
        cx.notify();
        Some(page)
    }

    fn on_setup_event(
        &mut self,
        _page: Entity<SetupPage>,
        event: &SetupPageEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SetupPageEvent::Closed => self.leave_setup(cx),
            SetupPageEvent::DisconnectRequested if self.sign_in.client_retired => {
                self.leave_setup(cx);
            }
            SetupPageEvent::DisconnectRequested => {
                self.close_setup(cx);
                self.request_disconnect(cx);
            }
        }
    }

    pub(super) fn close_setup(&mut self, cx: &mut Context<Self>) {
        self.sign_in.setup = None;
        cx.notify();
    }
}
