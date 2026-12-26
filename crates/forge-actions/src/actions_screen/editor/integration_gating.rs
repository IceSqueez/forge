use super::*;
use forge_components::{ActivePresentation, integration_disabled_notice};
use forge_integration_presence::{ClosedGate, IntegrationSwitch};
use forge_types::IntegrationId;
use forge_ui_base::integration_name;

impl ActionEditor {
    pub(in crate::actions_screen) fn attach_integration_switch(
        &mut self,
        switch: IntegrationSwitch,
        cx: &mut Context<Self>,
    ) {
        self.integrations = Some(switch.watch(cx, |this: &mut Self, off, cx| {
            if let Some(integrations) = &mut this.integrations {
                integrations.replace(off, cx);
            }
            this.recompute_step_health();
        }));
        self.recompute_step_health();
    }

    fn switched_off_step_owner(&self, step: &SubActionStep) -> Option<IntegrationId> {
        if !step.enabled {
            return None;
        }
        let integrations = self.integrations.as_ref()?;
        integrations
            .off_owner(
                self.deps
                    .sub_action_registry
                    .owning_integration(&step.kind_id),
            )
            .cloned()
    }

    fn failed_step_owner(&self, step: &SubActionStep) -> Option<IntegrationId> {
        if !step.enabled {
            return None;
        }
        let integrations = self.integrations.as_ref()?;
        integrations
            .failed_owner(
                self.deps
                    .sub_action_registry
                    .owning_integration(&step.kind_id),
            )
            .cloned()
    }

    pub(super) fn closed_step_gate(&self, step: &SubActionStep) -> Option<ClosedGate> {
        if let Some(owner) = self.switched_off_step_owner(step) {
            return Some(ClosedGate::SwitchedOff(owner));
        }
        self.failed_step_owner(step).map(ClosedGate::Failed)
    }

    pub(super) fn uncovered_trigger_category(
        &self,
        kind_id: &str,
    ) -> Option<forge_platform_core::IntegrationCategory> {
        self.integrations.as_ref()?.uncovered_category(kind_id)
    }

    pub(super) fn switched_off_trigger_owner(&self, kind_id: &str) -> Option<IntegrationId> {
        let integrations = self.integrations.as_ref()?;
        integrations
            .off_owner(self.deps.trigger_registry.owning_integration(kind_id))
            .cloned()
    }

    fn enable_integration(&mut self, owner: &IntegrationId, cx: &mut Context<Self>) {
        if let Some(integrations) = &self.integrations {
            integrations.enable(owner);
        }
        cx.notify();
    }

    pub(super) fn render_closed_gate_notice(
        &self,
        gate: &ClosedGate,
        id: SharedString,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = gate.owner().clone();
        let name = integration_name(&owner).to_string();
        let (message, action_label) = match gate {
            ClosedGate::SwitchedOff(_) => (
                div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(tr!(
                        "action_editor_step_disabled_prefix",
                        name = name.clone()
                    ))
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_color(palette.danger)
                            .child(tr!("integration_disable_reason")),
                    ),
                tr!("integration_disabled_enable", name = name),
            ),
            ClosedGate::Failed(_) => (
                div()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(tr!("action_editor_step_failed_notice", name = name)),
                tr!("integration_retry"),
            ),
        };
        integration_disabled_notice(id, message, action_label, palette)
            .on_enable(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.enable_integration(&owner, cx)),
            )
            .into_any_element()
    }
}
