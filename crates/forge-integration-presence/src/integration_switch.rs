use forge_components::Density;
use std::collections::HashSet;

use forge_components::{ForgePalette, integration_inactive_badge, tr};
use forge_events::DONATION_RECEIVED_KIND;
use forge_platform_core::IntegrationCategory;
use forge_types::IntegrationId;
use gpui::{App, Context, Entity, IntoElement, Subscription};

use crate::integration_lifecycle::IntegrationLifecycle;
use forge_host::integration_catalog::declarations;
use forge_host::integrations::BuiltinObject;
use forge_integration_lifecycle::IntegrationSupervisor;
use forge_ui_base::integration_name;

#[derive(Clone)]
pub struct IntegrationSwitch {
    lifecycle: Entity<IntegrationLifecycle>,
    supervisor: IntegrationSupervisor<BuiltinObject>,
}

pub struct SwitchWatch {
    switch: IntegrationSwitch,
    off: HashSet<IntegrationId>,
    failed: HashSet<IntegrationId>,
    _observer: Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosedGate {
    SwitchedOff(IntegrationId),
    Failed(IntegrationId),
}

impl ClosedGate {
    pub fn owner(&self) -> &IntegrationId {
        match self {
            ClosedGate::SwitchedOff(owner) | ClosedGate::Failed(owner) => owner,
        }
    }
}

impl IntegrationSwitch {
    pub fn new(
        lifecycle: Entity<IntegrationLifecycle>,
        supervisor: IntegrationSupervisor<BuiltinObject>,
    ) -> Self {
        Self {
            lifecycle,
            supervisor,
        }
    }

    fn enable(&self, id: &IntegrationId) {
        if let Some(slot) = self.supervisor.slot(id) {
            slot.request_enable();
        }
    }

    pub fn watch<V: 'static>(
        self,
        cx: &mut Context<V>,
        apply: impl Fn(&mut V, HashSet<IntegrationId>, &mut Context<V>) + 'static,
    ) -> SwitchWatch {
        let off = self.lifecycle.read(cx).switched_off();
        let failed = self.lifecycle.read(cx).failed();
        let observer = cx.observe(&self.lifecycle, move |view, lifecycle, cx| {
            let off = lifecycle.read(cx).switched_off();
            apply(view, off, cx);
            cx.notify();
        });
        SwitchWatch {
            switch: self,
            off,
            failed,
            _observer: observer,
        }
    }
}

impl SwitchWatch {
    pub fn replace(&mut self, off: HashSet<IntegrationId>, cx: &App) {
        self.off = off;
        self.sync_failed(cx);
    }

    fn sync_failed(&mut self, cx: &App) {
        self.failed = self.switch.lifecycle.read(cx).failed();
    }

    pub fn failed(&self) -> &HashSet<IntegrationId> {
        &self.failed
    }

    pub fn failed_owner<'a>(&self, owner: Option<&'a IntegrationId>) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.failed.contains(*id))
    }

    pub fn off(&self) -> &HashSet<IntegrationId> {
        &self.off
    }

    pub fn switch(&self) -> IntegrationSwitch {
        self.switch.clone()
    }

    pub fn off_owner<'a>(&self, owner: Option<&'a IntegrationId>) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.off.contains(*id))
    }

    pub fn uncovered_category(&self, kind_id: &str) -> Option<IntegrationCategory> {
        let category = required_category(kind_id)?;
        let mut providers = declarations()
            .into_iter()
            .filter(|declaration| declaration.category == category);
        providers
            .all(|declaration| self.off.contains(&declaration.id))
            .then_some(category)
    }

    pub fn is_off(&self, id: &IntegrationId) -> bool {
        self.off.contains(id)
    }

    pub fn enable(&self, id: &IntegrationId) {
        self.switch.enable(id);
    }
}

pub fn inactive_badge(
    owner: &IntegrationId,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    integration_inactive_badge(
        tr!(
            "integration_inactive_badge",
            name = integration_name(owner).to_string()
        ),
        palette,
        density,
        cx,
    )
}

fn required_category(kind_id: &str) -> Option<IntegrationCategory> {
    (kind_id == DONATION_RECEIVED_KIND).then_some(IntegrationCategory::DONATIONS)
}

pub(crate) fn category_members(kind_id: &str) -> Vec<IntegrationId> {
    let Some(category) = required_category(kind_id) else {
        return Vec::new();
    };
    declarations()
        .into_iter()
        .filter(|declaration| declaration.category == category)
        .map(|declaration| declaration.id)
        .collect()
}

pub fn category_inactive_badge(
    category: IntegrationCategory,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    integration_inactive_badge(
        tr!(
            "integration_inactive_category_badge",
            category = tr!(category.label_key())
        ),
        palette,
        density,
        cx,
    )
}
