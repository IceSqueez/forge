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

#[cfg(test)]
mod tests {
    use forge_overlay_delivery::MaterializePass;
    use rstest::rstest;

    use super::OverlayBuildFailure;

    fn pass(
        materialized: usize,
        unavailable: usize,
        failed: usize,
    ) -> Result<MaterializePass, String> {
        Ok(MaterializePass {
            materialized,
            unavailable,
            failed,
        })
    }

    mod from_outcome {
        use super::*;

        #[rstest]
        #[case::empty_pass(pass(0, 0, 0))]
        #[case::all_materialized(pass(4, 0, 0))]
        #[case::some_unavailable(pass(2, 3, 0))]
        fn returns_none_without_failed_pages(#[case] outcome: Result<MaterializePass, String>) {
            assert!(OverlayBuildFailure::from_outcome(&outcome).is_none());
        }

        #[rstest]
        #[case::one_failed(pass(0, 0, 1), 1)]
        #[case::three_failed_among_others(pass(5, 1, 3), 3)]
        fn counts_failed_pages(
            #[case] outcome: Result<MaterializePass, String>,
            #[case] expected: usize,
        ) {
            assert!(matches!(
                OverlayBuildFailure::from_outcome(&outcome),
                Some(OverlayBuildFailure::Pages(failed)) if failed == expected
            ));
        }

        #[test]
        fn carries_error_text_when_pass_could_not_run() {
            let outcome: Result<MaterializePass, String> =
                Err("overlay root is missing".to_owned());

            assert!(matches!(
                OverlayBuildFailure::from_outcome(&outcome),
                Some(OverlayBuildFailure::Pass(reason)) if reason.to_string() == "overlay root is missing"
            ));
        }
    }
}
