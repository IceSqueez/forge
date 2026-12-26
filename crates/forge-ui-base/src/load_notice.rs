use forge_components::{
    Density, ForgePalette, Spacing, empty_state, error_row_with_retry, failure_with_retry, spacing,
    tr,
};
use gpui::{
    AnyElement, App, ClickEvent, IntoElement, ParentElement, SharedString, Styled, Window, div,
};

use crate::async_bridge::Loadable;

pub enum NoticeWidth {
    Pane,
    NarrowColumn,
}

pub struct LoadNotice {
    pub id: &'static str,
    pub loading: String,
    pub width: NoticeWidth,
}

pub fn load_notice<T>(
    load: &Loadable<T>,
    notice: LoadNotice,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    let LoadNotice { id, loading, width } = notice;
    match load {
        Loadable::Loaded(_) => None,
        Loadable::Loading => Some(
            empty_state(SharedString::from(loading), palette)
                .loading()
                .density(density)
                .into_any_element(),
        ),
        Loadable::Failed(failure) => {
            let reason = failure.text();
            let message = tr!("load_notice_failed", reason = reason.as_str());
            Some(match width {
                NoticeWidth::Pane => div()
                    .w_full()
                    .p(spacing(Spacing::Md, density))
                    .child(error_row_with_retry(
                        id, message, palette, on_retry, density, cx,
                    ))
                    .into_any_element(),
                NoticeWidth::NarrowColumn => div()
                    .w_full()
                    .p(spacing(Spacing::Xs, density))
                    .child(failure_with_retry(
                        id, &message, palette, on_retry, density, cx,
                    ))
                    .into_any_element(),
            })
        }
    }
}
