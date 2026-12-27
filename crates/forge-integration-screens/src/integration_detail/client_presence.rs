use std::sync::Arc;

use forge_host::BuiltinRegistry;
use gpui::Context;

use super::{IntegrationClientRetired, IntegrationDetail};

impl IntegrationDetail {
    pub fn follow_registry(&mut self, registry: BuiltinRegistry, cx: &mut Context<Self>) {
        let mut changes = registry.changes();
        self.background._registry_bridge = Some(cx.spawn(async move |this, cx| {
            loop {
                let alive = this.update(cx, |this, cx| this.check_registered_client(&registry, cx));
                if alive.is_err() || !changes.changed().await {
                    break;
                }
            }
        }));
    }

    fn check_registered_client(&mut self, registry: &BuiltinRegistry, cx: &mut Context<Self>) {
        if self.sign_in.client_retired || self.holds_registered_client(registry) {
            return;
        }
        self.sign_in.client_retired = true;
        if self.sign_in.setup.is_none() {
            cx.emit(IntegrationClientRetired);
        }
    }

    fn holds_registered_client(&self, registry: &BuiltinRegistry) -> bool {
        registry.get(self.ports.status.id()).is_some_and(|object| {
            Arc::as_ptr(&object.status).cast::<()>() == Arc::as_ptr(&self.ports.status).cast::<()>()
        })
    }

    pub(super) fn leave_setup(&mut self, cx: &mut Context<Self>) {
        self.close_setup(cx);
        if self.sign_in.client_retired {
            cx.emit(IntegrationClientRetired);
        }
    }
}
