use std::mem::discriminant;

use forge_components::{BreadcrumbCrumb, tr};
use forge_platform_core::IntegrationCategory;
use gpui::{ClickEvent, Context, ElementId, EventEmitter};

use crate::integration_catalog::core_features;
use forge_ui_base::NavRequested;
use forge_ui_base::Screen;

const WHOLE_HUB_ID: &str = "hub-crumb";

pub fn core_category(screen: &Screen) -> Option<IntegrationCategory> {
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

pub fn hub_crumb<V: EventEmitter<NavRequested>>(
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

#[cfg(test)]
mod tests {
    use forge_components::{ActivePresentation, breadcrumb};
    use gpui::{IntoElement, Render, TestAppContext, Window, div, prelude::*};
    use rstest::rstest;

    use super::*;
    use crate::test_support::hub_crumb_targets;
    use forge_ui_base::TtsSection;

    #[rstest]
    #[case::soundboard(Screen::Soundboard, Some(IntegrationCategory::AUDIO))]
    #[case::server(Screen::Server, Some(IntegrationCategory::TOOLS))]
    #[case::tts_section(
        Screen::Tts(Some(TtsSection::Filters)),
        Some(IntegrationCategory::AUDIO)
    )]
    #[case::home(Screen::Home, None)]
    #[case::integrations_hub(Screen::Integrations(None), None)]
    fn core_category_maps_screen_to_hub_category(
        #[case] screen: Screen,
        #[case] expected: Option<IntegrationCategory>,
    ) {
        assert_eq!(core_category(&screen), expected);
    }

    struct CrumbHost {
        category: Option<IntegrationCategory>,
    }

    impl EventEmitter<NavRequested> for CrumbHost {}

    impl Render for CrumbHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = cx.palette();
            div()
                .size_full()
                .child(breadcrumb(vec![hub_crumb(self.category, cx)], &palette))
        }
    }

    #[rstest]
    #[case::category(Some(IntegrationCategory::AUDIO))]
    #[case::uncategorised(None)]
    fn crumb_click_opens_hub_on_crumb_category(#[case] category: Option<IntegrationCategory>) {
        let mut cx = TestAppContext::single();

        let screens = hub_crumb_targets(&mut cx, category, |_, _| CrumbHost { category });

        assert_eq!(screens, vec![Screen::Integrations(category)]);
    }
}
