use std::sync::Arc;

use forge_storage::OverlayId;
use gpui::Context;

use super::{OverlayProblem, OverlaysView};
use forge_host::audio_routing::{assign_receiver, current_receiver};
use forge_ui_base::RepoFailure;

impl OverlaysView {
    pub(super) fn load_receiver(&mut self, cx: &mut Context<Self>) {
        let settings = Arc::clone(&self.handles.settings_repo);
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move { current_receiver(settings.as_ref()).await },
            |this, destination, cx| this.apply_receiver(destination, cx),
            cx,
        );
    }

    pub(super) fn apply_receiver(
        &mut self,
        destination: Option<OverlayId>,
        cx: &mut Context<Self>,
    ) {
        self.receiver = destination;
        if let Some(panel) = self.panel_view() {
            let on = {
                let id = panel.read(cx).overlay_id();
                self.receiver.as_ref() == Some(id)
            };
            panel.update(cx, |panel, cx| panel.set_receiver(on, cx));
        }
        cx.notify();
    }

    pub(super) fn set_receiver(&mut self, id: OverlayId, on: bool, cx: &mut Context<Self>) {
        let next = if on {
            Some(id)
        } else if self.receiver.as_ref() == Some(&id) {
            None
        } else {
            return;
        };
        let previous = self.receiver.clone();
        self.apply_receiver(next.clone(), cx);

        let settings = Arc::clone(&self.handles.settings_repo);
        let router = Arc::clone(&self.handles.audio_router);
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move {
                assign_receiver(settings.as_ref(), &router, next.as_ref())
                    .await
                    .map_err(RepoFailure::from)
            },
            move |this, result: Result<(), RepoFailure>, cx| {
                if let Err(message) = result {
                    this.apply_receiver(previous, cx);
                    this.report(OverlayProblem::ReceiverNotSaved(message), cx);
                }
            },
            cx,
        );
    }
}
