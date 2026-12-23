use forge_components::Density;
use std::collections::HashSet;

use forge_components::{ForgePalette, integration_inactive_badge, tr};
use forge_events::DONATION_RECEIVED_KIND;
use forge_platform_core::IntegrationCategory;
use forge_types::IntegrationId;
use gpui::{App, Context, Entity, IntoElement, Subscription};

use crate::integration_presence::integration_lifecycle::IntegrationLifecycle;
use crate::shared::integration_names::integration_name;
use forge_host::integration_catalog::declarations;
use forge_host::integrations::BuiltinObject;
use forge_runtime::IntegrationSupervisor;

#[derive(Clone)]
pub(crate) struct IntegrationSwitch {
    lifecycle: Entity<IntegrationLifecycle>,
    supervisor: IntegrationSupervisor<BuiltinObject>,
}

pub(crate) struct SwitchWatch {
    switch: IntegrationSwitch,
    off: HashSet<IntegrationId>,
    failed: HashSet<IntegrationId>,
    _observer: Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClosedGate {
    SwitchedOff(IntegrationId),
    Failed(IntegrationId),
}

impl ClosedGate {
    pub(crate) fn owner(&self) -> &IntegrationId {
        match self {
            ClosedGate::SwitchedOff(owner) | ClosedGate::Failed(owner) => owner,
        }
    }
}

impl IntegrationSwitch {
    pub(crate) fn new(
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

    pub(crate) fn watch<V: 'static>(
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
    pub(crate) fn replace(&mut self, off: HashSet<IntegrationId>, cx: &App) {
        self.off = off;
        self.sync_failed(cx);
    }

    fn sync_failed(&mut self, cx: &App) {
        self.failed = self.switch.lifecycle.read(cx).failed();
    }

    pub(crate) fn failed(&self) -> &HashSet<IntegrationId> {
        &self.failed
    }

    pub(crate) fn failed_owner<'a>(
        &self,
        owner: Option<&'a IntegrationId>,
    ) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.failed.contains(*id))
    }

    pub(crate) fn off(&self) -> &HashSet<IntegrationId> {
        &self.off
    }

    pub(crate) fn switch(&self) -> IntegrationSwitch {
        self.switch.clone()
    }

    pub(crate) fn off_owner<'a>(
        &self,
        owner: Option<&'a IntegrationId>,
    ) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.off.contains(*id))
    }

    pub(crate) fn uncovered_category(&self, kind_id: &str) -> Option<IntegrationCategory> {
        let category = required_category(kind_id)?;
        let mut providers = declarations()
            .into_iter()
            .filter(|declaration| declaration.category == category);
        providers
            .all(|declaration| self.off.contains(&declaration.id))
            .then_some(category)
    }

    pub(crate) fn is_off(&self, id: &IntegrationId) -> bool {
        self.off.contains(id)
    }

    pub(crate) fn enable(&self, id: &IntegrationId) {
        self.switch.enable(id);
    }
}

pub(crate) fn inactive_badge(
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

pub(crate) fn category_inactive_badge(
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
