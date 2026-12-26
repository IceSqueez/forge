use forge_components::STICKY_TOAST;
use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{ActivePresentation, PushToast, ToastAction, ToastKind, overlay, tr};
use forge_storage::SettingSkip;
use forge_transfer::{
    ExecutableContent, SetupImportOutcome, SetupImportRequest, SkippedSetting, StagedSetup,
    TransferError, apply_setup_import, discard_staged_setup, setup_executable_content, stage_setup,
};
use gpui::{App, ClickEvent, Context, EventEmitter, Window, div, prelude::*};

use crate::import_busy::{busy_overlay, refuse_while_busy};
use crate::maintenance_failure::transfer_failure;
use crate::pack_import_live::{LiveRefresh, SetupLiveHandles, refresh_setup_live, voice_baseline};
use crate::pack_services::PackServices;
use crate::restore_close::RestoreClose;
use crate::restore_problem::RestoreProblem;
use crate::setup_confirm::{SetupConfirmCard, SetupCount, setup_counts};
use crate::setup_export::SETUP_TOAST_DURATION;
use forge_ui_base::RepoFailure;

const DISCARD_CONTEXT: &str = "staged setup discard";

enum SetupApplied {
    Done {
        outcome: SetupImportOutcome,
        live: LiveRefresh,
    },
    Failed {
        staged: Box<StagedSetup>,
        message: RepoFailure,
    },
    RollbackIncomplete {
        message: String,
        snapshot: PathBuf,
    },
}

struct Confirming {
    counts: Vec<SetupCount>,
    executable: Vec<ExecutableContent>,
    staged: Option<StagedSetup>,
    failure: Option<String>,
}

impl Confirming {
    fn is_applying(&self) -> bool {
        self.staged.is_none()
    }
}

struct StagedReview {
    staged: StagedSetup,
    executable: Vec<ExecutableContent>,
}

enum SetupImportStep {
    Idle,
    Staging,
    Confirming(Box<Confirming>),
}

pub(crate) struct SetupImported;

pub(crate) struct SetupImportFlow {
    services: PackServices,
    live: SetupLiveHandles,
    data_dir: PathBuf,
    step: SetupImportStep,
}

impl EventEmitter<SetupImported> for SetupImportFlow {}

fn needs_restart(outcome: &SetupImportOutcome, live: LiveRefresh) -> bool {
    outcome.restart_recommended || live == LiveRefresh::NeedsRestart
}

impl SetupImportFlow {
    pub(crate) fn new(services: PackServices, data_dir: PathBuf) -> Self {
        Self {
            services,
            live: SetupLiveHandles::default(),
            data_dir,
            step: SetupImportStep::Idle,
        }
    }

    pub(crate) fn set_live(&mut self, live: SetupLiveHandles) {
        self.live = live;
    }

    pub(crate) fn is_busy(&self) -> bool {
        !matches!(self.step, SetupImportStep::Idle)
    }

