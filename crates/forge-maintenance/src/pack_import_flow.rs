use forge_components::STICKY_TOAST;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{ActivePresentation, PushToast, ToastAction, ToastKind, tr};
use forge_transfer::{
    PackImportOutcome, PackImportPlan, PackImportRequest, StagedPack, TransferError,
    apply_pack_import, backups_dir, discard_staged_pack, plan_pack_import, stage_pack,
};
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

use crate::import_busy::{busy_overlay, refuse_while_busy};
use crate::maintenance_failure::transfer_failure;
use crate::pack_import_live::{LiveRefresh, LiveTargets, refresh_live};
use crate::pack_import_modal::{PackHeader, PackImportModal, PackImportModalEvent, carry_choices};
use crate::pack_services::PackServices;
use crate::restore_problem::RestoreProblem;
use forge_ui_base::RepoFailure;

const PACK_TOAST_DURATION: Duration = Duration::from_secs(10);
const DISCARD_CONTEXT: &str = "staged pack discard";

struct Planned {
    staged: StagedPack,
    plan: PackImportPlan,
}

enum PlanFailure {
    Refused(RestoreProblem),
    SourceUnreadable(RepoFailure),
}

impl PlanFailure {
    fn into_failure(self) -> RepoFailure {
        match self {
            Self::Refused(problem) => RepoFailure::localized(problem.message()),
            Self::SourceUnreadable(failure) => failure,
        }
    }
}

enum Applied {
    Done {
        outcome: PackImportOutcome,
        live: LiveRefresh,
    },
    Stale {
        staged: StagedPack,
        plan: PackImportPlan,
    },
    Failed {
        staged: StagedPack,
        message: RepoFailure,
    },
    RollbackIncomplete {
        message: String,
        snapshot_taken: bool,
    },
}

#[derive(Debug)]
struct ImportCounts {
    written: usize,
    skipped: usize,
}

impl ImportCounts {
    fn of(outcome: &PackImportOutcome) -> Self {
        Self {
            written: outcome.written.len(),
            skipped: outcome.skipped.len(),
        }
    }
}

fn success_message(counts: &ImportCounts, live: LiveRefresh) -> String {
    let written = counts.written.to_string();
    let skipped = counts.skipped.to_string();
    match live {
        LiveRefresh::Applied => tr!(
            "pack_import_done",
            written = written.as_str(),
            skipped = skipped.as_str()
        ),
        LiveRefresh::NeedsRestart => tr!(
            "pack_import_done_restart",
            written = written.as_str(),
            skipped = skipped.as_str()
        ),
    }
}

struct Preview {
    modal: Entity<PackImportModal>,
    staged: Option<StagedPack>,
    _sub: Subscription,
}

enum PackImportStep {
    Idle,
    Planning,
    Previewing(Box<Preview>),
}

pub(crate) struct PackImported;

pub(crate) struct PackImportFlow {
    services: PackServices,
    data_dir: PathBuf,
    step: PackImportStep,
}

impl EventEmitter<PackImported> for PackImportFlow {}

impl PackImportFlow {
    pub(crate) fn new(services: PackServices, data_dir: PathBuf) -> Self {
        Self {
            services,
            data_dir,
            step: PackImportStep::Idle,
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        !matches!(self.step, PackImportStep::Idle)
    }

    pub(crate) fn open(&mut self, bundle: PathBuf, cx: &mut Context<Self>) {
        if self.is_busy() {
            refuse_while_busy(cx);
            return;
        }
        self.step = PackImportStep::Planning;
        let services = self.services.clone();
        let data_dir = self.data_dir.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move { stage_and_plan(services, bundle, data_dir).await },
            |this, result, cx| this.planned(result.map_err(PlanFailure::into_failure), cx),
            cx,
        );
        cx.notify();
    }

