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

#[cfg(test)]
mod tests {
    use crate::test_support::in_test_app;
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use forge_components::{ToastKind, Toasts};
    use forge_speech_types::{AliasId, VoiceAlias};
    use forge_speech_types::{AliasState, EngineId, VoiceId};
    use forge_storage::Language;
    use forge_transfer::{
        PackItemKind, SetupExportRequest, SetupImportOutcome, SetupQueueChanges, StagedSetup,
        write_setup,
    };
    use forge_types::PlatformId;
    use gpui::{AppContext, Entity, TestAppContext};
    use ulid::Ulid;

    use super::{
        SETUP_TOAST_DURATION, SetupApplied, SetupImportFlow, SetupImportStep, SetupImported,
        discard_staged_setup,
    };
    use crate::pack_import_live::LiveRefresh;
    use crate::restore_problem::RestoreProblem;
    use crate::setup_confirm::{SetupCount, SetupPart};
    use crate::test_support::install_language;
    use crate::test_support::pack_flow::{PackWorld, pack_world, queue_named, seed_queued_action};
    use crate::test_support::{
        alive_tasks, install_presentation, pump_until, runtime, settle_until,
        wait_until_worker_drains_to, worker_runtime,
    };
    use forge_components::tr;

    const PAST_ANY_TOAST_TIMER: Duration = Duration::from_secs(120);
    const SNAPSHOT_NAME: &str = "forge-pre-setup-snapshot.forgebundle";

    struct Rig {
        rt: tokio::runtime::Runtime,
        world: PackWorld,
        flow: Entity<SetupImportFlow>,
    }

    fn rig(cx: &mut TestAppContext) -> Rig {
        rig_with_jobs_on(cx, None)
    }

    fn rig_with_jobs_on(cx: &mut TestAppContext, jobs: Option<&tokio::runtime::Runtime>) -> Rig {
        install_language(Language::En);
        install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let world = pack_world(&rt);
        let services = jobs.map_or_else(|| world.services.clone(), |jobs| world.with_runtime(jobs));
        let data_dir = world.data_dir();
        let flow = cx.new(|_| SetupImportFlow::new(services, data_dir));
        Rig { rt, world, flow }
    }

    fn exported_setup(rig: &Rig) -> PathBuf {
        let queue = queue_named("Alerts");
        seed_queued_action(&rig.rt, &rig.world, "Greeter", &queue);
        seed_queued_action(&rig.rt, &rig.world, "Farewell", &queue);
        seed_queued_action(&rig.rt, &rig.world, "Shoutout", &queue);
        rig.rt.block_on(async {
            rig.world
                .provider()
                .viewer_repo()
                .record_messages(&[forge_storage::ViewerMessage {
                    platform: PlatformId::Twitch,
                    viewer_id: "viewer".to_owned(),
                    username: "viewer".to_owned(),
                }])
                .await
                .unwrap();
            rig.world
                .provider()
                .voice_alias_repo()
                .upsert(&VoiceAlias {
                    id: AliasId::generate(),
                    alias_key: "twitch:viewer".to_owned(),
                    viewer_name: "viewer".to_owned(),
                    engine_id: EngineId("piper".to_owned()),
                    voice_id: VoiceId("amy".to_owned()),
                    pitch_semitones: None,
                    rate_multiplier: None,
                    state: AliasState::Active,
                })
                .await
                .unwrap();
            write_setup(SetupExportRequest {
                provider: Arc::clone(rig.world.provider()),
                overlay_root: rig.world.overlay_root(),
                destination: rig
                    .world
                    .data_dir()
                    .join(format!("{}.forgebundle", Ulid::generate())),
            })
            .await
            .unwrap()
        })
    }

