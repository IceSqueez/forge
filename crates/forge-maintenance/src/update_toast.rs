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
