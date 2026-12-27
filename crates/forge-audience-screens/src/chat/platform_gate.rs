use super::viewer_drawer::ViewerDrawer;
use super::{ChatView, PlatformFilter};
use forge_integration_lifecycle::LifecycleState;
use forge_integration_presence::IntegrationLifecycle;
use forge_platform_core::IntegrationAccountRoles;
use forge_types::PlatformId;
use gpui::{App, Context, Entity};
use std::sync::Arc;

pub(crate) fn platform_switched_on(
    lifecycle: Option<&IntegrationLifecycle>,
    platform: PlatformId,
) -> bool {
    lifecycle.is_none_or(|lifecycle| lifecycle.is_on(&platform.integration_id()))
}

pub(crate) fn platform_is_running(
    lifecycle: Option<&IntegrationLifecycle>,
    platform: PlatformId,
) -> bool {
    lifecycle.is_none_or(|lifecycle| {
        lifecycle.state_of(&platform.integration_id()) == LifecycleState::Running
    })
}

impl ChatView {
    #[must_use]
    pub fn with_lifecycle(
        mut self,
        lifecycle: Entity<IntegrationLifecycle>,
        cx: &mut Context<Self>,
    ) -> Self {
        self.subscriptions._lifecycle_obs = Some(cx.observe(&lifecycle, |this, _, cx| {
            this.on_lifecycle_changed(cx);
        }));
        self.composer.update(cx, |composer, cx| {
            composer.set_lifecycle(lifecycle.clone(), cx);
        });
        self.drawer
            .update(cx, |drawer, _| drawer.set_lifecycle(lifecycle.clone()));
        self.lifecycle = Some(lifecycle);
        self.on_lifecycle_changed(cx);
        self
    }

    #[must_use]
    pub fn with_chat_bus(self, bus: Arc<forge_bus::EventBus>, cx: &mut Context<Self>) -> Self {
        self.composer
            .update(cx, |composer, cx| composer.set_bus(bus, cx));
        self
    }

    #[must_use]
    pub fn with_account_roles(
        self,
        roles: Option<Arc<dyn IntegrationAccountRoles>>,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(roles) = roles {
            self.composer.update(cx, |composer, cx| {
                composer.set_account_roles(roles.as_ref(), cx)
            });
        }
        self
    }

    fn platform_enabled(&self, platform: PlatformId, cx: &App) -> bool {
        platform_switched_on(self.lifecycle.as_ref().map(|l| l.read(cx)), platform)
    }

    pub(crate) fn filter_offered(&self, filter: PlatformFilter, cx: &App) -> bool {
        match filter {
            PlatformFilter::All => true,
            PlatformFilter::Single(platform) => self.platform_enabled(platform, cx),
        }
    }

    fn on_lifecycle_changed(&mut self, cx: &mut Context<Self>) {
        let filter = self.timeline.read(cx).platform_filter;
        if !self.filter_offered(filter, cx) {
            self.timeline.update(cx, |timeline, cx| {
                timeline.set_platform_filter(PlatformFilter::All, cx)
            });
        }
        self.drawer
            .update(cx, |drawer, cx| drawer.request_selected_follow(cx));
        self.connect_restrictions(cx);
        cx.notify();
    }
}

impl ViewerDrawer {
    pub(super) fn platform_running(&self, platform: PlatformId, cx: &App) -> bool {
        platform_is_running(self.lifecycle.as_ref().map(|l| l.read(cx)), platform)
    }
}
