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
        self.announce_retirement(cx);
    }

    pub(super) fn announce_retirement(&self, cx: &mut Context<Self>) -> bool {
        let due =
            self.sign_in.client_retired && self.sign_in.setup.is_none() && !self.live.signing_out;
        if due {
            cx.emit(IntegrationClientRetired);
        }
        due
    }

    fn holds_registered_client(&self, registry: &BuiltinRegistry) -> bool {
        registry.get(self.ports.status.id()).is_some_and(|object| {
            Arc::as_ptr(&object.status).cast::<()>() == Arc::as_ptr(&self.ports.status).cast::<()>()
        })
    }

    pub(super) fn leave_setup(&mut self, cx: &mut Context<Self>) {
        self.close_setup(cx);
        self.announce_retirement(cx);
    }
}