    pub(crate) fn open(&mut self, bundle: PathBuf, cx: &mut Context<Self>) {
        if self.is_busy() {
            refuse_while_busy(cx);
            return;
        }
        self.step = SetupImportStep::Staging;
        let data_dir = self.data_dir.clone();
        let services = self.services.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                let staged = stage_setup(bundle, data_dir)
                    .await
                    .map_err(|error| RestoreProblem::of(&error))?;
                let executable =
                    setup_executable_content(staged.documents(), services.registries());
                Ok::<_, RestoreProblem>(StagedReview { staged, executable })
            },
            |this, result, cx| {
                this.staged(
                    result.map_err(|problem| RepoFailure::localized(problem.message())),
                    cx,
                )
            },
            cx,
        );
        cx.notify();
    }

    fn staged(&mut self, result: Result<StagedReview, RepoFailure>, cx: &mut Context<Self>) {
        match result {
            Ok(StagedReview { staged, executable }) => {
                self.step = SetupImportStep::Confirming(Box::new(Confirming {
                    counts: setup_counts(staged.documents()),
                    executable,
                    staged: Some(staged),
                    failure: None,
                }));
            }
            Err(message) => {
                self.step = SetupImportStep::Idle;
                tracing::warn!(error = %message, "setup could not be staged");
                cx.push_toast(
                    ToastKind::Error,
                    tr!("common_import_failed", error = message.text()),
                );
            }
        }
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let SetupImportStep::Confirming(confirming) = &mut self.step else {
            return;
        };
        let Some(staged) = confirming.staged.take() else {
            return;
        };
        confirming.failure = None;
        let services = self.services.clone();
        let live = self.live.clone();
        let data_dir = self.data_dir.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move { apply_staged(services, live, data_dir, staged).await },
            |this, result, cx| this.applied(result, cx),
            cx,
        );
        cx.notify();
    }

    fn applied(&mut self, result: SetupApplied, cx: &mut Context<Self>) {
        match result {
            SetupApplied::Done { outcome, live } => {
                self.step = SetupImportStep::Idle;
                self.report_success(&outcome, live, cx);
                cx.emit(SetupImported);
            }
            SetupApplied::Failed { staged, message } => {
                tracing::warn!(error = %message, "setup import failed and was undone");
                match &mut self.step {
                    SetupImportStep::Confirming(confirming) => {
                        confirming.staged = Some(*staged);
                        confirming.failure =
                            Some(tr!("setup_import_failed", error = message.text()));
                    }
                    SetupImportStep::Idle | SetupImportStep::Staging => self.discard(*staged),
                }
            }
            SetupApplied::RollbackIncomplete { message, snapshot } => {
                self.step = SetupImportStep::Idle;
                report_rollback_incomplete(&message, snapshot, cx);
            }
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let SetupImportStep::Confirming(confirming) = &self.step
            && confirming.is_applying()
        {
            return;
        }
        let step = std::mem::replace(&mut self.step, SetupImportStep::Idle);
        if let SetupImportStep::Confirming(mut confirming) = step
            && let Some(staged) = confirming.staged.take()
        {
            self.discard(staged);
        }
        cx.notify();
    }

    fn discard(&self, staged: StagedSetup) {
        forge_ui_base::detached(
            &self.services.rt_handle,
            DISCARD_CONTEXT,
            discard_staged_setup(staged),
        );
    }

    fn report_success(
        &mut self,
        outcome: &SetupImportOutcome,
        live: LiveRefresh,
        cx: &mut Context<Self>,
    ) {
        let restart = needs_restart(outcome, live);
        tracing::info!(
            ?live,
            restart_recommended = outcome.restart_recommended,
            cleanup_failures = outcome.cleanup_failures.len(),
            "setup imported"
        );
        if restart {
            let action = ToastAction::new(tr!("setup_import_restart"), |_window, app| {
                request_restart(app)
            });
            cx.push_toast_full(
                ToastKind::Success,
                tr!("setup_import_done_restart"),
                None,
                Some(action),
                STICKY_TOAST,
            );
        } else {
            let snapshot = outcome.safety_snapshot.clone();
            let action =
                ToastAction::new(tr!("pack_import_reveal_snapshot"), move |_window, app| {
                    app.reveal_path(&snapshot)
                });
            cx.push_toast_full(
                ToastKind::Success,
                tr!("setup_import_done"),
                None,
                Some(action),
                SETUP_TOAST_DURATION,
            );
        }
        if !outcome.cleanup_failures.is_empty() {
            for failure in &outcome.cleanup_failures {
                tracing::warn!(%failure, "setup import left a leftover behind");
            }
            let count = outcome.cleanup_failures.len().to_string();
            cx.push_toast(
                ToastKind::Warn,
                tr!("setup_import_cleanup_failed", count = count.as_str()),
            );
        }
        report_skipped_settings(&outcome.skipped_settings, cx);
    }
}

fn skipped_count(skipped: &[SkippedSetting], reason: SettingSkip) -> String {
    skipped
        .iter()
        .filter(|setting| setting.reason == reason)
        .count()
        .to_string()
}