    fn planned(&mut self, result: Result<Planned, RepoFailure>, cx: &mut Context<Self>) {
        match result {
            Ok(Planned { staged, plan }) => {
                let header = PackHeader::of(staged.manifest());
                let modal = cx.new(|_| PackImportModal::new(header, plan));
                let sub =
                    cx.subscribe(
                        &modal,
                        |this, _, event: &PackImportModalEvent, cx| match event {
                            PackImportModalEvent::Confirmed => this.apply(cx),
                            PackImportModalEvent::Cancelled => this.cancel(cx),
                        },
                    );
                self.step = PackImportStep::Previewing(Box::new(Preview {
                    modal,
                    staged: Some(staged),
                    _sub: sub,
                }));
            }
            Err(message) => {
                self.step = PackImportStep::Idle;
                tracing::warn!(error = %message, "pack import planning failed");
                cx.push_toast(
                    ToastKind::Error,
                    tr!("common_import_failed", error = message.text()),
                );
            }
        }
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let PackImportStep::Previewing(preview) = &mut self.step else {
            return;
        };
        if preview.modal.read(cx).is_applying() {
            return;
        }
        let Some(staged) = preview.staged.take() else {
            return;
        };
        let plan = preview.modal.read(cx).plan().clone();
        preview.modal.update(cx, |modal, cx| modal.begin_apply(cx));
        let services = self.services.clone();
        let data_dir = self.data_dir.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move { apply_staged(services, data_dir, staged, plan).await },
            |this, result, cx| this.applied(result, cx),
            cx,
        );
        cx.notify();
    }

    fn applied(&mut self, result: Applied, cx: &mut Context<Self>) {
        match result {
            Applied::Done { outcome, live } => {
                self.step = PackImportStep::Idle;
                self.report_success(outcome, live, cx);
                cx.emit(PackImported);
            }
            Applied::Stale { staged, plan } => {
                if let Some(modal) = self.restore_staged(staged) {
                    modal.update(cx, |modal, cx| modal.replan(plan, cx));
                    cx.push_toast(ToastKind::Warn, tr!("pack_import_stale"));
                }
            }
            Applied::Failed { staged, message } => {
                tracing::warn!(error = %message, "pack import failed and was undone");
                if let Some(modal) = self.restore_staged(staged) {
                    let shown = tr!("pack_import_failed", error = message.text());
                    modal.update(cx, |modal, cx| modal.fail(shown, cx));
                }
            }
            Applied::RollbackIncomplete {
                message,
                snapshot_taken,
            } => {
                self.step = PackImportStep::Idle;
                self.report_rollback_incomplete(&message, snapshot_taken, cx);
            }
        }
        cx.notify();
    }

    fn restore_staged(&mut self, staged: StagedPack) -> Option<Entity<PackImportModal>> {
        match &mut self.step {
            PackImportStep::Previewing(preview) => {
                preview.staged = Some(staged);
                Some(preview.modal.clone())
            }
            PackImportStep::Idle | PackImportStep::Planning => {
                self.discard(staged);
                None
            }
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let step = std::mem::replace(&mut self.step, PackImportStep::Idle);
        if let PackImportStep::Previewing(mut preview) = step
            && let Some(staged) = preview.staged.take()
        {
            self.discard(staged);
        }
        cx.notify();
    }

    fn discard(&self, staged: StagedPack) {
        forge_ui_base::detached(
            &self.services.rt_handle,
            DISCARD_CONTEXT,
            discard_staged_pack(staged),
        );
    }

    fn report_success(
        &self,
        outcome: PackImportOutcome,
        live: LiveRefresh,
        cx: &mut Context<Self>,
    ) {
        let counts = ImportCounts::of(&outcome);
        tracing::info!(
            written = counts.written,
            skipped = counts.skipped,
            ?live,
            "pack imported"
        );
        let message = success_message(&counts, live);
        let duration = match live {
            LiveRefresh::Applied => PACK_TOAST_DURATION,
            LiveRefresh::NeedsRestart => STICKY_TOAST,
        };
        let action = outcome.safety_snapshot.map(|snapshot| {
            ToastAction::new(tr!("pack_import_reveal_snapshot"), move |_window, app| {
                app.reveal_path(&snapshot)
            })
        });
        cx.push_toast_full(ToastKind::Success, message, None, action, duration);
    }

    fn report_rollback_incomplete(
        &self,
        message: &str,
        snapshot_taken: bool,
        cx: &mut Context<Self>,
    ) {
        tracing::error!(error = %message, "pack import could not be fully undone");
        let folder = backups_dir(&self.data_dir);
        let shown = folder.display().to_string();
        let text = if snapshot_taken {
            tr!(
                "pack_import_rollback_incomplete",
                error = message,
                folder = shown.as_str()
            )
        } else {
            tr!(
                "pack_import_rollback_incomplete_no_snapshot",
                error = message
            )
        };
        let action = snapshot_taken.then(|| {
            ToastAction::new(tr!("pack_import_reveal_snapshot"), move |_window, app| {
                app.reveal_path(&folder)
            })
        });
        cx.push_toast_full(ToastKind::Error, text, None, action, STICKY_TOAST);
    }
}

