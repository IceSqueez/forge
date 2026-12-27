use forge_components::{Icon, ToastAction, ToastData, ToastKind, tr};
use forge_update::{ApplyMode, DownloadProgress};
use gpui::{App, WeakEntity};

use crate::update_flow::{DownloadOrigin, UpdateCandidate, UpdateFailure, UpdateFlow, UpdateStage};
use crate::update_progress::download_readout;

const QUEUE_ASSIGNED_ID: u64 = 0;
const PREPARING_PROGRESS: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateCommand {
    OpenReleasePage,
    Restart,
    Retry,
}

#[derive(Debug, Clone, PartialEq)]
struct ToastButton {
    label: String,
    command: UpdateCommand,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UpdateToast {
    kind: ToastKind,
    message: String,
    icon: Option<Icon>,
    progress: Option<f32>,
    primary: Option<ToastButton>,
    secondary: Option<ToastButton>,
}

fn button(label: String, command: UpdateCommand) -> Option<ToastButton> {
    Some(ToastButton { label, command })
}

fn offered(candidate: &UpdateCandidate) -> UpdateToast {
    UpdateToast {
        kind: ToastKind::Info,
        message: tr!(
            "update_toast_available",
            version = candidate.version.as_str()
        ),
        icon: Some(Icon::Sparkles),
        progress: None,
        primary: button(
            tr!("update_toast_open_action"),
            UpdateCommand::OpenReleasePage,
        ),
        secondary: None,
    }
}

fn downloading(candidate: &UpdateCandidate, progress: DownloadProgress) -> UpdateToast {
    let readout = download_readout(progress);
    UpdateToast {
        kind: ToastKind::Info,
        message: tr!(
            "update_toast_downloading",
            version = candidate.version.as_str(),
            amount = readout.amount
        ),
        icon: Some(Icon::Sparkles),
        progress: readout.fraction,
        primary: None,
        secondary: None,
    }
}

fn failure_message(failure: UpdateFailure, version: &str) -> String {
    match failure {
        UpdateFailure::Download => tr!("update_toast_download_failed", version = version),
        UpdateFailure::Unverified => tr!("update_toast_unverified", version = version),
        UpdateFailure::Handoff => tr!("update_toast_handoff_failed", version = version),
    }
}

pub(crate) fn update_toast(stage: &UpdateStage) -> Option<UpdateToast> {
    match stage {
        UpdateStage::Idle
        | UpdateStage::Downloading {
            origin: DownloadOrigin::Automatic,
            ..
        } => None,
        UpdateStage::Downloading {
            candidate,
            progress,
            origin: DownloadOrigin::Requested,
        } => Some(downloading(candidate, *progress)),
        UpdateStage::Offered(candidate) => Some(offered(candidate)),
        UpdateStage::Ready { candidate, .. } => Some(UpdateToast {
            kind: ToastKind::Info,
            message: tr!("update_toast_ready", version = candidate.version.as_str()),
            icon: Some(Icon::Sparkles),
            progress: None,
            primary: button(tr!("update_toast_restart_action"), UpdateCommand::Restart),
            secondary: None,
        }),
        UpdateStage::Failed {
            candidate, failure, ..
        } => Some(UpdateToast {
            kind: ToastKind::Error,
            message: failure_message(*failure, &candidate.version),
            icon: None,
            progress: None,
            primary: button(tr!("update_toast_retry_action"), UpdateCommand::Retry),
            secondary: button(
                tr!("update_toast_open_action"),
                UpdateCommand::OpenReleasePage,
            ),
        }),
        UpdateStage::HandingOff { candidate, .. } => Some(UpdateToast {
            kind: ToastKind::Info,
            message: tr!(
                "update_toast_preparing",
                version = candidate.version.as_str()
            ),
            icon: Some(Icon::Sparkles),
            progress: Some(PREPARING_PROGRESS),
            primary: None,
            secondary: None,
        }),
        UpdateStage::WaitingForTransfer { candidate, .. } => Some(UpdateToast {
            kind: ToastKind::Info,
            message: tr!(
                "update_toast_waiting_for_transfer",
                version = candidate.version.as_str()
            ),
            icon: Some(Icon::Sparkles),
            progress: Some(PREPARING_PROGRESS),
            primary: None,
            secondary: None,
        }),
        UpdateStage::HandedOff { candidate, mode } => {
            (*mode == ApplyMode::Restart).then(|| UpdateToast {
                kind: ToastKind::Info,
                message: tr!(
                    "update_toast_restarting",
                    version = candidate.version.as_str()
                ),
                icon: Some(Icon::Sparkles),
                progress: None,
                primary: None,
                secondary: None,
            })
        }
    }
}

pub(crate) fn toast_data(
    toast: UpdateToast,
    flow: WeakEntity<UpdateFlow>,
    run: fn(&WeakEntity<UpdateFlow>, UpdateCommand, &mut App),
) -> ToastData {
    let action = |button: ToastButton| {
        let flow = flow.clone();
        ToastAction::new(button.label, move |_window, cx: &mut App| {
            run(&flow, button.command, cx);
        })
    };
    let mut data = ToastData::new(QUEUE_ASSIGNED_ID, toast.kind, toast.message);
    data.icon = toast.icon;
    data.progress = toast.progress;
    data.action = toast.primary.map(action);
    data.secondary_action = toast.secondary.map(action);
    data
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use forge_storage::Language;
    use forge_update::{Artifact, InstallLayout, Sha256Digest, StagedArtifact, UpdatableInstall};

    use super::*;
    use crate::test_support::install_language;
    use crate::update_flow::InstallTarget;

    const VERSION: &str = "0.9.0";

    fn candidate(installable: bool) -> UpdateCandidate {
        UpdateCandidate {
            version: VERSION.to_owned(),
            release_page: "https://example.invalid/releases/v0.9.0".to_owned(),
            install: installable.then(|| InstallTarget {
                install: UpdatableInstall {
                    layout: InstallLayout::LinuxAppImage,
                    target: PathBuf::from("/opt/forge/forge.AppImage"),
                },
                artifact: Artifact {
                    platform: "linux-x64".to_owned(),
                    kind: "appimage".to_owned(),
                    name: "forge.AppImage".to_owned(),
                    url: "https://example.invalid/forge.AppImage".to_owned(),
                    sha256: Sha256Digest::of(b"forge"),
                    size: 100,
                },
            }),
        }
    }

    fn staged() -> StagedArtifact {
        StagedArtifact {
            path: PathBuf::from("/opt/forge/staged"),
            size: 100,
        }
    }

    fn commands(toast: &UpdateToast) -> (Option<UpdateCommand>, Option<UpdateCommand>) {
        (
            toast.primary.as_ref().map(|b| b.command),
            toast.secondary.as_ref().map(|b| b.command),
        )
    }

    fn failed(failure: UpdateFailure) -> UpdateStage {
        UpdateStage::Failed {
            candidate: candidate(true),
            failure,
            staged: None,
        }
    }

    fn ready() -> UpdateStage {
        UpdateStage::Ready {
            candidate: candidate(true),
            staged: staged(),
        }
    }

    fn handing_off(mode: ApplyMode) -> UpdateToast {
        update_toast(&UpdateStage::HandingOff {
            candidate: candidate(true),
            staged: staged(),
            mode,
        })
        .expect("handoff toast")
    }

    fn failure_toasts(lang: Language) -> Vec<UpdateToast> {
        install_language(lang);
        [
            UpdateFailure::Download,
            UpdateFailure::Unverified,
            UpdateFailure::Handoff,
        ]
        .into_iter()
        .map(|failure| update_toast(&failed(failure)).expect("failure toast"))
        .collect()
    }

    mod buttons {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::offer(
            UpdateStage::Offered(candidate(false)),
            (Some(UpdateCommand::OpenReleasePage), None)
        )]
        #[case::ready(ready(), (Some(UpdateCommand::Restart), None))]
        #[case::failed(
            failed(UpdateFailure::Download),
            (Some(UpdateCommand::Retry), Some(UpdateCommand::OpenReleasePage))
        )]
        #[case::restarting(
            UpdateStage::HandedOff {
                candidate: candidate(true),
                mode: ApplyMode::Restart,
            },
            (None, None)
        )]
        fn move_stage_forward(
            #[case] stage: UpdateStage,
            #[case] expected: (Option<UpdateCommand>, Option<UpdateCommand>),
        ) {
            install_language(Language::En);

            let toast = update_toast(&stage).expect("toast");

            assert_eq!(commands(&toast), expected);
        }
    }

    mod hidden {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::idle(UpdateStage::Idle)]
        #[case::silent_download(UpdateStage::Downloading {
            candidate: candidate(true),
            progress: DownloadProgress::default(),
            origin: DownloadOrigin::Automatic,
        })]
        #[case::handed_off_on_quit(UpdateStage::HandedOff {
            candidate: candidate(true),
            mode: ApplyMode::OnQuit,
        })]
        fn shows_no_toast(#[case] stage: UpdateStage) {
            install_language(Language::En);

            assert_eq!(update_toast(&stage), None);
        }
    }

    mod handing_off {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::on_quit(ApplyMode::OnQuit)]
        #[case::restart(ApplyMode::Restart)]
        fn says_preparing_version(#[case] mode: ApplyMode) {
            install_language(Language::En);

            let message = handing_off(mode).message;

            assert!(
                message.starts_with("Preparing") && message.contains(VERSION),
                "{message}"
            );
        }

        #[rstest]
        #[case::on_quit(ApplyMode::OnQuit)]
        #[case::restart(ApplyMode::Restart)]
        fn shows_full_bar(#[case] mode: ApplyMode) {
            install_language(Language::En);

            assert_eq!(handing_off(mode).progress, Some(1.0));
        }

        #[rstest]
        #[case::on_quit(ApplyMode::OnQuit)]
        #[case::restart(ApplyMode::Restart)]
        fn offers_no_buttons(#[case] mode: ApplyMode) {
            install_language(Language::En);

            assert_eq!(commands(&handing_off(mode)), (None, None));
        }
    }

    mod failure {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn shows_error_kind(#[case] lang: Language) {
            assert!(
                failure_toasts(lang)
                    .iter()
                    .all(|toast| toast.kind == ToastKind::Error)
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn names_version(#[case] lang: Language) {
            assert!(
                failure_toasts(lang)
                    .iter()
                    .all(|toast| toast.message.contains(VERSION))
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn wording_distinct_per_kind(#[case] lang: Language) {
            let toasts = failure_toasts(lang);

            let distinct: std::collections::BTreeSet<&str> =
                toasts.iter().map(|toast| toast.message.as_str()).collect();
            assert_eq!(distinct.len(), toasts.len());
        }
    }
}
