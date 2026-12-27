use forge_components::ActivePresentation;
use forge_components::{ForgePalette, error_row, tr};
use gpui::{AnyElement, App, Global, IntoElement};

use forge_ui_base::RepoFailure;

pub struct ServerUnavailable(pub RepoFailure);

impl Global for ServerUnavailable {}

pub fn unavailable_banner(cx: &App, palette: &ForgePalette) -> Option<AnyElement> {
    let density = cx.density();
    let reason = cx.try_global::<ServerUnavailable>()?;
    Some(
        error_row(
            tr!("server_unavailable_banner", reason = reason.0.text()),
            palette,
            density,
            cx,
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::install_presentation;
    use forge_components::ActivePresentation;

    fn banner_shown(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| unavailable_banner(cx, &cx.palette()).is_some())
    }

    #[gpui::test]
    fn banner_hidden_without_startup_failure(cx: &mut TestAppContext) {
        install_presentation(cx);

        assert!(!banner_shown(cx));
    }

    #[gpui::test]
    fn banner_shown_once_startup_failure_recorded(cx: &mut TestAppContext) {
        install_presentation(cx);

        cx.update(|cx| cx.set_global(ServerUnavailable(RepoFailure::operation("port in use"))));

        assert!(banner_shown(cx));
    }
}