impl Drop for PackImportFlow {
    fn drop(&mut self) {
        if let PackImportStep::Previewing(preview) = &mut self.step
            && let Some(staged) = preview.staged.take()
        {
            self.discard(staged);
        }
    }
}

async fn stage_and_plan(
    services: PackServices,
    bundle: PathBuf,
    data_dir: PathBuf,
) -> Result<Planned, PlanFailure> {
    let staged = stage_pack(bundle, data_dir)
        .await
        .map_err(|error| PlanFailure::Refused(RestoreProblem::of(&error)))?;
    match services.load_source().await {
        Ok(source) => {
            let registries = services.registries();
            match plan_pack_import(&staged, &source.inventory, registries) {
                Ok(plan) => Ok(Planned { staged, plan }),
                Err(error) => {
                    discard_quietly(staged).await;
                    Err(PlanFailure::Refused(RestoreProblem::of(&error)))
                }
            }
        }
        Err(message) => {
            discard_quietly(staged).await;
            Err(PlanFailure::SourceUnreadable(message))
        }
    }
}

async fn apply_staged(
    services: PackServices,
    data_dir: PathBuf,
    staged: StagedPack,
    plan: PackImportPlan,
) -> Applied {
    let snapshot_taken = plan.replaces_anything();
    let overlay_root = services.overlays.root().await;
    let applied = apply_pack_import(PackImportRequest {
        provider: Arc::clone(&services.backend),
        registries: services.registries(),
        staged: &staged,
        plan: plan.clone(),
        data_dir,
        overlay_root,
    })
    .await;
    match applied {
        Ok(outcome) => {
            discard_quietly(staged).await;
            let live = refresh_live(&services, LiveTargets::of(&outcome.written)).await;
            Applied::Done { outcome, live }
        }
        Err(TransferError::PackPlanStale) => replan(&services, staged, &plan).await,
        Err(TransferError::PackRollbackIncomplete { cause, failure, .. }) => {
            discard_quietly(staged).await;
            Applied::RollbackIncomplete {
                message: format!("{cause}; {failure}"),
                snapshot_taken,
            }
        }
        Err(error) => {
            tracing::warn!(%error, "pack import failed");
            Applied::Failed {
                staged,
                message: transfer_failure(error),
            }
        }
    }
}

async fn replan(services: &PackServices, staged: StagedPack, previous: &PackImportPlan) -> Applied {
    match services.load_source().await {
        Ok(source) => match plan_pack_import(&staged, &source.inventory, services.registries()) {
            Ok(mut plan) => {
                carry_choices(previous, &mut plan);
                Applied::Stale { staged, plan }
            }
            Err(error) => {
                tracing::warn!(%error, "pack replan failed");
                Applied::Failed {
                    staged,
                    message: transfer_failure(error),
                }
            }
        },
        Err(message) => Applied::Failed { staged, message },
    }
}

async fn discard_quietly(staged: StagedPack) {
    if let Err(error) = discard_staged_pack(staged).await {
        tracing::warn!(%error, "staged pack could not be discarded");
    }
}