fn report_skipped_settings(skipped: &[SkippedSetting], cx: &mut Context<SetupImportFlow>) {
    if skipped.is_empty() {
        return;
    }
    for setting in skipped {
        tracing::warn!(key = %setting.key, reason = ?setting.reason, "setup import skipped a setting");
    }
    let count = skipped.len().to_string();
    let undeclared = skipped_count(skipped, SettingSkip::Undeclared);
    let machine_local = skipped_count(skipped, SettingSkip::NotPortable);
    let undecodable = skipped_count(skipped, SettingSkip::Undecodable);
    cx.push_toast(
        ToastKind::Warn,
        tr!(
            "setup_import_settings_skipped",
            count = count.as_str(),
            undeclared = undeclared.as_str(),
            machine_local = machine_local.as_str(),
            undecodable = undecodable.as_str()
        ),
    );
}

fn request_restart(app: &mut App) {
    match RestoreClose::route(app) {
        Some(close) => close.update(app, |close, cx| close.restart(cx)),
        None => tracing::warn!("restart route is missing; restart forge by hand"),
    }
}

fn report_rollback_incomplete(message: &str, snapshot: PathBuf, cx: &mut Context<SetupImportFlow>) {
    tracing::error!(error = %message, "setup import could not be fully undone");
    let shown = snapshot.display().to_string();
    let text = tr!(
        "setup_import_rollback_incomplete",
        error = message,
        snapshot = shown.as_str()
    );
    let action = ToastAction::new(tr!("pack_import_reveal_snapshot"), move |_window, app| {
        app.reveal_path(&snapshot)
    });
    cx.push_toast_full(ToastKind::Error, text, None, Some(action), STICKY_TOAST);
}

impl Drop for SetupImportFlow {
    fn drop(&mut self) {
        if let SetupImportStep::Confirming(confirming) = &mut self.step
            && let Some(staged) = confirming.staged.take()
        {
            self.discard(staged);
        }
    }
}

async fn apply_staged(
    services: PackServices,
    live: SetupLiveHandles,
    data_dir: PathBuf,
    staged: StagedSetup,
) -> SetupApplied {
    let baseline = voice_baseline(services.backend.as_ref()).await;
    let overlay_root = services.overlays.root().await;
    let applied = apply_setup_import(SetupImportRequest {
        provider: Arc::clone(&services.backend),
        settings_catalog: &services.settings_catalog,
        hotkey_settings: &[
            forge_binding_capture::KEYBOARD_SHORTCUTS.spec(),
            forge_hotkey::HOLD_CEILING.spec(),
        ],
        registries: services.registries(),
        staged: &staged,
        data_dir,
        overlay_root,
    })
    .await;
    match applied {
        Ok(outcome) => {
            discard_quietly(staged).await;
            let live = refresh_setup_live(&services, &live, &outcome, baseline.as_ref()).await;
            SetupApplied::Done { outcome, live }
        }
        Err(TransferError::SetupRollbackIncomplete {
            cause,
            failure,
            snapshot,
        }) => {
            discard_quietly(staged).await;
            SetupApplied::RollbackIncomplete {
                message: format!("{cause}; {failure}"),
                snapshot,
            }
        }
        Err(error) => {
            tracing::warn!(%error, "setup import failed");
            SetupApplied::Failed {
                staged: Box::new(staged),
                message: transfer_failure(error),
            }
        }
    }
}

async fn discard_quietly(staged: StagedSetup) {
    if let Err(error) = discard_staged_setup(staged).await {
        tracing::warn!(%error, "staged setup could not be discarded");
    }
}

impl Render for SetupImportFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        let confirming = match &self.step {
            SetupImportStep::Confirming(confirming) => confirming,
            SetupImportStep::Staging => {
                return busy_overlay(
                    tr!("import_busy_setup_title"),
                    tr!("import_busy_setup_detail"),
                    &palette,
                    density,
                    cx,
                );
            }
            SetupImportStep::Idle => return div().into_any_element(),
        };
        let density = cx.density();
        let card = SetupConfirmCard {
            counts: &confirming.counts,
            executable: &confirming.executable,
            applying: confirming.is_applying(),
            failure: confirming.failure.as_deref(),
        }
        .render(
            &palette,
            density,
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
            cx,
        );
        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                overlay(card, &palette).on_dismiss("setup-confirm-scrim", move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel(cx));
                }),
            )
            .into_any_element()
    }
}
