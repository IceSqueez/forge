use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{ActivePresentation, InterfaceZoom, tr, zoom_indicator};
use forge_storage::{SettingsRepo, StorageError, write_setting};
use gpui::{
    AnyView, App, AppContext, Context, Entity, Global, IntoElement, ParentElement, Render, Styled,
    Subscription, Task, Window, div,
};
use tokio::runtime::Handle;

use crate::app::async_bridge::{ErrorSink, report_failure};
use crate::app::interface_zoom::INTERFACE_ZOOM;
use crate::app::titlebar::titlebar_extent;

const PERSIST_DEBOUNCE: Duration = Duration::from_millis(400);
const INDICATOR_LINGER: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoomStep {
    In,
    Out,
    Reset,
}

impl ZoomStep {
    pub(crate) fn applied_to(self, current: InterfaceZoom) -> InterfaceZoom {
        match self {
            ZoomStep::In => current.zoomed_in(),
            ZoomStep::Out => current.zoomed_out(),
            ZoomStep::Reset => InterfaceZoom::default(),
        }
    }
}

pub(crate) struct ZoomControl {
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    persisted: InterfaceZoom,
    pending_save: Option<Task<()>>,
    shown: Option<InterfaceZoom>,
    hide_indicator: Option<Task<()>>,
    _quitting: Subscription,
}

struct ActiveZoomControl(Entity<ZoomControl>);

impl Global for ActiveZoomControl {}

pub(crate) fn install_zoom_control(
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    cx: &mut App,
) {
    let persisted = current_zoom(cx);
    let control = cx.new(|cx| ZoomControl {
        settings,
        rt_handle,
        persisted,
        pending_save: None,
        shown: None,
        hide_indicator: None,
        _quitting: cx.on_app_quit(|this: &mut ZoomControl, cx| this.flush(cx)),
    });
    cx.set_global(ActiveZoomControl(control));
}

pub(crate) fn current_zoom(cx: &App) -> InterfaceZoom {
    cx.try_global::<InterfaceZoom>()
        .copied()
        .unwrap_or_default()
}

pub(crate) fn step_interface_zoom(step: ZoomStep, cx: &mut App) {
    choose_interface_zoom(step.applied_to(current_zoom(cx)), cx);
}

pub(crate) fn choose_interface_zoom(zoom: InterfaceZoom, cx: &mut App) {
    let Some(control) = cx
        .try_global::<ActiveZoomControl>()
        .map(|active| active.0.clone())
    else {
        return;
    };
    control.update(cx, |control, cx| control.choose(zoom, cx));
}

pub(crate) fn zoom_indicator_view(cx: &App) -> Option<AnyView> {
    cx.try_global::<ActiveZoomControl>()
        .map(|active| active.0.clone().into())
}

impl ZoomControl {
    fn choose(&mut self, zoom: InterfaceZoom, cx: &mut Context<Self>) {
        if current_zoom(cx) != zoom {
            cx.set_global(zoom);
            self.schedule_save(cx);
        }
        self.show(zoom, cx);
    }

    fn show(&mut self, zoom: InterfaceZoom, cx: &mut Context<Self>) {
        self.shown = Some(zoom);
        self.hide_indicator = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INDICATOR_LINGER).await;
            this.update(cx, |this, cx| {
                this.shown = None;
                this.hide_indicator = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if self.pending_save.is_some() {
            return;
        }
        self.pending_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                this.pending_save = None;
                this.save_latest(cx);
            })
            .ok();
        }));
    }

    fn take_unsaved(&mut self, cx: &App) -> Option<InterfaceZoom> {
        let latest = current_zoom(cx);
        if latest == self.persisted {
            return None;
        }
        self.persisted = latest;
        Some(latest)
    }

    fn write(
        &self,
        zoom: InterfaceZoom,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'static + use<> {
        let settings = Arc::clone(&self.settings);
        async move {
            write_setting(
                settings.as_ref(),
                &INTERFACE_ZOOM,
                &u32::from(zoom.percent()),
            )
            .await
        }
    }

    fn save_latest(&mut self, cx: &mut Context<Self>) {
        let Some(zoom) = self.take_unsaved(cx) else {
            return;
        };
        report_failure(
            &self.rt_handle,
            self.write(zoom),
            ErrorSink::Toast,
            tr!("settings_interface_zoom_persist_failed"),
            cx,
        );
    }

    fn flush(&mut self, cx: &App) -> impl Future<Output = ()> + use<> {
        let write = self
            .pending_save
            .take()
            .and_then(|_| self.take_unsaved(cx))
            .map(|zoom| self.rt_handle.spawn(self.write(zoom)));
        async move {
            if let Some(write) = write
                && let Ok(Err(error)) = write.await
            {
                tracing::warn!(%error, "failed to persist interface zoom");
            }
        }
    }
}

impl Render for ZoomControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let below = titlebar_extent(window, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .children(self.shown.map(|zoom| {
                zoom_indicator(
                    tr!("interface_zoom_percent", percent = zoom.percent()),
                    below,
                    &palette,
                )
            }))
    }
}