impl Render for PackImportFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        match &self.step {
            PackImportStep::Previewing(preview) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(preview.modal.clone())
                .into_any_element(),
            PackImportStep::Planning => busy_overlay(
                tr!("import_busy_pack_title"),
                tr!("import_busy_pack_detail"),
                &cx.palette(),
                density,
                cx,
            ),
            PackImportStep::Idle => div().into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::in_test_app;
    use std::path::PathBuf;
    use std::time::Duration;

    use forge_components::{ToastKind, Toasts};
    use forge_overlay::OverlayError;
    use forge_storage::Language;
    use forge_storage::OverlayConfig;
    use forge_transfer::{
        PackImportOutcome, PackImportPlan, PackItemKey, PackItemKind, PackResolution, StagedPack,
        TransferError, pack_staging_root,
    };
    use forge_types::Variant;
    use gpui::{AppContext, Entity, TestAppContext};

    use super::{
        Applied, PACK_TOAST_DURATION, PackImportFlow, PackImportStep, PackImported, Planned,
        apply_staged, discard_staged_pack,
    };
    use crate::pack_import_live::LiveRefresh;
    use crate::restore_problem::RestoreProblem;
    use crate::test_support::install_language;
    use crate::test_support::pack_flow::{
        PACKED_OVERLAY_NAME, PackWorld, export_pack, export_pack_carrying, pack_world, queue_named,
        seed_overlay, seed_queued_action, stage_into,
    };
    use crate::test_support::{
        alive_tasks, install_presentation, pump_until, runtime, settle_until,
        wait_until_worker_drains_to, worker_runtime,
    };
    use forge_components::tr;

    const PAST_ANY_TOAST_TIMER: Duration = Duration::from_secs(120);

    struct Rig {
        rt: tokio::runtime::Runtime,
        world: PackWorld,
        flow: Entity<PackImportFlow>,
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
        let flow = cx.new(|_| PackImportFlow::new(services, data_dir));
        Rig { rt, world, flow }
    }

    fn staged_reimport(rig: &Rig) -> (StagedPack, PackImportPlan) {
        let queue = queue_named("Alerts");
        let action = seed_queued_action(&rig.rt, &rig.world, "Greeter", &queue);
        let bundle = export_pack(&rig.rt, &rig.world, &[action]);
        stage_into(&rig.rt, &rig.world, &bundle)
    }

    fn previewing(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
        let (staged, plan) = staged_reimport(rig);
        let staging = staged.staging_dir().to_path_buf();
        rig.flow.update(cx, |flow, cx| {
            flow.planned(Ok(Planned { staged, plan }), cx)
        });
        staging
    }

    fn take_staged_as_apply_does(cx: &mut TestAppContext, rig: &Rig) -> StagedPack {
        rig.flow.update(cx, |flow, cx| {
            let PackImportStep::Previewing(preview) = &mut flow.step else {
                panic!("the flow is not previewing");
            };
            preview.modal.update(cx, |modal, cx| modal.begin_apply(cx));
            preview
                .staged
                .take()
                .expect("the preview holds the staged pack")
        })
    }

