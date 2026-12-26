use forge_components::STICKY_TOAST;
use std::fmt::Display;

use forge_components::{ToastKind, tr};
use forge_overlay_delivery::MaterializePass;
use gpui::App;

use forge_components::PushToast;

use forge_ui_base::RepoFailure;

pub enum OverlayBuildFailure {
    Pages(usize),
    Pass(RepoFailure),
}

impl OverlayBuildFailure {
    pub fn from_outcome<E: Display>(outcome: &Result<MaterializePass, E>) -> Option<Self> {
        match outcome {
            Ok(pass) if pass.failed > 0 => Some(Self::Pages(pass.failed)),
            Ok(_) => None,
            Err(error) => Some(Self::Pass(RepoFailure::operation(error))),
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Pages(failed) => tr!(
                "overlays_toast_build_failed_pages",
                count = i64::try_from(*failed).unwrap_or(i64::MAX)
            ),
            Self::Pass(reason) => {
                tr!("overlays_toast_build_failed_pass", reason = reason.text())
            }
        }
    }

    pub fn raise(&self, cx: &mut App) {
        cx.push_toast_full(ToastKind::Error, self.message(), None, None, STICKY_TOAST);
    }
}
