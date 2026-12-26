use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use forge_storage::DataProvider;
use forge_update::{
    ApplyMode, Artifact, CancelSignal, DownloadProgress, ProgressReceiver, ProgressSender,
    StagedArtifact, UpdatableInstall, UpdateClient, UpdateClientConfig, UpdateError,
    download_artifact, progress_channel,
};
use gpui::{App, Context, EventEmitter, WeakEntity};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::update_exit::ExitHandoff;
use crate::update_handoff::{HandoffError, HandoffInput, prepare_handoff, prepare_handoff_holding};
use crate::update_progress::download_readout;
use crate::update_toast::{UpdateCommand, toast_data, update_toast};
use forge_components::Toasts;
use forge_transfer::{ScheduleState, ScheduledBackupHandle, TransferExclusivity, TransferGuard};
use forge_ui_base::RepoFailure;
use forge_ui_base::{detached, open_path, run_async};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallTarget {
    pub(crate) install: UpdatableInstall,
    pub(crate) artifact: Artifact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCandidate {
    pub version: String,
    pub(crate) release_page: String,
    pub(crate) install: Option<InstallTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateFailure {
    Download,
    Unverified,
    Handoff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadOrigin {
    Automatic,
    Requested,
}

#[derive(Debug, Clone)]
pub(crate) enum UpdateStage {
    Idle,
    Offered(UpdateCandidate),
    Downloading {
        candidate: UpdateCandidate,
        progress: DownloadProgress,
        origin: DownloadOrigin,
    },
    Ready {
        candidate: UpdateCandidate,
        staged: StagedArtifact,
    },
    Failed {
        candidate: UpdateCandidate,
        failure: UpdateFailure,
        staged: Option<StagedArtifact>,
    },
    HandingOff {
        candidate: UpdateCandidate,
        staged: StagedArtifact,
        mode: ApplyMode,
    },
    WaitingForTransfer {
        candidate: UpdateCandidate,
        staged: StagedArtifact,
        mode: ApplyMode,
    },
    HandedOff {
        candidate: UpdateCandidate,
        mode: ApplyMode,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateFlowEvent {
    RestartRequested,
    CloseApproved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    Proceed,
    Hold,
}

#[async_trait]
pub trait ArtifactDownloader: Send + Sync {
    async fn download(
        &self,
        artifact: &Artifact,
        staging_dir: &Path,
        progress: &ProgressSender,
        cancel: &CancelSignal,
    ) -> Result<StagedArtifact, UpdateError>;
}

pub struct GithubArtifactDownloader;

#[async_trait]
impl ArtifactDownloader for GithubArtifactDownloader {
    async fn download(
        &self,
        artifact: &Artifact,
        staging_dir: &Path,
        progress: &ProgressSender,
        cancel: &CancelSignal,
    ) -> Result<StagedArtifact, UpdateError> {
        let client = UpdateClient::new(UpdateClientConfig::github())?;
        download_artifact(&client, artifact, staging_dir, progress, cancel).await
    }
}

fn failure_of(error: &UpdateError) -> UpdateFailure {
    match error {
        UpdateError::ArtifactHashMismatch
        | UpdateError::ArtifactSizeMismatch { .. }
        | UpdateError::ArtifactOversized { .. }
        | UpdateError::InvalidArtifactName => UpdateFailure::Unverified,
        UpdateError::Client(_)
        | UpdateError::RateLimited
        | UpdateError::Network(_)
        | UpdateError::Status(_)
        | UpdateError::ResponseTooLarge { .. }
        | UpdateError::InvalidTrustedKey
        | UpdateError::MalformedSignature
        | UpdateError::UntrustedSignature
        | UpdateError::MalformedManifest(_)
        | UpdateError::MalformedRelease(_)
        | UpdateError::UnsupportedManifestFormat(_)
        | UpdateError::MissingSignedVersion
        | UpdateError::VersionMismatch { .. }
        | UpdateError::ReleaseVersionMismatch { .. }
        | UpdateError::InvalidVersion(_)
        | UpdateError::Cancelled
        | UpdateError::Io(_)
        | UpdateError::MalformedRecord(_)
        | UpdateError::NoPendingUpdate
        | UpdateError::SupervisorBusy
        | UpdateError::ParentStillRunning
        | UpdateError::MalformedPayload
        | UpdateError::InstallerFailed(_)
        | UpdateError::InstallerTerminated
        | UpdateError::InstallerTimedOut
        | UpdateError::PreviousBuildMissing
        | UpdateError::InstallDisplaced { .. }
        | UpdateError::PathWithoutFileName => UpdateFailure::Download,
    }
}

fn apply_mode(restart_requested: bool) -> ApplyMode {
    if restart_requested {
        ApplyMode::Restart
    } else {
        ApplyMode::OnQuit
    }
}

pub struct UpdateFlow {
    stage: UpdateStage,
    restart_requested: bool,
    ticket: u64,
    silent_retry_spent: bool,
    running_download: Option<CancelSignal>,
    toast: Option<u64>,
    backend: Arc<dyn DataProvider>,
    downloader: Arc<dyn ArtifactDownloader>,
    rt_handle: Handle,
    data_dir: PathBuf,
    exclusivity: TransferExclusivity,
    scheduled: Option<ScheduledBackupHandle>,
    scheduled_suspended: bool,
    close_asked_while_waiting: bool,
    wait: Option<CancellationToken>,
}

impl EventEmitter<UpdateFlowEvent> for UpdateFlow {}

impl UpdateFlow {
    pub fn new(
        backend: Arc<dyn DataProvider>,
        downloader: Arc<dyn ArtifactDownloader>,
        rt_handle: Handle,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            stage: UpdateStage::Idle,
            restart_requested: false,
            ticket: 0,
            silent_retry_spent: false,
            running_download: None,
            toast: None,
            backend,
            downloader,
            rt_handle,
            data_dir,
            exclusivity: TransferExclusivity::new(),
            scheduled: None,
            scheduled_suspended: false,
            close_asked_while_waiting: false,
            wait: None,
        }
    }

    #[must_use]
    pub fn with_scheduled_backups(mut self, scheduled: ScheduledBackupHandle) -> Self {
        self.scheduled = Some(scheduled);
        self
    }

    #[must_use]
    pub fn with_exclusivity(mut self, exclusivity: TransferExclusivity) -> Self {
        self.exclusivity = exclusivity;
        self
    }

    pub(crate) fn offer(&mut self, candidate: UpdateCandidate, cx: &mut Context<Self>) {
        if !matches!(self.stage, UpdateStage::Idle | UpdateStage::Offered(_)) {
            return;
        }
        self.stage = UpdateStage::Offered(candidate);
        self.show_toast(cx);
        cx.notify();
    }

    pub(crate) fn download(&mut self, candidate: UpdateCandidate, cx: &mut Context<Self>) {
        self.begin_download(candidate, DownloadOrigin::Automatic, cx);
    }

    pub(crate) fn download_on_request(
        &mut self,
        candidate: UpdateCandidate,
        cx: &mut Context<Self>,
    ) {
        self.begin_download(candidate, DownloadOrigin::Requested, cx);
    }

    fn begin_download(
        &mut self,
        candidate: UpdateCandidate,
        origin: DownloadOrigin,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.stage, UpdateStage::Idle | UpdateStage::Offered(_)) {
            return;
        }
        self.start_download(candidate, origin, cx);
    }

    pub fn running_download(&self) -> Option<(&UpdateCandidate, DownloadProgress)> {
        match &self.stage {
            UpdateStage::Downloading {
                candidate,
                progress,
                ..
            } => Some((candidate, *progress)),
            _ => None,
        }
    }

    fn run(&mut self, command: UpdateCommand, cx: &mut Context<Self>) {
        match command {
            UpdateCommand::OpenReleasePage => self.open_release_page(cx),
            UpdateCommand::Restart => self.request_restart(cx),
            UpdateCommand::Retry => self.retry(cx),
        }
    }

    fn start_download(
        &mut self,
        candidate: UpdateCandidate,
        origin: DownloadOrigin,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = candidate.install.clone() else {
            return;
        };
        let Some(staging_dir) = target.install.staging_dir().map(PathBuf::from) else {
            self.fail(candidate, UpdateFailure::Download, None, cx);
            return;
        };

        self.cancel_running_download();
        let cancel = CancelSignal::new();
        self.running_download = Some(cancel.clone());
        self.ticket = self.ticket.wrapping_add(1);
        let ticket = self.ticket;
        self.stage = UpdateStage::Downloading {
            candidate,
            progress: DownloadProgress::default(),
            origin,
        };

        let (progress_sender, progress_receiver) = progress_channel();
        let artifact = target.artifact;
        let downloader = Arc::clone(&self.downloader);
        let download = async move {
            downloader
                .download(&artifact, &staging_dir, &progress_sender, &cancel)
                .await
        };
        let reply = forge_ui_base::on_runtime(&self.rt_handle, download);

        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = match reply.await {
                Ok(result) => this.update(cx, |flow, cx| flow.finish_download(ticket, result, cx)),
                Err(_) => this.update(cx, |flow, cx| flow.download_task_lost(ticket, cx)),
            };
        })
        .detach();
        watch_progress(ticket, progress_receiver, cx);

        self.show_toast(cx);
        cx.notify();
    }

    fn download_progressed(
        &mut self,
        ticket: u64,
        received: DownloadProgress,
        cx: &mut Context<Self>,
    ) {
        if ticket != self.ticket {
            return;
        }
        let UpdateStage::Downloading { progress, .. } = &mut self.stage else {
            return;
        };
        let readout_before = download_readout(*progress);
        *progress = received;
        if download_readout(received) != readout_before {
            self.refresh_shown_toast(cx);
            cx.notify();
        }
    }

    fn finish_download(
        &mut self,
        ticket: u64,
        result: Result<StagedArtifact, UpdateError>,
        cx: &mut Context<Self>,
    ) {
        if ticket != self.ticket {
            return;
        }
        let Some(UpdateStage::Downloading {
            candidate, origin, ..
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::Downloading { .. }))
        else {
            return;
        };
        self.running_download = None;
        match result {
            Ok(staged) => {
                tracing::info!(version = %candidate.version, "update downloaded and verified");
                self.stage = UpdateStage::Ready { candidate, staged };
                self.show_toast(cx);
            }
            Err(error) => {
                tracing::warn!(error = %error, "update download failed");
                self.download_failed(candidate, origin, failure_of(&error), cx);
            }
        }
        cx.notify();
    }

    fn download_task_lost(&mut self, ticket: u64, cx: &mut Context<Self>) {
        if ticket != self.ticket {
            return;
        }
        let Some(UpdateStage::Downloading {
            candidate, origin, ..
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::Downloading { .. }))
        else {
            return;
        };
        self.running_download = None;
        tracing::warn!(version = %candidate.version, "update download task ended without a result");
        self.download_failed(candidate, origin, UpdateFailure::Download, cx);
    }

    fn cancel_running_download(&mut self) {
        if let Some(download) = self.running_download.take() {
            download.cancel();
        }
    }

    fn abandon_download(&mut self, cx: &mut Context<Self>) -> CloseDecision {
        self.cancel_running_download();
        self.stage = UpdateStage::Idle;
        cx.notify();
        CloseDecision::Proceed
    }

    fn download_failed(
        &mut self,
        candidate: UpdateCandidate,
        origin: DownloadOrigin,
        failure: UpdateFailure,
        cx: &mut Context<Self>,
    ) {
        if self.silent_retry_spent {
            self.fail(candidate, failure, None, cx);
            return;
        }
        self.silent_retry_spent = true;
        tracing::info!(version = %candidate.version, "retrying the update download");
        self.start_download(candidate, origin, cx);
    }

    fn open_release_page(&mut self, cx: &mut Context<Self>) {
        let Some(candidate) = self.candidate() else {
            return;
        };
        detached(
            &self.rt_handle,
            "open the release page",
            open_path(candidate.release_page.clone()),
        );
        self.cancel_running_download();
        self.stage = UpdateStage::Idle;
        self.hide_toast(cx);
        cx.notify();
    }

    pub(crate) fn has_staged_update(&self) -> bool {
        matches!(
            self.stage,
            UpdateStage::Ready { .. }
                | UpdateStage::HandingOff { .. }
                | UpdateStage::WaitingForTransfer { .. }
                | UpdateStage::HandedOff { .. }
        )
    }

    fn request_restart(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.stage, UpdateStage::Ready { .. }) {
            return;
        }
        self.restart_requested = true;
        cx.emit(UpdateFlowEvent::RestartRequested);
        cx.notify();
    }

    pub fn abort_restart(&mut self, cx: &mut Context<Self>) {
        if !self.restart_requested {
            return;
        }
        self.restart_requested = false;
        self.show_toast(cx);
        cx.notify();
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(UpdateStage::Failed {
            candidate, staged, ..
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::Failed { .. }))
        else {
            return;
        };
        match staged {
            Some(staged) => {
                self.stage = UpdateStage::Ready { candidate, staged };
                self.show_toast(cx);
                self.request_restart(cx);
            }
            None => self.start_download(candidate, DownloadOrigin::Requested, cx),
        }
        cx.notify();
    }

    pub fn close_decision(&mut self, cx: &mut Context<Self>) -> CloseDecision {
        match &self.stage {
            UpdateStage::HandingOff { .. } => CloseDecision::Hold,
            UpdateStage::WaitingForTransfer { .. } => self.close_while_waiting(cx),
            UpdateStage::Ready { .. } => self.begin_handoff(cx),
            UpdateStage::Downloading { .. } => self.abandon_download(cx),
            _ => CloseDecision::Proceed,
        }
    }

    fn close_while_waiting(&mut self, cx: &mut Context<Self>) -> CloseDecision {
        if !self.close_asked_while_waiting {
            self.close_asked_while_waiting = true;
            return CloseDecision::Hold;
        }
        let Some(UpdateStage::WaitingForTransfer {
            candidate, staged, ..
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::WaitingForTransfer { .. }))
        else {
            return CloseDecision::Proceed;
        };
        self.stop_waiting();
        self.restart_requested = false;
        self.resume_scheduled_backups();
        self.stage = UpdateStage::Ready { candidate, staged };
        self.show_toast(cx);
        cx.notify();
        CloseDecision::Proceed
    }

    fn stop_waiting(&mut self) {
        self.close_asked_while_waiting = false;
        if let Some(wait) = self.wait.take() {
            wait.cancel();
        }
    }

    fn begin_handoff(&mut self, cx: &mut Context<Self>) -> CloseDecision {
        let Some(UpdateStage::Ready { candidate, staged }) =
            self.take_stage(|stage| matches!(stage, UpdateStage::Ready { .. }))
        else {
            return CloseDecision::Proceed;
        };
        let Some(target) = candidate.install.clone() else {
            self.stage = UpdateStage::Ready { candidate, staged };
            return CloseDecision::Proceed;
        };
        let mode = apply_mode(self.restart_requested);
        let input = HandoffInput {
            install: target.install,
            staged: staged.clone(),
            to_version: candidate.version.clone(),
            mode,
            data_dir: self.data_dir.clone(),
            exclusivity: self.exclusivity.clone(),
        };
        self.stage = UpdateStage::HandingOff {
            candidate,
            staged,
            mode,
        };
        run_async(
            &self.rt_handle,
            prepare_handoff(Arc::clone(&self.backend), input.clone()),
            move |flow: &mut Self, result, cx| flow.handoff_attempted(result, input, cx),
            cx,
        );
        self.show_toast(cx);
        cx.notify();
        CloseDecision::Hold
    }

    fn handoff_attempted(
        &mut self,
        result: Result<(), HandoffError>,
        input: HandoffInput,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.handoff_settled(Ok(()), cx),
            Err(HandoffError::Failed(error)) => self.handoff_settled(Err(error), cx),
            Err(HandoffError::Busy) => self.wait_for_transfer(input, cx),
        }
    }

    fn wait_for_transfer(&mut self, input: HandoffInput, cx: &mut Context<Self>) {
        let Some(UpdateStage::HandingOff {
            candidate,
            staged,
            mode,
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::HandingOff { .. }))
        else {
            return;
        };
        if let Some(scheduled) = &self.scheduled
            && scheduled.status().current().state == ScheduleState::Running
        {
            scheduled.set_suspended(true);
            self.scheduled_suspended = true;
        }
        self.stage = UpdateStage::WaitingForTransfer {
            candidate,
            staged,
            mode,
        };
        let exclusivity = input.exclusivity.clone();
        let cancel = CancellationToken::new();
        self.wait = Some(cancel.clone());
        self.close_asked_while_waiting = true;
        run_async(
            &self.rt_handle,
            async move {
                tokio::select! {
                    guard = exclusivity.acquire_when_free() => Some(guard),
                    () = cancel.cancelled() => None,
                }
            },
            move |flow: &mut Self, guard, cx| {
                if let Some(guard) = guard {
                    flow.transfer_finished(guard, input, cx);
                }
            },
            cx,
        );
        self.show_toast(cx);
        cx.notify();
    }

    fn transfer_finished(
        &mut self,
        guard: TransferGuard,
        input: HandoffInput,
        cx: &mut Context<Self>,
    ) {
        let Some(UpdateStage::WaitingForTransfer {
            candidate,
            staged,
            mode,
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::WaitingForTransfer { .. }))
        else {
            return;
        };
        self.stop_waiting();
        self.stage = UpdateStage::HandingOff {
            candidate,
            staged,
            mode,
        };
        run_async(
            &self.rt_handle,
            prepare_handoff_holding(Arc::clone(&self.backend), input, guard),
            |flow: &mut Self, result, cx| flow.handoff_settled(result, cx),
            cx,
        );
        self.show_toast(cx);
        cx.notify();
    }

    fn resume_scheduled_backups(&mut self) {
        if std::mem::take(&mut self.scheduled_suspended)
            && let Some(scheduled) = &self.scheduled
        {
            scheduled.set_suspended(false);
        }
    }

    fn handoff_settled(&mut self, result: Result<(), RepoFailure>, cx: &mut Context<Self>) {
        let Some(UpdateStage::HandingOff {
            candidate,
            staged,
            mode,
        }) = self.take_stage(|stage| matches!(stage, UpdateStage::HandingOff { .. }))
        else {
            return;
        };
        self.restart_requested = false;
        match result {
            Ok(()) => {
                if let Some(exit) = cx.try_global::<ExitHandoff>() {
                    exit.arm_update(self.data_dir.clone());
                }
                tracing::info!(version = %candidate.version, ?mode, "update handed off");
                self.stage = UpdateStage::HandedOff { candidate, mode };
                self.show_toast(cx);
                cx.emit(UpdateFlowEvent::CloseApproved);
            }
            Err(error) => {
                self.resume_scheduled_backups();
                tracing::warn!(error = %error, ?mode, "update could not be handed off");
                self.stage = UpdateStage::Failed {
                    candidate,
                    failure: UpdateFailure::Handoff,
                    staged: Some(staged),
                };
                self.show_toast(cx);
                if mode == ApplyMode::OnQuit {
                    cx.emit(UpdateFlowEvent::CloseApproved);
                }
            }
        }
        cx.notify();
    }

    fn take_stage(&mut self, wanted: impl Fn(&UpdateStage) -> bool) -> Option<UpdateStage> {
        wanted(&self.stage).then(|| std::mem::replace(&mut self.stage, UpdateStage::Idle))
    }

    fn candidate(&self) -> Option<&UpdateCandidate> {
        match &self.stage {
            UpdateStage::Idle => None,
            UpdateStage::Offered(candidate)
            | UpdateStage::Downloading { candidate, .. }
            | UpdateStage::Ready { candidate, .. }
            | UpdateStage::Failed { candidate, .. }
            | UpdateStage::HandingOff { candidate, .. }
            | UpdateStage::WaitingForTransfer { candidate, .. }
            | UpdateStage::HandedOff { candidate, .. } => Some(candidate),
        }
    }

    fn fail(
        &mut self,
        candidate: UpdateCandidate,
        failure: UpdateFailure,
        staged: Option<StagedArtifact>,
        cx: &mut Context<Self>,
    ) {
        self.stage = UpdateStage::Failed {
            candidate,
            failure,
            staged,
        };
        self.show_toast(cx);
        cx.notify();
    }

    fn show_toast(&mut self, cx: &mut Context<Self>) {
        let Some(content) = update_toast(&self.stage) else {
            self.hide_toast(cx);
            return;
        };
        let data = toast_data(content, cx.weak_entity(), run_command);
        let toasts = cx.global_mut::<Toasts>();
        match self.toast {
            Some(id) if toasts.contains(id) => {
                toasts.replace(id, data);
            }
            _ => self.toast = Some(toasts.show(data)),
        }
    }

    fn refresh_shown_toast(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(content)) = (self.toast, update_toast(&self.stage)) else {
            return;
        };
        let data = toast_data(content, cx.weak_entity(), run_command);
        cx.global_mut::<Toasts>().replace(id, data);
    }

    fn hide_toast(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.toast.take() {
            cx.global_mut::<Toasts>().dismiss(id);
        }
    }
}

fn watch_progress(ticket: u64, mut progress: ProgressReceiver, cx: &mut Context<UpdateFlow>) {
    cx.spawn(async move |this: WeakEntity<UpdateFlow>, cx| {
        while let Some(received) = progress.changed().await {
            if this
                .update(cx, |flow, cx| {
                    flow.download_progressed(ticket, received, cx)
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

fn run_command(flow: &WeakEntity<UpdateFlow>, command: UpdateCommand, cx: &mut App) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the view may close before the result arrives"
    )]
    let _ = flow.update(cx, |flow, cx| flow.run(command, cx));
}
