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