    fn step(cx: &mut TestAppContext, rig: &Rig) -> &'static str {
        rig.flow.read_with(cx, |flow, _| match &flow.step {
            PackImportStep::Idle => "idle",
            PackImportStep::Planning => "planning",
            PackImportStep::Previewing(preview) if preview.staged.is_some() => "previewing",
            PackImportStep::Previewing(_) => "previewing-without-staging",
        })
    }

    fn modal_state(cx: &mut TestAppContext, rig: &Rig) -> (bool, Option<String>, PackImportPlan) {
        rig.flow.read_with(cx, |flow, cx| {
            let PackImportStep::Previewing(preview) = &flow.step else {
                panic!("the flow is not previewing");
            };
            let modal = preview.modal.read(cx);
            (
                modal.is_applying(),
                modal.shown_failure(),
                modal.plan().clone(),
            )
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

    fn outcome() -> PackImportOutcome {
        PackImportOutcome {
            safety_snapshot: None,
            written: Vec::new(),
            skipped: Vec::new(),
        }
    }

    fn kinds(cx: &mut TestAppContext) -> Vec<ToastKind> {
        toasts(cx).into_iter().map(|toast| toast.0).collect()
    }

    fn fail_apply(cx: &mut TestAppContext, rig: &Rig) {
        let staged = take_staged_as_apply_does(cx, rig);
        rig.flow.update(cx, |flow, cx| {
            flow.applied(
                Applied::Failed {
                    staged,
                    message: forge_ui_base::RepoFailure::localized("disk full"),
                },
                cx,
            )
        });
    }

    mod planning_failure {
        use super::*;

        #[gpui::test]
        fn returns_to_idle_with_error_toast(cx: &mut TestAppContext) {
            let rig = rig(cx);
            rig.flow.update(cx, |flow, cx| {
                flow.step = PackImportStep::Planning;
                flow.planned(Err(forge_ui_base::RepoFailure::operation("not a pack")), cx);
            });

            assert_eq!(
                (step(cx, &rig), kinds(cx)),
                ("idle", vec![ToastKind::Error])
            );
        }
    }

    mod cancel {
        use super::*;

        #[gpui::test]
        fn discards_staged_pack(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let staging = previewing(cx, &rig);

            rig.flow.update(cx, |flow, cx| flow.cancel(cx));
            settle_until(cx, &rig.rt, |_| !staging.exists());

            assert_eq!(step(cx, &rig), "idle");
        }
    }

    mod drop {
        use super::*;

        #[gpui::test]
        fn discards_staged_pack_mid_preview(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let staging = previewing(cx, &rig);
            let Rig { rt, world, flow } = rig;

            cx.update(move |_| std::mem::drop(flow));
            pump_until(&rt, || !staging.exists());
            std::mem::drop(world);

            assert!(!staging.exists());
        }
    }

    mod confirm {
        use std::cell::Cell;
        use std::rc::Rc;

        use super::*;

        struct Confirmed {
            staging: PathBuf,
            imported: Rc<Cell<bool>>,
        }

        fn confirm_preview(cx: &mut TestAppContext, rig: &Rig) -> Confirmed {
            let staging = previewing(cx, rig);
            let imported = Rc::new(Cell::new(false));
            let seen = Rc::clone(&imported);
            cx.update(|cx| {
                cx.subscribe(&rig.flow, move |_, _: &PackImported, _| seen.set(true))
                    .detach();
            });
            rig.flow.update(cx, |flow, cx| flow.apply(cx));
            settle_until(cx, &rig.rt, |cx| {
                step(cx, rig) == "idle" && !staging.exists()
            });
            Confirmed { staging, imported }
        }

        #[gpui::test]
        fn emits_pack_imported(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let confirmed = confirm_preview(cx, &rig);

            assert!(confirmed.imported.get());
        }

        #[gpui::test]
        fn shows_success_toast(cx: &mut TestAppContext) {
            let rig = rig(cx);

            confirm_preview(cx, &rig);

            assert_eq!(kinds(cx), vec![ToastKind::Success]);
        }

        #[gpui::test]
        fn discards_staging(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let confirmed = confirm_preview(cx, &rig);

            assert!(!confirmed.staging.exists());
        }
    }

    mod failed_apply {
        use super::*;

        #[gpui::test]
        fn shows_error_in_modal(cx: &mut TestAppContext) {
            let rig = rig(cx);
            previewing(cx, &rig);

            fail_apply(cx, &rig);

            let (_, failure, _) = modal_state(cx, &rig);
            assert!(failure.is_some_and(|shown| shown.contains("disk full")));
        }

        #[gpui::test]
        fn unlocks_preview(cx: &mut TestAppContext) {
            let rig = rig(cx);
            previewing(cx, &rig);

            fail_apply(cx, &rig);

            let (applying, _, _) = modal_state(cx, &rig);
            assert_eq!((step(cx, &rig), applying), ("previewing", false));
        }

        #[gpui::test]
        fn keeps_staging(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let staging = previewing(cx, &rig);

            fail_apply(cx, &rig);

            assert!(staging.exists());
        }

        #[gpui::test]
        fn confirming_again_starts_fresh_apply(cx: &mut TestAppContext) {
            let rig = rig(cx);
            previewing(cx, &rig);
            fail_apply(cx, &rig);

            rig.flow.update(cx, |flow, cx| flow.apply(cx));

            let (applying, _, _) = modal_state(cx, &rig);
            assert_eq!(
                (step(cx, &rig), applying),
                ("previewing-without-staging", true)
            );
        }
    }

    mod stale_plan {
        use super::*;

        fn apply_stale(cx: &mut TestAppContext, rig: &Rig) -> (PathBuf, PackImportPlan) {
            let staging = previewing(cx, rig);
            let staged = take_staged_as_apply_does(cx, rig);
            let (_, _, mut replanned) = modal_state(cx, rig);
            let first = replanned.items()[0].key.clone();
            replanned
                .set_resolution(&first, PackResolution::Replace)
                .unwrap();
            rig.flow.update(cx, |flow, cx| {
                flow.applied(
                    Applied::Stale {
                        staged,
                        plan: replanned.clone(),
                    },
                    cx,
                )
            });
            (staging, replanned)
        }

        #[gpui::test]
        fn swapped_into_modal(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let (_, replanned) = apply_stale(cx, &rig);

            let (applying, _, shown) = modal_state(cx, &rig);
            assert_eq!(
                (step(cx, &rig), applying, shown == replanned),
                ("previewing", false, true)
            );
        }

        #[gpui::test]
        fn warns(cx: &mut TestAppContext) {
            let rig = rig(cx);

            apply_stale(cx, &rig);

            assert_eq!(kinds(cx), vec![ToastKind::Warn]);
        }

        #[gpui::test]
        fn keeps_staging(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let (staging, _) = apply_stale(cx, &rig);

            assert!(staging.exists());
        }
    }

    mod stale_apply {
        use super::*;

        #[test]
        fn replans_with_carried_choices() {
            let rt = runtime();
            let source = pack_world(&rt);
            let queue = queue_named("Alerts");
            let action = seed_queued_action(&rt, &source, "Greeter", &queue);
            let bundle = export_pack(&rt, &source, &[action]);
            let target = pack_world(&rt);
            rt.block_on(target.provider().queue_repo().save(&queue_named("Alerts")))
                .unwrap();
            let (staged, mut plan) = stage_into(&rt, &target, &bundle);
            let queue_key = PackItemKey {
                kind: PackItemKind::Queue,
                id: queue.id.to_string(),
            };
            plan.set_resolution(&queue_key, PackResolution::Replace)
                .unwrap();
            seed_queued_action(&rt, &target, "Greeter", &queue_named("Elsewhere"));

            let applied = rt.block_on(apply_staged(
                target.services.clone(),
                target.data_dir(),
                staged,
                plan,
            ));

            let Applied::Stale { plan, .. } = applied else {
                panic!("the changed store did not make the plan stale");
            };
            let carried = plan
                .items()
                .iter()
                .find(|item| item.key == queue_key)
                .and_then(|item| item.resolution);
            assert_eq!(carried, Some(PackResolution::Replace));
        }
    }

    mod success_toast {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::applied_expires(LiveRefresh::Applied, 0)]
        #[case::needs_restart_sticks(LiveRefresh::NeedsRestart, 1)]
        fn sticky_only_when_restart_needed(#[case] live: LiveRefresh, #[case] survivors: usize) {
            in_test_app(move |cx| {
                let rig = rig(cx);

                rig.flow.update(cx, |flow, cx| {
                    flow.applied(
                        Applied::Done {
                            outcome: outcome(),
                            live,
                        },
                        cx,
                    )
                });
                cx.executor()
                    .advance_clock(PACK_TOAST_DURATION + PAST_ANY_TOAST_TIMER);
                cx.run_until_parked();

                assert_eq!(toasts(cx).len(), survivors);
            });
        }
    }

    mod incomplete_rollback {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::taken(true)]
        #[case::not_taken(false)]
        fn offers_snapshot_only_if_taken(#[case] snapshot_taken: bool) {
            in_test_app(move |cx| {
                let rig = rig(cx);
                previewing(cx, &rig);
                let staged = take_staged_as_apply_does(cx, &rig);
                rig.rt.block_on(discard_staged_pack(staged)).unwrap();

                rig.flow.update(cx, |flow, cx| {
                    flow.applied(
                        Applied::RollbackIncomplete {
                            message: "rollback failed".to_owned(),
                            snapshot_taken,
                        },
                        cx,
                    )
                });
                cx.executor().advance_clock(PAST_ANY_TOAST_TIMER);
                cx.run_until_parked();

                let summary: Vec<(ToastKind, bool)> = toasts(cx)
                    .into_iter()
                    .map(|(kind, _, action)| (kind, action))
                    .collect();
                assert_eq!(
                    (step(cx, &rig), summary),
                    ("idle", vec![(ToastKind::Error, snapshot_taken)])
                );
            });
        }
    }

    mod open_while_previewing {
        use super::*;

        fn open_second(cx: &mut TestAppContext, rig: &Rig) -> PathBuf {
            let staging = previewing(cx, rig);
            rig.flow.update(cx, |flow, cx| {
                flow.open(PathBuf::from("second.forgebundle"), cx)
            });
            staging
        }

        #[gpui::test]
        fn warns(cx: &mut TestAppContext) {
            let rig = rig(cx);

            open_second(cx, &rig);

            assert_eq!(kinds(cx), vec![ToastKind::Warn]);
        }

        #[gpui::test]
        fn keeps_preview(cx: &mut TestAppContext) {
            let rig = rig(cx);

            let staging = open_second(cx, &rig);

            assert_eq!((step(cx, &rig), staging.exists()), ("previewing", true));
        }
    }

    mod unreadable_pack {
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

            let messages: Vec<String> = toasts(cx).into_iter().map(|toast| toast.1).collect();
            assert_eq!(
                (step(cx, &rig), messages),
                (
                    "idle",
                    vec![tr!(
                        "common_import_failed",
                        error = RestoreProblem::NotABundle.message()
                    )]
                )
            );
        }
    }

    mod invalid_overlay_settings {
        use super::*;

        #[gpui::test]
        fn refused_at_plan_step(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let queue = queue_named("Alerts");
            let action = seed_queued_action(&rig.rt, &rig.world, "Greeter", &queue);
            let overlay = seed_overlay(
                &rig.rt,
                &rig.world,
                "overlay.chat",
                OverlayConfig::from([(
                    "position".to_owned(),
                    Variant::String("middle".to_owned()),
                )]),
            );
            let bundle = export_pack_carrying(&rig.rt, &rig.world, &[action], &[overlay.id]);

            rig.flow.update(cx, |flow, cx| flow.open(bundle, cx));
            settle_until(cx, &rig.rt, |cx| step(cx, &rig) == "idle");

            let refusal = TransferError::InvalidOverlayConfig {
                overlay: PACKED_OVERLAY_NAME.to_owned(),
                source: OverlayError::UnknownChoice {
                    key: "position".to_owned(),
                    value: "middle".to_owned(),
                },
            };
            let messages: Vec<String> = toasts(cx).into_iter().map(|toast| toast.1).collect();
            let staged_left = std::fs::read_dir(pack_staging_root(&rig.world.data_dir()))
                .map(|entries| entries.count())
                .unwrap_or(0);
            assert_eq!(
                (messages, staged_left),
                (
                    vec![tr!(
                        "common_import_failed",
                        error = RestoreProblem::of(&refusal).message()
                    )],
                    0
                )
            );
        }
    }
}
