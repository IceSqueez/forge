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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_storage::Language;
    use forge_update::{InstallLayout, Sha256Digest};
    use gpui::{AppContext, Entity, TestAppContext};

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        FORMAT_ISOLATES, GatedSchedule, StalledDownloader, TestBackend,
        gated_running_schedule_sharing, keyless_enabled_schedule, pump, runtime, settle_until,
        test_backend, test_backend_with_gated_export, within_hang_guard,
    };

    const VERSION: &str = "0.9.0";
    const RELEASE_PAGE: &str = "https://example.invalid/releases/v0.9.0";
    const ARTIFACT_SIZE: u64 = 100;

    struct Harness {
        flow: Entity<UpdateFlow>,
        events: Rc<RefCell<Vec<UpdateFlowEvent>>>,
        rt: tokio::runtime::Runtime,
    }

    fn harness(cx: &mut TestAppContext) -> Harness {
        harness_on(
            cx,
            runtime(),
            test_backend().0,
            TransferExclusivity::new(),
            None,
            PathBuf::from("/data/forge"),
        )
    }

    fn harness_downloading_with(
        cx: &mut TestAppContext,
        downloader: Arc<dyn ArtifactDownloader>,
    ) -> Harness {
        build_harness(
            cx,
            runtime(),
            test_backend().0,
            downloader,
            TransferExclusivity::new(),
            None,
            PathBuf::from("/data/forge"),
        )
    }

    fn harness_on(
        cx: &mut TestAppContext,
        rt: tokio::runtime::Runtime,
        backend: Arc<TestBackend>,
        exclusivity: TransferExclusivity,
        scheduled: Option<ScheduledBackupHandle>,
        data_dir: PathBuf,
    ) -> Harness {
        build_harness(
            cx,
            rt,
            backend,
            Arc::new(StalledDownloader),
            exclusivity,
            scheduled,
            data_dir,
        )
    }

    fn build_harness(
        cx: &mut TestAppContext,
        rt: tokio::runtime::Runtime,
        backend: Arc<TestBackend>,
        downloader: Arc<dyn ArtifactDownloader>,
        exclusivity: TransferExclusivity,
        scheduled: Option<ScheduledBackupHandle>,
        data_dir: PathBuf,
    ) -> Harness {
        install_language(Language::En);
        let handle = rt.handle().clone();
        cx.update(|cx| cx.set_global(Toasts::new()));
        let flow = cx.new(|_| {
            let flow = UpdateFlow::new(
                backend as Arc<dyn DataProvider>,
                downloader,
                handle,
                data_dir,
            )
            .with_exclusivity(exclusivity);
            match scheduled {
                Some(scheduled) => flow.with_scheduled_backups(scheduled),
                None => flow,
            }
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&events);
        cx.update(|cx| {
            cx.subscribe(&flow, move |_, event: &UpdateFlowEvent, _| {
                sink.borrow_mut().push(*event);
            })
            .detach();
        });
        Harness { flow, events, rt }
    }

    struct AnsweringDownloader {
        answer: fn() -> Result<StagedArtifact, UpdateError>,
        requests: AtomicUsize,
    }

    impl AnsweringDownloader {
        fn with(answer: fn() -> Result<StagedArtifact, UpdateError>) -> Arc<Self> {
            Arc::new(Self {
                answer,
                requests: AtomicUsize::new(0),
            })
        }

        fn requests(&self) -> usize {
            self.requests.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ArtifactDownloader for AnsweringDownloader {
        async fn download(
            &self,
            _artifact: &Artifact,
            _staging_dir: &Path,
            _progress: &ProgressSender,
            _cancel: &CancelSignal,
        ) -> Result<StagedArtifact, UpdateError> {
            self.requests.fetch_add(1, Ordering::SeqCst);
            (self.answer)()
        }
    }

    #[derive(Default)]
    struct SignalKeepingDownloader {
        signals: std::sync::Mutex<Vec<CancelSignal>>,
    }

    impl SignalKeepingDownloader {
        fn signals(&self) -> Vec<CancelSignal> {
            self.signals.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl ArtifactDownloader for SignalKeepingDownloader {
        async fn download(
            &self,
            _artifact: &Artifact,
            _staging_dir: &Path,
            _progress: &ProgressSender,
            cancel: &CancelSignal,
        ) -> Result<StagedArtifact, UpdateError> {
            self.signals.lock().unwrap().push(cancel.clone());
            std::future::pending().await
        }
    }

    fn started_download(cx: &mut TestAppContext) -> (Harness, Arc<SignalKeepingDownloader>) {
        let downloader = Arc::new(SignalKeepingDownloader::default());
        let h = harness_downloading_with(cx, Arc::clone(&downloader) as _);
        download(cx, &h, installable());
        settle_until(cx, &h.rt, |cx| {
            drive(cx, &h);
            !downloader.signals().is_empty()
        });
        (h, downloader)
    }

    struct Waiting {
        h: Harness,
        handoff_export: Arc<tokio::sync::Notify>,
        schedule: Option<GatedSchedule>,
        _data_dir: tempfile::TempDir,
    }

    fn waiting_harness(
        cx: &mut TestAppContext,
        exclusivity: TransferExclusivity,
        schedule: impl FnOnce(TransferExclusivity) -> Option<GatedSchedule>,
    ) -> Waiting {
        let rt = runtime();
        let schedule = {
            let _entered = rt.enter();
            schedule(exclusivity.clone())
        };
        let (backend, handoff_export) = test_backend_with_gated_export();
        let scheduled = schedule.as_ref().map(|s| s.handle.clone());
        let data_dir = tempfile::tempdir().unwrap();
        let h = harness_on(
            cx,
            rt,
            backend,
            exclusivity,
            scheduled,
            data_dir.path().to_path_buf(),
        );
        Waiting {
            h,
            handoff_export,
            schedule,
            _data_dir: data_dir,
        }
    }

    fn settle_schedule(h: &Harness, schedule: &GatedSchedule, state: ScheduleState) {
        let mut status = schedule.handle.status();
        h.rt.block_on(async {
            within_hang_guard(status.wait_for(|s| s.state == state))
                .await
                .unwrap();
        });
    }

    fn restart_and_close(cx: &mut TestAppContext, h: &Harness) -> CloseDecision {
        ready(cx, h);
        run(cx, h, UpdateCommand::Restart);
        let decision = close(cx, h);
        drive(cx, h);
        decision
    }

    fn drive_until(cx: &mut TestAppContext, h: &Harness, reached: impl Fn(&UpdateStage) -> bool) {
        settle_until(cx, &h.rt, |cx| {
            drive(cx, h);
            reached(&stage(cx, h))
        });
    }

    fn waiting_to_restart(stage: &UpdateStage) -> bool {
        matches!(
            stage,
            UpdateStage::WaitingForTransfer {
                mode: ApplyMode::Restart,
                ..
            }
        )
    }

    fn waiting_to_install_on_quit(stage: &UpdateStage) -> bool {
        matches!(
            stage,
            UpdateStage::WaitingForTransfer {
                mode: ApplyMode::OnQuit,
                ..
            }
        )
    }

    fn ready_with_the_staged_update(stage: &UpdateStage) -> bool {
        matches!(stage, UpdateStage::Ready { staged: s, .. } if *s == staged())
    }

    fn close_into_the_wait(cx: &mut TestAppContext, h: &Harness) {
        ready(cx, h);
        close(cx, h);
        drive_until(cx, h, waiting_to_install_on_quit);
    }

    fn handing_off(stage: &UpdateStage) -> bool {
        matches!(stage, UpdateStage::HandingOff { .. })
    }

    fn handoff_failed(stage: &UpdateStage) -> bool {
        matches!(
            stage,
            UpdateStage::Failed {
                failure: UpdateFailure::Handoff,
                staged: Some(_),
                ..
            }
        )
    }

    fn drive(cx: &mut TestAppContext, h: &Harness) {
        crate::test_support::settle_runtime_work(cx, &h.rt);
    }

    fn install_target(target: &str) -> InstallTarget {
        InstallTarget {
            install: UpdatableInstall {
                layout: InstallLayout::LinuxAppImage,
                target: PathBuf::from(target),
            },
            artifact: Artifact {
                platform: "linux-x64".to_owned(),
                kind: "appimage".to_owned(),
                name: "forge.AppImage".to_owned(),
                url: "https://example.invalid/forge.AppImage".to_owned(),
                sha256: Sha256Digest::of(b"forge"),
                size: ARTIFACT_SIZE,
            },
        }
    }

    fn installable() -> UpdateCandidate {
        UpdateCandidate {
            version: VERSION.to_owned(),
            release_page: RELEASE_PAGE.to_owned(),
            install: Some(install_target("/opt/forge/forge.AppImage")),
        }
    }

    fn download_only() -> UpdateCandidate {
        UpdateCandidate {
            install: None,
            ..installable()
        }
    }

    fn staged() -> StagedArtifact {
        StagedArtifact {
            path: PathBuf::from("/opt/forge/.forge-staged-forge.AppImage"),
            size: ARTIFACT_SIZE,
        }
    }

    fn stage(cx: &mut TestAppContext, h: &Harness) -> UpdateStage {
        h.flow.read_with(cx, |flow, _| flow.stage.clone())
    }

    fn ticket(cx: &mut TestAppContext, h: &Harness) -> u64 {
        h.flow.read_with(cx, |flow, _| flow.ticket)
    }

    fn toast_actions(cx: &mut TestAppContext) -> Vec<Option<String>> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| toast.action.as_ref().map(|a| a.label.to_string()))
                .collect()
        })
    }

    fn toast_ids(cx: &mut TestAppContext) -> Vec<u64> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| toast.id)
                .collect()
        })
    }

    fn toast_messages(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| toast.message.replace(FORMAT_ISOLATES, ""))
                .collect()
        })
    }

    fn downloading_message(amount: &str) -> String {
        format!("Downloading forge {VERSION} - {amount}")
    }

    fn requested(cx: &mut TestAppContext, h: &Harness) -> u64 {
        h.flow
            .update(cx, |flow, cx| flow.download_on_request(installable(), cx));
        ticket(cx, h)
    }

    fn progressed(cx: &mut TestAppContext, h: &Harness, ticket: u64, received: u64, total: u64) {
        let progress = DownloadProgress { received, total };
        h.flow.update(cx, |flow, cx| {
            flow.download_progressed(ticket, progress, cx)
        });
    }

    fn running_progress(cx: &mut TestAppContext, h: &Harness) -> Option<DownloadProgress> {
        h.flow
            .read_with(cx, |flow, _| flow.running_download().map(|(_, p)| p))
    }

    fn offer(cx: &mut TestAppContext, h: &Harness, candidate: UpdateCandidate) {
        h.flow.update(cx, |flow, cx| flow.offer(candidate, cx));
    }

    fn run(cx: &mut TestAppContext, h: &Harness, command: UpdateCommand) {
        h.flow.update(cx, |flow, cx| flow.run(command, cx));
    }

    fn download(cx: &mut TestAppContext, h: &Harness, candidate: UpdateCandidate) {
        h.flow.update(cx, |flow, cx| flow.download(candidate, cx));
    }

    fn downloading(cx: &mut TestAppContext, h: &Harness) -> u64 {
        download(cx, h, installable());
        ticket(cx, h)
    }

    fn finish(
        cx: &mut TestAppContext,
        h: &Harness,
        ticket: u64,
        result: Result<StagedArtifact, UpdateError>,
    ) {
        h.flow
            .update(cx, |flow, cx| flow.finish_download(ticket, result, cx));
    }

    fn network_error() -> Result<StagedArtifact, UpdateError> {
        Err(UpdateError::Network("reset".to_owned()))
    }

    fn failed_twice(cx: &mut TestAppContext, h: &Harness) {
        let first = downloading(cx, h);
        finish(cx, h, first, network_error());
        let second = ticket(cx, h);
        finish(cx, h, second, network_error());
    }

    fn lose(cx: &mut TestAppContext, h: &Harness, ticket: u64) {
        h.flow
            .update(cx, |flow, cx| flow.download_task_lost(ticket, cx));
    }

    fn is_download_failure(stage: &UpdateStage) -> bool {
        matches!(
            stage,
            UpdateStage::Failed {
                failure: UpdateFailure::Download,
                staged: None,
                ..
            }
        )
    }

    fn ready(cx: &mut TestAppContext, h: &Harness) {
        let ticket = downloading(cx, h);
        finish(cx, h, ticket, Ok(staged()));
    }

    fn close(cx: &mut TestAppContext, h: &Harness) -> CloseDecision {
        h.flow.update(cx, |flow, cx| flow.close_decision(cx))
    }

    fn settle(cx: &mut TestAppContext, h: &Harness, result: Result<(), RepoFailure>) {
        h.flow
            .update(cx, |flow, cx| flow.handoff_settled(result, cx));
        cx.run_until_parked();
    }

    fn events(cx: &mut TestAppContext, h: &Harness) -> Vec<UpdateFlowEvent> {
        cx.run_until_parked();
        h.events.borrow().clone()
    }

    fn assert_schedule_state(schedule: &GatedSchedule, state: ScheduleState) {
        assert_eq!(schedule.handle.status().current().state, state);
    }

    fn transfer_running() -> (TransferExclusivity, TransferGuard) {
        let exclusivity = TransferExclusivity::new();
        let running = exclusivity.try_acquire().unwrap();
        (exclusivity, running)
    }

    mod failure_of {
        use super::*;

        #[test]
        fn unverified_when_integrity_error() {
            let errors = [
                UpdateError::ArtifactHashMismatch,
                UpdateError::ArtifactSizeMismatch {
                    expected: 10,
                    actual: 9,
                },
                UpdateError::ArtifactOversized { expected: 10 },
                UpdateError::InvalidArtifactName,
            ];

            for error in errors {
                assert_eq!(failure_of(&error), UpdateFailure::Unverified, "{error:?}");
            }
        }

        #[test]
        fn download_when_transfer_error() {
            let errors = [
                UpdateError::Network("reset".to_owned()),
                UpdateError::Status(404),
                UpdateError::RateLimited,
                UpdateError::Io(std::io::Error::other("disk full")),
            ];

            for error in errors {
                assert_eq!(failure_of(&error), UpdateFailure::Download, "{error:?}");
            }
        }
    }

    mod download {
        use super::*;

        #[gpui::test]
        fn runs_without_toast(cx: &mut TestAppContext) {
            let h = harness(cx);
            downloading(cx, &h);

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
            assert!(toast_ids(cx).is_empty());
        }

        #[gpui::test]
        fn takes_over_offer_replacing_its_toast(cx: &mut TestAppContext) {
            let h = harness(cx);
            offer(cx, &h, download_only());
            downloading(cx, &h);

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
            assert!(toast_ids(cx).is_empty());
        }

        #[gpui::test]
        fn fails_without_staging_directory(cx: &mut TestAppContext) {
            let h = harness(cx);
            download(
                cx,
                &h,
                UpdateCandidate {
                    install: Some(install_target("/")),
                    ..installable()
                },
            );

            assert!(is_download_failure(&stage(cx, &h)));
        }

        #[gpui::test]
        fn keeps_running_download_on_second_request(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = downloading(cx, &h);
            download(cx, &h, installable());

            assert_eq!(ticket(cx, &h), running);
        }

        #[gpui::test]
        fn starts_with_fresh_signal_after_cancelled_one(cx: &mut TestAppContext) {
            let (h, downloader) = started_download(cx);
            close(cx, &h);

            download(cx, &h, installable());
            settle_until(cx, &h.rt, |cx| {
                drive(cx, &h);
                downloader.signals().len() == 2
            });

            assert!(!downloader.signals()[1].is_cancelled());
        }
    }

    mod offer {
        use super::*;

        #[gpui::test]
        fn keeps_running_download(cx: &mut TestAppContext) {
            let h = harness(cx);
            downloading(cx, &h);
            offer(cx, &h, download_only());

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
        }
    }

    mod finish_download {
        use super::*;

        #[gpui::test]
        fn becomes_ready_with_staged_file(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);

            assert!(ready_with_the_staged_update(&stage(cx, &h)));
        }

        #[gpui::test]
        fn raises_restart_toast(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);

            assert_eq!(
                toast_actions(cx),
                vec![Some("Restart to update".to_owned())]
            );
        }

        #[gpui::test]
        fn ignores_result_arriving_after_ready(cx: &mut TestAppContext) {
            let h = harness(cx);
            let ticket = downloading(cx, &h);
            finish(cx, &h, ticket, Ok(staged()));
            finish(cx, &h, ticket, Err(UpdateError::Status(500)));

            assert!(matches!(stage(cx, &h), UpdateStage::Ready { .. }));
        }
    }

    mod downloader {
        use super::*;

        #[gpui::test]
        fn answer_makes_update_ready(cx: &mut TestAppContext) {
            let downloader = AnsweringDownloader::with(|| Ok(staged()));
            let h = harness_downloading_with(cx, Arc::clone(&downloader) as _);
            download(cx, &h, installable());

            drive_until(cx, &h, ready_with_the_staged_update);

            assert_eq!(downloader.requests(), 1);
        }

        #[gpui::test]
        fn asked_twice_before_flow_gives_up(cx: &mut TestAppContext) {
            let downloader = AnsweringDownloader::with(network_error);
            let h = harness_downloading_with(cx, Arc::clone(&downloader) as _);
            download(cx, &h, installable());

            drive_until(cx, &h, is_download_failure);

            assert_eq!(downloader.requests(), 2);
        }
    }

    mod retry {
        use super::*;

        #[gpui::test]
        fn first_failure_retries_silently(cx: &mut TestAppContext) {
            let h = harness(cx);
            let first = downloading(cx, &h);
            finish(cx, &h, first, network_error());

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
            assert_ne!(ticket(cx, &h), first);
            assert!(toast_ids(cx).is_empty());
        }

        #[gpui::test]
        fn second_failure_fails_download(cx: &mut TestAppContext) {
            let h = harness(cx);
            let first = downloading(cx, &h);
            finish(cx, &h, first, network_error());
            let second = ticket(cx, &h);
            finish(cx, &h, second, Err(UpdateError::ArtifactHashMismatch));

            assert!(matches!(
                stage(cx, &h),
                UpdateStage::Failed {
                    failure: UpdateFailure::Unverified,
                    staged: None,
                    ..
                }
            ));
        }

        #[gpui::test]
        fn second_failure_raises_retry_toast(cx: &mut TestAppContext) {
            let h = harness(cx);
            failed_twice(cx, &h);

            assert_eq!(toast_actions(cx), vec![Some("Retry".to_owned())]);
        }

        #[gpui::test]
        fn command_starts_fresh_download_after_failure(cx: &mut TestAppContext) {
            let h = harness(cx);
            failed_twice(cx, &h);
            let failed_at = ticket(cx, &h);
            run(cx, &h, UpdateCommand::Retry);

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
            assert_ne!(ticket(cx, &h), failed_at);
            assert_eq!(toast_messages(cx), vec![downloading_message("0 B")]);
        }

        #[gpui::test]
        fn silent_retry_keeps_requested_progress_toast(cx: &mut TestAppContext) {
            let h = harness(cx);
            let first = requested(cx, &h);
            finish(cx, &h, first, network_error());

            assert_ne!(ticket(cx, &h), first);
            assert_eq!(toast_messages(cx), vec![downloading_message("0 B")]);
        }

        #[gpui::test]
        fn failing_manual_retry_raises_toast_without_silent_retry(cx: &mut TestAppContext) {
            let h = harness(cx);
            failed_twice(cx, &h);
            run(cx, &h, UpdateCommand::Retry);
            let retried = ticket(cx, &h);
            finish(cx, &h, retried, network_error());

            assert!(is_download_failure(&stage(cx, &h)));
            assert_eq!(toast_actions(cx), vec![Some("Retry".to_owned())]);
        }

        #[gpui::test]
        fn keeps_ready_update(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Retry);

            assert!(matches!(stage(cx, &h), UpdateStage::Ready { .. }));
        }

        #[gpui::test]
        fn requests_restart_again_after_failed_handoff(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Restart);
            close(cx, &h);
            settle(cx, &h, Err(RepoFailure::operation("snapshot failed")));
            run(cx, &h, UpdateCommand::Retry);

            assert_eq!(
                events(cx, &h),
                vec![
                    UpdateFlowEvent::RestartRequested,
                    UpdateFlowEvent::RestartRequested
                ]
            );
            assert!(matches!(stage(cx, &h), UpdateStage::Ready { .. }));
        }
    }

    mod progress {
        use super::*;

        #[gpui::test]
        fn recorded_without_toast_when_automatic(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = downloading(cx, &h);
            progressed(cx, &h, running, 40, ARTIFACT_SIZE);

            assert_eq!(
                running_progress(cx, &h),
                Some(DownloadProgress {
                    received: 40,
                    total: ARTIFACT_SIZE,
                })
            );
            assert!(toast_ids(cx).is_empty());
        }

        #[gpui::test]
        fn requested_toast_shows_whole_percent(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = requested(cx, &h);
            progressed(cx, &h, running, 50, ARTIFACT_SIZE);

            assert_eq!(toast_messages(cx), vec![downloading_message("50%")]);
        }

        #[gpui::test]
        fn requested_toast_bar_follows_fraction(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = requested(cx, &h);
            progressed(cx, &h, running, 50, ARTIFACT_SIZE);

            let bar = cx.update(|cx| cx.global::<Toasts>().items()[0].progress);
            assert_eq!(bar, Some(0.5));
        }

        #[gpui::test]
        fn requested_toast_kept_while_whole_percent_holds(cx: &mut TestAppContext) {
            const MARKER: &str = "untouched";
            let h = harness(cx);
            let running = requested(cx, &h);
            progressed(cx, &h, running, 500, 1000);
            cx.update(|cx| {
                let toasts = cx.global_mut::<Toasts>();
                let id = toasts.items()[0].id;
                toasts.replace(
                    id,
                    forge_components::ToastData::new(id, forge_components::ToastKind::Info, MARKER),
                );
            });
            progressed(cx, &h, running, 509, 1000);

            assert_eq!(toast_messages(cx), vec![MARKER.to_owned()]);
        }

        #[gpui::test]
        fn recorded_while_whole_percent_holds(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = requested(cx, &h);
            progressed(cx, &h, running, 500, 1000);
            progressed(cx, &h, running, 509, 1000);

            assert_eq!(
                running_progress(cx, &h),
                Some(DownloadProgress {
                    received: 509,
                    total: 1000,
                })
            );
        }

        #[gpui::test]
        fn dismissed_toast_stays_dismissed(cx: &mut TestAppContext) {
            let h = harness(cx);
            let running = requested(cx, &h);
            let shown = toast_ids(cx);
            cx.update(|cx| {
                for id in shown {
                    cx.global_mut::<Toasts>().dismiss(id);
                }
            });
            progressed(cx, &h, running, 50, ARTIFACT_SIZE);

            assert!(toast_ids(cx).is_empty());
        }
    }

    mod superseded_download {
        use super::*;

        #[gpui::test]
        fn progress_ignored(cx: &mut TestAppContext) {
            let h = harness(cx);
            let stale = requested(cx, &h);
            finish(cx, &h, stale, network_error());
            progressed(cx, &h, stale, 50, ARTIFACT_SIZE);

            assert_eq!(running_progress(cx, &h), Some(DownloadProgress::default()));
            assert_eq!(toast_messages(cx), vec![downloading_message("0 B")]);
        }

        #[gpui::test]
        fn late_result_cannot_finish_retry(cx: &mut TestAppContext) {
            let h = harness(cx);
            let stale = downloading(cx, &h);
            finish(cx, &h, stale, network_error());
            finish(cx, &h, stale, Ok(staged()));

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
        }

        #[gpui::test]
        fn late_failure_keeps_retry_running(cx: &mut TestAppContext) {
            let h = harness(cx);
            let stale = downloading(cx, &h);
            finish(cx, &h, stale, network_error());
            let retry = ticket(cx, &h);
            finish(cx, &h, stale, network_error());

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
            assert_eq!(ticket(cx, &h), retry);
            assert!(toast_ids(cx).is_empty());
        }

        #[gpui::test]
        fn lost_task_keeps_retry_running(cx: &mut TestAppContext) {
            let h = harness(cx);
            let stale = downloading(cx, &h);
            finish(cx, &h, stale, network_error());
            lose(cx, &h, stale);

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
        }
    }

    mod lost_task {
        use super::*;

        #[gpui::test]
        fn first_loss_retries_download(cx: &mut TestAppContext) {
            let h = harness(cx);
            let first = downloading(cx, &h);
            lose(cx, &h, first);

            assert!(matches!(stage(cx, &h), UpdateStage::Downloading { .. }));
        }

        #[gpui::test]
        fn second_loss_fails_download(cx: &mut TestAppContext) {
            let h = harness(cx);
            let first = downloading(cx, &h);
            lose(cx, &h, first);
            let second = ticket(cx, &h);
            lose(cx, &h, second);

            assert!(is_download_failure(&stage(cx, &h)));
        }
    }

    mod close {
        use super::*;

        #[gpui::test]
        fn proceeds_when_idle(cx: &mut TestAppContext) {
            let h = harness(cx);

            assert_eq!(close(cx, &h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn proceeds_when_offered(cx: &mut TestAppContext) {
            let h = harness(cx);
            offer(cx, &h, download_only());

            assert_eq!(close(cx, &h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn proceeds_while_downloading(cx: &mut TestAppContext) {
            let h = harness(cx);
            downloading(cx, &h);

            assert_eq!(close(cx, &h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn proceeds_after_failed_download(cx: &mut TestAppContext) {
            let h = harness(cx);
            failed_twice(cx, &h);

            assert_eq!(close(cx, &h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn cancels_running_download(cx: &mut TestAppContext) {
            let (h, downloader) = started_download(cx);

            close(cx, &h);

            assert!(downloader.signals()[0].is_cancelled());
            assert!(matches!(stage(cx, &h), UpdateStage::Idle));
        }

        #[gpui::test]
        fn ignores_late_result_after_cancel(cx: &mut TestAppContext) {
            let (h, _downloader) = started_download(cx);
            let running = ticket(cx, &h);
            close(cx, &h);

            finish(cx, &h, running, Err(UpdateError::Cancelled));

            assert_eq!(ticket(cx, &h), running);
            assert!(matches!(stage(cx, &h), UpdateStage::Idle));
        }

        #[gpui::test]
        fn holds_finished_download_without_cancelling(cx: &mut TestAppContext) {
            let (h, downloader) = started_download(cx);
            let running = ticket(cx, &h);
            finish(cx, &h, running, Ok(staged()));

            assert_eq!(close(cx, &h), CloseDecision::Hold);
            assert!(!downloader.signals()[0].is_cancelled());
        }

        #[gpui::test]
        fn holds_ready_update(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);

            assert_eq!(close(cx, &h), CloseDecision::Hold);
        }

        #[gpui::test]
        fn hands_off_ready_update_on_quit(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            close(cx, &h);

            assert!(matches!(
                stage(cx, &h),
                UpdateStage::HandingOff {
                    mode: ApplyMode::OnQuit,
                    ..
                }
            ));
        }

        #[gpui::test]
        fn keeps_holding_during_handoff(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            close(cx, &h);

            assert_eq!(close(cx, &h), CloseDecision::Hold);
        }
    }

    mod restart {
        use super::*;

        #[gpui::test]
        fn requests_close_when_ready(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Restart);

            assert_eq!(events(cx, &h), vec![UpdateFlowEvent::RestartRequested]);
        }

        #[gpui::test]
        fn ignored_before_ready(cx: &mut TestAppContext) {
            let h = harness(cx);
            downloading(cx, &h);
            run(cx, &h, UpdateCommand::Restart);

            assert!(events(cx, &h).is_empty());
        }
    }

    mod handoff_settled {
        use super::*;

        #[gpui::test]
        fn approves_close_in_restart_mode_after_restart(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Restart);
            close(cx, &h);
            settle(cx, &h, Ok(()));

            assert_eq!(
                events(cx, &h),
                vec![
                    UpdateFlowEvent::RestartRequested,
                    UpdateFlowEvent::CloseApproved
                ]
            );
            assert!(matches!(
                stage(cx, &h),
                UpdateStage::HandedOff {
                    mode: ApplyMode::Restart,
                    ..
                }
            ));
        }

        #[gpui::test]
        fn approves_close_on_quit_after_plain_close(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            close(cx, &h);
            settle(cx, &h, Ok(()));

            assert_eq!(events(cx, &h), vec![UpdateFlowEvent::CloseApproved]);
            assert!(matches!(
                stage(cx, &h),
                UpdateStage::HandedOff {
                    mode: ApplyMode::OnQuit,
                    ..
                }
            ));
        }

        #[gpui::test]
        fn ignored_without_running_handoff(cx: &mut TestAppContext) {
            let h = harness(cx);
            offer(cx, &h, installable());
            settle(cx, &h, Ok(()));

            assert!(matches!(stage(cx, &h), UpdateStage::Offered(_)));
            assert!(events(cx, &h).is_empty());
        }
    }

    mod handoff_failed {
        use super::*;

        #[gpui::test]
        fn keeps_window_open_after_restart(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Restart);
            close(cx, &h);
            settle(cx, &h, Err(RepoFailure::operation("snapshot failed")));

            assert_eq!(events(cx, &h), vec![UpdateFlowEvent::RestartRequested]);
            assert!(handoff_failed(&stage(cx, &h)));
        }

        #[gpui::test]
        fn approves_close_on_quit(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            close(cx, &h);
            settle(cx, &h, Err(RepoFailure::operation("snapshot failed")));

            assert_eq!(events(cx, &h), vec![UpdateFlowEvent::CloseApproved]);
        }

        #[gpui::test]
        fn next_close_proceeds_on_quit(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            close(cx, &h);
            settle(cx, &h, Err(RepoFailure::operation("snapshot failed")));

            assert_eq!(close(cx, &h), CloseDecision::Proceed);
        }
    }

    mod transfer_wait {
        use super::*;

        #[gpui::test]
        fn restart_waits_with_window_open(cx: &mut TestAppContext) {
            let (exclusivity, _running) = transfer_running();
            let w = waiting_harness(cx, exclusivity, |_| None);

            restart_and_close(cx, &w.h);

            drive_until(cx, &w.h, waiting_to_restart);
            assert_eq!(events(cx, &w.h), vec![UpdateFlowEvent::RestartRequested]);
        }

        #[gpui::test]
        fn holds_close_meeting_running_transfer(cx: &mut TestAppContext) {
            let (exclusivity, _running) = transfer_running();
            let w = waiting_harness(cx, exclusivity, |_| None);

            let decision = restart_and_close(cx, &w.h);

            assert_eq!(decision, CloseDecision::Hold);
        }

        #[gpui::test]
        fn next_close_quits_after_restart_started_wait(cx: &mut TestAppContext) {
            let (exclusivity, _running) = transfer_running();
            let w = waiting_harness(cx, exclusivity, |_| None);
            restart_and_close(cx, &w.h);
            drive_until(cx, &w.h, waiting_to_restart);

            assert_eq!(close(cx, &w.h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn next_close_quits_after_close_started_wait(cx: &mut TestAppContext) {
            let (exclusivity, _running) = transfer_running();
            let w = waiting_harness(cx, exclusivity, |_| None);
            close_into_the_wait(cx, &w.h);

            assert_eq!(close(cx, &w.h), CloseDecision::Proceed);
        }

        #[gpui::test]
        fn transfer_end_resumes_handoff_holding_guard(cx: &mut TestAppContext) {
            let (exclusivity, running) = transfer_running();
            let w = waiting_harness(cx, exclusivity.clone(), |_| None);
            restart_and_close(cx, &w.h);

            drop(running);

            drive_until(cx, &w.h, handing_off);
            assert!(exclusivity.is_held());
        }

        #[gpui::test]
        fn failed_handoff_frees_guard(cx: &mut TestAppContext) {
            let (exclusivity, running) = transfer_running();
            let w = waiting_harness(cx, exclusivity.clone(), |_| None);
            restart_and_close(cx, &w.h);
            drop(running);
            drive_until(cx, &w.h, handing_off);

            w.handoff_export.notify_one();

            drive_until(cx, &w.h, handoff_failed);
            assert!(!exclusivity.is_held());
        }
    }

    mod scheduled_backup {
        use super::*;

        fn running_schedule_waiting(cx: &mut TestAppContext) -> Waiting {
            let w = waiting_harness(cx, TransferExclusivity::new(), |shared| {
                Some(gated_running_schedule_sharing(shared))
            });
            settle_schedule(&w.h, w.schedule.as_ref().unwrap(), ScheduleState::Running);
            w
        }

        #[gpui::test]
        fn stays_suspended_through_handoff(cx: &mut TestAppContext) {
            let w = running_schedule_waiting(cx);
            let schedule = w.schedule.as_ref().unwrap();
            restart_and_close(cx, &w.h);

            schedule.export_gate.notify_one();

            drive_until(cx, &w.h, handing_off);
            settle_schedule(&w.h, schedule, ScheduleState::Suspended);
            assert_schedule_state(schedule, ScheduleState::Suspended);
        }

        #[gpui::test]
        fn resumes_when_handoff_fails(cx: &mut TestAppContext) {
            let w = running_schedule_waiting(cx);
            let schedule = w.schedule.as_ref().unwrap();
            restart_and_close(cx, &w.h);
            schedule.export_gate.notify_one();
            drive_until(cx, &w.h, handing_off);

            w.handoff_export.notify_one();

            drive_until(cx, &w.h, handoff_failed);
            settle_schedule(&w.h, schedule, ScheduleState::Idle);
            assert_schedule_state(schedule, ScheduleState::Idle);
        }

        #[gpui::test]
        fn idle_schedule_not_suspended_while_waiting(cx: &mut TestAppContext) {
            let (exclusivity, _running) = transfer_running();
            let w = waiting_harness(cx, exclusivity, |_| Some(keyless_enabled_schedule()));
            let schedule = w.schedule.as_ref().unwrap();
            settle_schedule(&w.h, schedule, ScheduleState::Idle);

            restart_and_close(cx, &w.h);

            drive_until(cx, &w.h, waiting_to_restart);
            assert_schedule_state(schedule, ScheduleState::Idle);
        }

        #[gpui::test]
        fn resumes_when_quitting_out_of_wait(cx: &mut TestAppContext) {
            let w = running_schedule_waiting(cx);
            let schedule = w.schedule.as_ref().unwrap();
            close_into_the_wait(cx, &w.h);
            close(cx, &w.h);

            schedule.export_gate.notify_one();
            drive(cx, &w.h);

            settle_schedule(&w.h, schedule, ScheduleState::Idle);
            assert_schedule_state(schedule, ScheduleState::Idle);
        }
    }

    mod quit_from_wait {
        use super::*;

        fn quit_from_wait(cx: &mut TestAppContext) -> (Waiting, TransferExclusivity) {
            let (exclusivity, running) = transfer_running();
            let w = waiting_harness(cx, exclusivity.clone(), |_| None);
            close_into_the_wait(cx, &w.h);
            close(cx, &w.h);
            drop(running);
            drive(cx, &w.h);
            (w, exclusivity)
        }

        #[gpui::test]
        fn keeps_staged_update(cx: &mut TestAppContext) {
            let (w, _exclusivity) = quit_from_wait(cx);

            assert!(ready_with_the_staged_update(&stage(cx, &w.h)));
        }

        #[gpui::test]
        fn starts_no_handoff(cx: &mut TestAppContext) {
            let (w, _exclusivity) = quit_from_wait(cx);

            assert!(events(cx, &w.h).is_empty());
        }

        #[gpui::test]
        fn leaves_guard_free(cx: &mut TestAppContext) {
            let (_w, exclusivity) = quit_from_wait(cx);

            assert!(!exclusivity.is_held());
        }

        #[gpui::test]
        fn returns_guard_freed_just_before_close_unused(cx: &mut TestAppContext) {
            let (exclusivity, running) = transfer_running();
            let w = waiting_harness(cx, exclusivity.clone(), |_| None);
            close_into_the_wait(cx, &w.h);
            drop(running);
            pump(&w.h.rt);
            let taken_by_the_waiter = exclusivity.is_held();

            let decision = close(cx, &w.h);
            drive(cx, &w.h);

            assert_eq!(
                (taken_by_the_waiter, decision, exclusivity.is_held()),
                (true, CloseDecision::Proceed, false)
            );
            assert!(ready_with_the_staged_update(&stage(cx, &w.h)));
        }
    }

    mod abort_restart {
        use super::*;

        #[gpui::test]
        fn shows_ready_toast_again(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            let id = toast_ids(cx)[0];
            cx.update(|cx| cx.global_mut::<Toasts>().take(id));
            run(cx, &h, UpdateCommand::Restart);
            h.flow.update(cx, |flow, cx| flow.abort_restart(cx));

            assert_eq!(
                toast_actions(cx),
                vec![Some("Restart to update".to_owned())]
            );
        }

        #[gpui::test]
        fn falls_back_to_installing_on_quit(cx: &mut TestAppContext) {
            let h = harness(cx);
            ready(cx, &h);
            run(cx, &h, UpdateCommand::Restart);
            h.flow.update(cx, |flow, cx| flow.abort_restart(cx));
            close(cx, &h);

            assert!(matches!(
                stage(cx, &h),
                UpdateStage::HandingOff {
                    mode: ApplyMode::OnQuit,
                    ..
                }
            ));
        }
    }
}
