use forge_overlay::{BEHAVIOR_FILE, DeliveryDisposition};
use forge_storage::OverlayDefinition;
use gpui::Context;

use super::OverlaysView;

const OWN_TIMERS: [&str; 2] = ["setTimeout", "setInterval"];

fn times_own_hide(behavior: &str) -> bool {
    OWN_TIMERS.iter().any(|timer| behavior.contains(timer))
}

impl OverlaysView {
    pub(super) fn probe_hide_timing(
        &mut self,
        definition: &OverlayDefinition,
        cx: &mut Context<Self>,
    ) {
        let ticket = self.editor.hide_probe_gen.next();
        let queues = self
            .handles
            .kinds
            .get(&definition.kind_id)
            .is_some_and(|descriptor| {
                descriptor.delivery_disposition() == DeliveryDisposition::Transient
            });
        let owned = definition
            .source_overrides
            .iter()
            .any(|file| file == BEHAVIOR_FILE);
        if !queues || !owned {
            self.apply_hide_timing(ticket, false, cx);
            return;
        }

        let service = self.handles.service.clone();
        let id = definition.id.clone();
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move {
                match service.read_source(&id, BEHAVIOR_FILE).await {
                    Ok(Some(behavior)) => times_own_hide(&behavior),
                    Ok(None) => false,
                    Err(error) => {
                        tracing::warn!(overlay = %id, %error, "overlay behavior file unreadable for the hide-timing check");
                        false
                    }
                }
            },
            move |this, flagged, cx| this.apply_hide_timing(ticket, flagged, cx),
            cx,
        );
    }

    fn apply_hide_timing(&mut self, ticket: u64, flagged: bool, cx: &mut Context<Self>) {
        if !self.editor.hide_probe_gen.is_current(ticket) {
            return;
        }
        if let Some(panel) = self.panel_view() {
            panel.update(cx, |panel, cx| panel.set_hides_itself(flagged, cx));
        }
    }
}
