use gpui::{AppContext, Context, Entity};

use crate::app::footer::Footer;
use crate::app::runtime_status::RuntimeStatus;
use crate::app::shell::AppShell;
use crate::app::sidebar::SidebarNav;
use crate::app::titlebar::TitleBar;
use crate::audience::event_loss::EventLoss;
use crate::integration_presence::integration_lifecycle::IntegrationLifecycle;
use crate::integrations::platforms::PlatformConnectivity;
use crate::ui_base::awake_state::AwakeState;
use crate::ui_base::navigation::Screen;

pub(crate) struct Chrome {
    pub(crate) titlebar: Entity<TitleBar>,
    pub(crate) sidebar: Entity<SidebarNav>,
    pub(crate) footer: Entity<Footer>,
}

impl Chrome {
    pub(crate) fn new(
        status: Entity<RuntimeStatus>,
        connectivity: Entity<PlatformConnectivity>,
        event_loss: Entity<EventLoss>,
        awake: Entity<AwakeState>,
        lifecycle: Entity<IntegrationLifecycle>,
        current: Screen,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let titlebar = cx.new(TitleBar::new);
        let sidebar =
            cx.new(|cx| SidebarNav::new(current, connectivity.clone(), lifecycle.clone(), cx));
        let footer =
            cx.new(|cx| Footer::new(status, connectivity, event_loss, awake, lifecycle, cx));
        Self {
            titlebar,
            sidebar,
            footer,
        }
    }
}
