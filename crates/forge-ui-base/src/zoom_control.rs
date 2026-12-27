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

use crate::async_bridge::{ErrorSink, report_failure};
use crate::interface_zoom::INTERFACE_ZOOM;
use crate::window_chrome::titlebar_extent;

const PERSIST_DEBOUNCE: Duration = Duration::from_millis(400);
const INDICATOR_LINGER: Duration = Duration::from_millis(1200);

#[derive(Debug)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

impl ZoomStep {
    fn applied_to(self, current: InterfaceZoom) -> InterfaceZoom {
        match self {
            ZoomStep::In => current.zoomed_in(),
            ZoomStep::Out => current.zoomed_out(),
            ZoomStep::Reset => InterfaceZoom::default(),
        }
    }
}

struct ZoomControl {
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

pub fn install_zoom_control(settings: Arc<dyn SettingsRepo>, rt_handle: Handle, cx: &mut App) {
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

pub fn current_zoom(cx: &App) -> InterfaceZoom {
    cx.try_global::<InterfaceZoom>()
        .copied()
        .unwrap_or_default()
}

pub fn step_interface_zoom(step: ZoomStep, cx: &mut App) {
    choose_interface_zoom(step.applied_to(current_zoom(cx)), cx);
}

pub fn choose_interface_zoom(zoom: InterfaceZoom, cx: &mut App) {
    let Some(control) = cx
        .try_global::<ActiveZoomControl>()
        .map(|active| active.0.clone())
    else {
        return;
    };
    control.update(cx, |control, cx| control.choose(zoom, cx));
}

pub fn zoom_indicator_view(cx: &App) -> Option<AnyView> {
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

#[cfg(test)]
mod tests {
    use forge_components::{ToastKind, Toasts};
    use forge_storage::test_support::{MemorySettings, SettingsWrite};
    use gpui::TestAppContext;

    use super::*;
    use forge_host::test_support::{pump, runtime};

    fn installed(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> MemorySettings {
        let settings = MemorySettings::new();
        let repo: Arc<dyn SettingsRepo> = Arc::new(settings.clone());
        cx.update(|cx| {
            cx.set_global(Toasts::new());
            install_zoom_control(repo, rt.handle().clone(), cx);
        });
        settings
    }

    fn step(cx: &mut TestAppContext, step: ZoomStep) {
        cx.update(|cx| step_interface_zoom(step, cx));
    }

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        for _ in 0..2 {
            pump(rt);
            cx.run_until_parked();
        }
    }

    fn after_debounce(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        cx.executor().advance_clock(PERSIST_DEBOUNCE);
        settle(cx, rt);
    }

    fn stored_percent(settings: &MemorySettings) -> Option<String> {
        settings.row(INTERFACE_ZOOM.name()).map(|row| row.value)
    }

    fn puts(settings: &MemorySettings) -> usize {
        settings
            .write_log()
            .iter()
            .filter(|write| matches!(write, SettingsWrite::Put { .. }))
            .count()
    }

    fn live_percent(cx: &mut TestAppContext) -> u16 {
        cx.update(|cx| current_zoom(cx).percent())
    }

    fn flush(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        let control = cx.update(|cx| cx.global::<ActiveZoomControl>().0.clone());
        let flushing = control.update(cx, |control, cx| control.flush(cx));
        rt.block_on(flushing);
    }

    mod debounced_save {
        use super::*;

        #[gpui::test]
        fn writes_nothing_before_debounce(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);

            step(cx, ZoomStep::In);
            settle(cx, &rt);

            assert_eq!(puts(&settings), 0);
        }

        #[gpui::test]
        fn coalesces_burst_into_one_write_of_last_value(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);

            for _ in 0..3 {
                step(cx, ZoomStep::In);
            }
            after_debounce(cx, &rt);

            assert_eq!(
                (puts(&settings), stored_percent(&settings).as_deref()),
                (1, Some("150"))
            );
        }

        #[gpui::test]
        fn writes_nothing_when_stepped_back_to_stored_value(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);

            step(cx, ZoomStep::In);
            step(cx, ZoomStep::Out);
            after_debounce(cx, &rt);

            assert_eq!(settings.write_log().len(), 0);
        }

        #[gpui::test]
        fn failed_write_raises_error_toast(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);
            settings.fail_writes(true);

            step(cx, ZoomStep::In);
            after_debounce(cx, &rt);

            let kinds: Vec<ToastKind> = cx.update(|cx| {
                cx.global::<Toasts>()
                    .items()
                    .iter()
                    .map(|toast| toast.kind)
                    .collect()
            });
            assert_eq!(kinds, vec![ToastKind::Error]);
        }
    }

    mod quit_flush {
        use super::*;

        #[gpui::test]
        fn writes_pending_value(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);
            step(cx, ZoomStep::In);

            flush(cx, &rt);

            assert_eq!(
                (puts(&settings), stored_percent(&settings).as_deref()),
                (1, Some("110"))
            );
        }

        #[gpui::test]
        fn flushed_value_is_not_written_again_after_debounce(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);
            step(cx, ZoomStep::In);
            flush(cx, &rt);

            after_debounce(cx, &rt);

            assert_eq!(puts(&settings), 1);
        }

        #[gpui::test]
        fn writes_nothing_when_nothing_unsaved(cx: &mut TestAppContext) {
            let rt = runtime();
            let settings = installed(cx, &rt);
            step(cx, ZoomStep::In);
            after_debounce(cx, &rt);

            flush(cx, &rt);

            assert_eq!(puts(&settings), 1);
        }
    }

    #[gpui::test]
    fn reset_returns_to_default_percent(cx: &mut TestAppContext) {
        let rt = runtime();
        let _settings = installed(cx, &rt);

        step(cx, ZoomStep::In);
        step(cx, ZoomStep::In);
        step(cx, ZoomStep::Reset);

        assert_eq!(live_percent(cx), 100);
    }
}