    fn step(cx: &mut TestAppContext, rig: &Rig) -> &'static str {
        rig.flow.read_with(cx, |flow, _| match &flow.step {
            SetupImportStep::Idle => "idle",
            SetupImportStep::Staging => "staging",
            SetupImportStep::Confirming(confirming) if confirming.is_applying() => "applying",
            SetupImportStep::Confirming(_) => "confirming",
        })
    }

    fn staging_dir(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
        rig.flow.read_with(cx, |flow, _| {
            let SetupImportStep::Confirming(confirming) = &flow.step else {
                panic!("the flow is not confirming");
            };
            confirming
                .staged
                .as_ref()
                .expect("the confirmation holds the staged setup")
                .staging_dir()
                .to_path_buf()
        })
    }

    fn confirming(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
        let bundle = exported_setup(rig);
        rig.flow.update(cx, |flow, cx| flow.open(bundle, cx));
        settle_until(cx, &rig.rt, |cx| step(cx, rig) == "confirming");
        staging_dir(cx, rig)
    }

    fn take_staged_as_confirm_does(cx: &mut TestAppContext, rig: &Rig) -> StagedSetup {
        rig.flow.update(cx, |flow, _| {
            let SetupImportStep::Confirming(confirming) = &mut flow.step else {
                panic!("the flow is not confirming");
            };
            confirming
                .staged
                .take()
                .expect("the confirmation holds the staged setup")
        })
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String, bool)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| {
                    (
                        toast.kind,
                        toast.message.to_string(),
                        toast.action.is_some(),
                    )
                })
                .collect()
        })
    }

    fn toast_kinds(cx: &mut TestAppContext) -> Vec<ToastKind> {
        toasts(cx).into_iter().map(|toast| toast.0).collect()
    }

    fn outcome(restart_recommended: bool, cleanup_failures: Vec<String>) -> SetupImportOutcome {
        SetupImportOutcome {
            safety_snapshot: PathBuf::from(SNAPSHOT_NAME),
            refresh: BTreeSet::new(),
            queues: SetupQueueChanges::default(),
            restart_recommended,
            cleanup_failures,
            skipped_settings: Vec::new(),
        }
    }

    fn count_of(counts: &[SetupCount], part: SetupPart) -> usize {
        counts
            .iter()
            .find(|count| count.part == part)
            .map(|count| count.count)
            .expect("every setup part is counted")
    }

    fn executable_under_review(
        cx: &mut TestAppContext,
        rig: &Rig,
    ) -> Vec<forge_transfer::ExecutableContent> {
        rig.flow.read_with(cx, |flow, _| {
            let SetupImportStep::Confirming(confirming) = &flow.step else {
                panic!("the flow is not confirming");
            };
            confirming.executable.clone()
        })
    }

    fn queue_exists(rig: &Rig, name: &str) -> bool {
        rig.rt
            .block_on(rig.world.provider().queue_repo().list())
            .unwrap()
            .iter()
            .any(|queue| queue.name == name)
    }

    fn confirming_counts(cx: &mut TestAppContext, rig: &Rig, part: SetupPart) -> usize {
        rig.flow.read_with(cx, |flow, _| {
            let SetupImportStep::Confirming(confirming) = &flow.step else {
                panic!("the flow is not confirming");
            };
            count_of(&confirming.counts, part)
        })
    }

    mod open {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::actions(SetupPart::Item(PackItemKind::Action), 3)]
        #[case::triggers(SetupPart::Item(PackItemKind::Trigger), 0)]
        #[case::voice_aliases(SetupPart::VoiceAliases, 1)]
        #[case::clip_hotkeys(SetupPart::ClipHotkeys, 0)]
        fn counts_replaced_part(#[case] part: SetupPart, #[case] expected: usize) {
            in_test_app(move |cx| {
                let rig = rig(cx);

                confirming(cx, &rig);

                assert_eq!(confirming_counts(cx, &rig, part), expected);
            });
        }

        #[gpui::test]
        fn counts_replaced_queues(cx: &mut TestAppContext) {
            let rig = rig(cx);

            confirming(cx, &rig);

            let stored_queues = rig
                .rt
                .block_on(rig.world.provider().queue_repo().list())
                .unwrap()
                .len();
            assert_eq!(
                confirming_counts(cx, &rig, SetupPart::Item(PackItemKind::Queue)),
                stored_queues
            );
        }
    }

    mod review {
        use super::*;

        #[gpui::test]
        fn lists_carried_script(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let now = time::OffsetDateTime::now_utc();
            rig.rt
                .block_on(
                    rig.world
                        .provider()
                        .script_repo()
                        .save(forge_storage::ScriptRecord {
                            id: forge_types::ScriptId::new(),
                            name: "setup_greet".to_owned(),
                            body: "let greeting = 1;".to_owned(),
                            contract: forge_types::ScriptContract::default(),
                            enabled: true,
                            created_at: now,
                            last_modified: now,
                        }),
                )
                .unwrap();
            confirming(cx, &rig);

            assert_eq!(
                executable_under_review(cx, &rig),
                [forge_transfer::ExecutableContent::Script {
                    name: "setup_greet".to_owned()
                }]
            );
        }
    }

    mod confirmation {
        use super::*;

        #[gpui::test]
        fn cancel_discards_staged_setup(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let staging = confirming(cx, &rig);

            rig.flow.update(cx, |flow, cx| flow.cancel(cx));
            settle_until(cx, &rig.rt, |_| !staging.exists());

            assert_eq!(step(cx, &rig), "idle");
        }

        #[gpui::test]
        fn cancel_ignored_while_applying(cx: &mut TestAppContext) {
            let rig = rig(cx);
            confirming(cx, &rig);
            rig.flow.update(cx, |flow, cx| flow.confirm(cx));

            rig.flow.update(cx, |flow, cx| flow.cancel(cx));

            assert_eq!(step(cx, &rig), "applying");
        }
    }

    mod drop {
        use super::*;

        #[gpui::test]
        fn discards_staged_setup(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let staging = confirming(cx, &rig);
            let Rig { rt, world, flow } = rig;

            cx.update(move |_| std::mem::drop(flow));
            pump_until(&rt, || !staging.exists());
            std::mem::drop(world);

            assert!(!staging.exists());
        }
    }

    mod confirm {
        use super::*;

        struct Confirmed {
            staging: PathBuf,
            imported: Rc<Cell<bool>>,
        }

        fn confirm_setup(cx: &mut TestAppContext, rig: &Rig) -> Confirmed {
            let staging = confirming(cx, rig);
            seed_queued_action(&rig.rt, &rig.world, "Added later", &queue_named("Later"));
            let imported = Rc::new(Cell::new(false));
            let seen = Rc::clone(&imported);
            cx.update(|cx| {
                cx.subscribe(&rig.flow, move |_, _: &SetupImported, _| seen.set(true))
                    .detach();
            });
            rig.flow.update(cx, |flow, cx| flow.confirm(cx));
            settle_until(cx, &rig.rt, |cx| {
                step(cx, rig) == "idle" && !staging.exists()
            });
            Confirmed { staging, imported }
        }

        #[gpui::test]
        fn replaces_configuration(cx: &mut TestAppContext) {
            let rig = rig(cx);

            confirm_setup(cx, &rig);

            assert!(!queue_exists(&rig, "Later"));
        }

        #[gpui::test]
        fn emits_setup_imported(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let confirmed = confirm_setup(cx, &rig);

            assert!(confirmed.imported.get());
        }

        #[gpui::test]
        fn shows_success_toast(cx: &mut TestAppContext) {
            let rig = rig(cx);

            confirm_setup(cx, &rig);

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }

        #[gpui::test]
        fn discards_staging(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let confirmed = confirm_setup(cx, &rig);

            assert!(!confirmed.staging.exists());
        }
    }

    mod failed_import {
        use super::*;

        fn fail_import(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
            let staging = confirming(cx, rig);
            let staged = take_staged_as_confirm_does(cx, rig);
            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    SetupApplied::Failed {
                        staged: Box::new(staged),
                        message: forge_ui_base::RepoFailure::localized("disk full"),
                    },
                    cx,
                )
            });
            staging
        }

        #[gpui::test]
        fn shows_error_in_card(cx: &mut TestAppContext) {
            let rig = rig(cx);

            fail_import(cx, &rig);

            let failure = rig.flow.read_with(cx, |flow, _| match &flow.step {
                SetupImportStep::Confirming(confirming) => confirming.failure.clone(),
                SetupImportStep::Idle | SetupImportStep::Staging => None,
            });
            assert_eq!(
                (
                    step(cx, &rig),
                    failure.is_some_and(|shown| shown.contains("disk full"))
                ),
                ("confirming", true)
            );
        }

        #[gpui::test]
        fn keeps_staging(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let staging = fail_import(cx, &rig);

            assert!(staging.exists());
        }
    }

    mod success_toast {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::nothing_needed_expires(false, LiveRefresh::Applied, vec![])]
        #[case::restart_recommended(true, LiveRefresh::Applied, vec![(ToastKind::Success, true)])]
        #[case::live_needs_restart(false, LiveRefresh::NeedsRestart, vec![(ToastKind::Success, true)])]
        fn sticky_with_restart_offer(
            #[case] restart_recommended: bool,
            #[case] live: LiveRefresh,
            #[case] expected: Vec<(ToastKind, bool)>,
        ) {
            in_test_app(move |cx| {
                let rig = rig(cx);

                rig.flow.update(cx, |flow, cx| {
                    flow.applied(
                        SetupApplied::Done {
                            outcome: outcome(restart_recommended, Vec::new()),
                            live,
                        },
                        cx,
                    )
                });
                cx.executor()
                    .advance_clock(SETUP_TOAST_DURATION + PAST_ANY_TOAST_TIMER);
                cx.run_until_parked();

                let left: Vec<(ToastKind, bool)> = toasts(cx)
                    .into_iter()
                    .map(|(kind, _, action)| (kind, action))
                    .collect();
                assert_eq!(left, expected);
            });
        }

        #[gpui::test]
        fn warns_about_leftover_files(cx: &mut TestAppContext) {
            let rig = rig(cx);

            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    SetupApplied::Done {
                        outcome: outcome(false, vec!["staging/leftover".to_owned()]),
                        live: LiveRefresh::Applied,
                    },
                    cx,
                )
            });

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success, ToastKind::Warn]);
        }

        #[gpui::test]
        fn counts_skipped_settings_per_reason(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let mut imported = outcome(false, Vec::new());
            imported.skipped_settings = [
                ("ui.last_note", forge_storage::SettingSkip::Undeclared),
                ("zz.undeclared", forge_storage::SettingSkip::Undeclared),
                (
                    "audio.output_device_id",
                    forge_storage::SettingSkip::NotPortable,
                ),
                ("owner.flag", forge_storage::SettingSkip::Undecodable),
            ]
            .map(|(key, reason)| forge_transfer::SkippedSetting {
                key: key.to_owned(),
                reason,
            })
            .into();

            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    SetupApplied::Done {
                        outcome: imported,
                        live: LiveRefresh::Applied,
                    },
                    cx,
                )
            });

            let warnings: Vec<String> = toasts(cx)
                .into_iter()
                .filter(|(kind, _, _)| *kind == ToastKind::Warn)
                .map(|(_, message, _)| message)
                .collect();
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            let digits: String = warnings[0].chars().filter(char::is_ascii_digit).collect();
            assert_eq!(digits, "4211", "{}", warnings[0]);
        }

        #[gpui::test]
        fn no_settings_warning_without_skips(cx: &mut TestAppContext) {
            let rig = rig(cx);

            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    SetupApplied::Done {
                        outcome: outcome(false, Vec::new()),
                        live: LiveRefresh::Applied,
                    },
                    cx,
                )
            });

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }
    }

    mod incomplete_rollback {
        use super::*;

        #[gpui::test]
        fn sticky_error_names_snapshot(cx: &mut TestAppContext) {
            let rig = rig(cx);
            confirming(cx, &rig);
            let staged = take_staged_as_confirm_does(cx, &rig);
            rig.rt.block_on(discard_staged_setup(staged)).unwrap();
            let snapshot = rig.world.data_dir().join(SNAPSHOT_NAME);

            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    SetupApplied::RollbackIncomplete {
                        message: "rollback failed".to_owned(),
                        snapshot: snapshot.clone(),
                    },
                    cx,
                )
            });
            cx.executor().advance_clock(PAST_ANY_TOAST_TIMER);
            cx.run_until_parked();

            let shown = snapshot.display().to_string();
            let toasts: Vec<(ToastKind, bool, bool)> = toasts(cx)
                .into_iter()
                .map(|(kind, message, action)| (kind, message.contains(&shown), action))
                .collect();
            assert_eq!(
                (step(cx, &rig), toasts),
                ("idle", vec![(ToastKind::Error, true, true)])
            );
        }
    }

    mod open_while_confirming {
        use super::*;

        fn open_second(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
            let staging = confirming(cx, rig);
            rig.flow.update(cx, |flow, cx| {
                flow.open(PathBuf::from("second.forgebundle"), cx)
            });
            staging
        }

        #[gpui::test]
        fn warns(cx: &mut TestAppContext) {
            let rig = rig(cx);

            open_second(cx, &rig);

            assert_eq!(toast_kinds(cx), vec![ToastKind::Warn]);
        }

        #[gpui::test]
        fn keeps_confirmation(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let staging = open_second(cx, &rig);

            assert_eq!(
                (step(cx, &rig), staging_dir(cx, &rig)),
                ("confirming", staging)
            );
        }
    }

    mod unreadable_setup {
        use super::*;

        #[gpui::test]
        fn toasts_refusal_in_ui_language(cx: &mut TestAppContext) {
            let worker = worker_runtime();
            let rig = rig_with_jobs_on(cx, Some(&worker));
            install_language(Language::Uk);
            let junk = rig.world.data_dir().join("junk.forgebundle");
            std::fs::write(&junk, b"not a bundle").unwrap();
            let background_tasks = alive_tasks(&worker);

            rig.flow.update(cx, |flow, cx| flow.open(junk, cx));
            wait_until_worker_drains_to(&worker, background_tasks);
            cx.run_until_parked();

            let shown: Vec<(ToastKind, String)> = toasts(cx)
                .into_iter()
                .map(|(kind, message, _)| (kind, message))
                .collect();
            assert_eq!(
                (step(cx, &rig), shown),
                (
                    "idle",
                    vec![(
                        ToastKind::Error,
                        tr!(
                            "common_import_failed",
                            error = RestoreProblem::NotABundle.message()
                        )
                    )]
                )
            );
        }
    }
}
