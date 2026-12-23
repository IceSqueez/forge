use std::mem::discriminant;

use forge_components::{BreadcrumbCrumb, tr};
use forge_platform_core::IntegrationCategory;
use gpui::{ClickEvent, Context, ElementId, EventEmitter};

use crate::integration_presence::integration_catalog::core_features;
use crate::ui_base::navigation::NavRequested;
use crate::ui_base::navigation::Screen;

const WHOLE_HUB_ID: &str = "hub-crumb";

pub(crate) fn core_category(screen: &Screen) -> Option<IntegrationCategory> {
    core_features()
        .into_iter()
        .find(|feature| discriminant(&feature.screen) == discriminant(screen))
        .map(|feature| feature.category)
}

pub(crate) fn hub_crumb_id(category: Option<IntegrationCategory>) -> String {
    match category {
        Some(category) => format!("{WHOLE_HUB_ID}-{}", category.key()),
        None => WHOLE_HUB_ID.to_owned(),
    }
}

pub(crate) fn hub_crumb<V: EventEmitter<NavRequested>>(
    category: Option<IntegrationCategory>,
    cx: &mut Context<V>,
) -> BreadcrumbCrumb {
    let label = match category {
        Some(category) => tr!(category.label_key()),
        None => tr!("integrations_breadcrumb"),
    };
    BreadcrumbCrumb::link(
        label,
        ElementId::Name(hub_crumb_id(category).into()),
        cx.listener(move |_, _: &ClickEvent, _, cx| {
            cx.emit(NavRequested(Screen::Integrations(category)));
        }),
    )
}
