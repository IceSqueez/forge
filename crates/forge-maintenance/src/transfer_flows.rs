use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{PushToast, ToastKind, tr};
use forge_transfer::{
    BundleKind, ScheduleState, ScheduledBackupHandle, TransferError, TransferExclusivity,
    TransferGuard, read_bundle_kind,
};
use forge_types::ActionId;
use gpui::{AnyView, App, AppContext, Context, Entity, EventEmitter, Global, Subscription};

use crate::backup_flow::{BackupFlow, BackupTarget};
use crate::pack_export::PackExportFlow;
use crate::pack_import_flow::{PackImportFlow, PackImported};
use crate::pack_import_live::SetupLiveHandles;
use crate::pack_services::PackServices;
use crate::restore_flow::{LEGACY_ARCHIVE_DIALOG_EXTENSION, RestoreFlow};
use crate::restore_problem::RestoreProblem;
use crate::setup_export::SetupExportFlow;
use crate::setup_import_flow::{SetupImportFlow, SetupImported};
use forge_ui_base::DialogFilter;
use forge_ui_base::{TransferPort, TransferRequest, TransferStatus};

pub struct TransferFlows {
    pub restore: Entity<RestoreFlow>,
    pub backup: Entity<BackupFlow>,
    pub(crate) pack_export: Entity<PackExportFlow>,
    pub(crate) pack_import: Entity<PackImportFlow>,
    pub(crate) setup_export: Entity<SetupExportFlow>,
    pub(crate) setup_import: Entity<SetupImportFlow>,
    rt_handle: tokio::runtime::Handle,
    routing: bool,
    exclusivity: TransferExclusivity,
    guard: Option<TransferGuard>,
    scheduled: Option<ScheduledBackupHandle>,
    _subs: [Subscription; 8],
}

pub struct TransferRoute(pub Entity<TransferFlows>);

pub struct TransferImported;

impl EventEmitter<TransferImported> for TransferFlows {}

impl Global for TransferRoute {}

impl TransferFlows {
    pub fn new(pack: PackServices, data_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let rt_handle = pack.rt_handle.clone();
        let restore = cx.new(|_| {
            RestoreFlow::new(
                rt_handle.clone(),
                data_dir.clone(),
                Arc::clone(&pack.database_schema),
            )
        });
        let backup = cx.new(|_| {
            BackupFlow::new(
                Arc::clone(&pack.backend),
                rt_handle.clone(),
                data_dir.clone(),
            )
        });
        let pack_export = cx.new(|_| PackExportFlow::new(pack.clone()));
        let pack_import = cx.new(|_| PackImportFlow::new(pack.clone(), data_dir.clone()));
        let setup_export = cx.new(|_| SetupExportFlow::new(pack.clone()));
        let setup_import = cx.new(|_| SetupImportFlow::new(pack.clone(), data_dir));
        let subs = [
            cx.observe(&restore, |this, _, cx| this.settle_guard(cx)),
            cx.observe(&backup, |this, _, cx| this.settle_guard(cx)),
            cx.observe(&pack_export, |this, _, cx| this.settle_guard(cx)),
            cx.observe(&pack_import, |this, _, cx| this.settle_guard(cx)),
            cx.observe(&setup_export, |this, _, cx| this.settle_guard(cx)),
            cx.observe(&setup_import, |this, _, cx| this.settle_guard(cx)),
            cx.subscribe(&pack_import, |_, _, _: &PackImported, cx| {
                cx.emit(TransferImported)
            }),
            cx.subscribe(&setup_import, |_, _, _: &SetupImported, cx| {
                cx.emit(TransferImported)
            }),
        ];
        Self {
            restore,
            backup,
            pack_export,
            pack_import,
            setup_export,
            setup_import,
            rt_handle,
            routing: false,
            exclusivity: TransferExclusivity::new(),
            guard: None,
            scheduled: None,
            _subs: subs,
        }
    }

    #[must_use]
    pub fn with_shared_exclusivity(
        mut self,
        exclusivity: TransferExclusivity,
        scheduled: ScheduledBackupHandle,
    ) -> Self {
        self.exclusivity = exclusivity;
        self.scheduled = Some(scheduled);
        self
    }

    #[must_use]
    pub fn watching_scheduled(self, cx: &mut Context<Self>) -> Self {
        if let Some(scheduled) = &self.scheduled {
            let mut status = scheduled.status();
            cx.spawn(async move |this, cx| {
                let mut running = status.latest().state == ScheduleState::Running;
                while let Some(current) = status.changed().await {
                    let now_running = current.state == ScheduleState::Running;
                    if now_running == running {
                        continue;
                    }
                    running = now_running;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        self
    }

    #[must_use]
    pub fn with_setup_live(self, live: SetupLiveHandles, cx: &mut Context<Self>) -> Self {
        self.setup_import
            .update(cx, |setup_import, _| setup_import.set_live(live));
        self
    }

    pub fn route(cx: &App) -> Option<Entity<TransferFlows>> {
        cx.try_global::<TransferRoute>()
            .map(|route| route.0.clone())
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        self.exclusivity.is_held() || self.routing || self.any_flow_busy(cx)
    }

    fn any_flow_busy(&self, cx: &App) -> bool {
        self.restore.read(cx).is_busy()
            || self.backup.read(cx).is_busy()
            || self.pack_export.read(cx).is_busy()
            || self.pack_import.read(cx).is_busy()
            || self.setup_export.read(cx).is_busy()
            || self.setup_import.read(cx).is_busy()
    }

    pub(crate) fn request_import(&mut self, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.routing = true;
        let filter = DialogFilter {
            name: tr!("home_import_dialog_filter"),
            extensions: vec![
                forge_transfer::BUNDLE_EXTENSION,
                LEGACY_ARCHIVE_DIALOG_EXTENSION,
            ],
        };
        forge_ui_base::run_async(
            &self.rt_handle,
            forge_ui_base::pick_file(Some(filter)),
            |this, result, cx| this.import_picked(result, cx),
            cx,
        );
        cx.notify();
    }

    fn import_picked(&mut self, picked: Option<PathBuf>, cx: &mut Context<Self>) {
        match picked {
            Some(path) => {
                let bundle = path.clone();
                forge_ui_base::run_async(
                    &self.rt_handle,
                    async move { read_bundle_kind(bundle).await },
                    move |this, kind, cx| this.route_import(path, kind, cx),
                    cx,
                );
            }
            None => self.routing = false,
        }
        self.settle_guard(cx);
    }

    fn route_import(
        &mut self,
        path: PathBuf,
        kind: Result<BundleKind, TransferError>,
        cx: &mut Context<Self>,
    ) {
        self.routing = false;
        if self.guard.is_none() && self.refused_while_busy(cx) {
            return;
        }
        match kind {
            Ok(BundleKind::Full) => self
                .restore
                .update(cx, |restore, cx| restore.open(path, cx)),
            Ok(BundleKind::Pack) => self
                .pack_import
                .update(cx, |pack_import, cx| pack_import.open(path, cx)),
            Ok(BundleKind::Setup) => self
                .setup_import
                .update(cx, |setup_import, cx| setup_import.open(path, cx)),
            Err(error) => {
                tracing::warn!(%error, "import bundle kind unreadable");
                cx.push_toast(ToastKind::Error, RestoreProblem::of(&error).message());
            }
        }
        self.settle_guard(cx);
    }

    pub(crate) fn export_full_backup(&mut self, cx: &mut Context<Self>) {
        self.start_backup(BackupTarget::ChosenFile, cx);
    }

    pub fn backup_to_backups_dir(&mut self, cx: &mut Context<Self>) {
        self.start_backup(BackupTarget::BackupsDir, cx);
    }

    fn start_backup(&mut self, target: BackupTarget, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.backup
            .update(cx, |backup, cx| backup.start(target, cx));
        self.settle_guard(cx);
    }

    pub(crate) fn export_pack(&mut self, cx: &mut Context<Self>) {
        self.export_pack_of(Vec::new(), cx);
    }

    pub(crate) fn export_pack_of(&mut self, preselected: Vec<ActionId>, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.pack_export
            .update(cx, |pack_export, cx| pack_export.start(preselected, cx));
        self.settle_guard(cx);
    }

    pub(crate) fn export_setup(&mut self, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.setup_export
            .update(cx, |setup_export, cx| setup_export.start(cx));
        self.settle_guard(cx);
    }

    pub fn start_restore(&mut self, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.restore.update(cx, |restore, cx| restore.start(cx));
        self.settle_guard(cx);
    }

    pub fn request(&mut self, request: &TransferRequest, cx: &mut Context<Self>) {
        match request {
            TransferRequest::Import => self.request_import(cx),
            TransferRequest::FullBackup => self.export_full_backup(cx),
            TransferRequest::Pack => self.export_pack(cx),
            TransferRequest::PackOf(preselected) => self.export_pack_of(preselected.clone(), cx),
            TransferRequest::Setup => self.export_setup(cx),
        }
    }

    pub fn port(flows: &Entity<Self>, cx: &mut App) -> TransferPort {
        let (layers, pack_export) = {
            let source = flows.read(cx);
            (source.views().to_vec(), source.pack_export.clone())
        };
        let busy = flows.read(cx).is_busy(cx);
        let pack_export_busy = pack_export.read(cx).is_busy();
        let watched = flows.clone();
        let status = cx.new(|cx| {
            let watch = cx.observe(&watched, |status: &mut TransferStatus, flows, cx| {
                let (busy, pack_export_busy) = {
                    let flows = flows.read(cx);
                    (flows.is_busy(cx), flows.pack_export.read(cx).is_busy())
                };
                status.settle(busy, pack_export_busy, cx);
            });
            TransferStatus::new(busy, pack_export_busy, vec![watch])
        });
        TransferPort::new(status, layers, pack_export.into())
    }

    pub fn views(&self) -> [AnyView; 6] {
        [
            self.backup.clone().into(),
            self.pack_export.clone().into(),
            self.pack_import.clone().into(),
            self.setup_export.clone().into(),
            self.setup_import.clone().into(),
            self.restore.clone().into(),
        ]
    }

    fn acquire(&mut self, cx: &App) -> bool {
        if self.guard.is_some() || self.routing || self.any_flow_busy(cx) {
            return false;
        }
        self.guard = self.exclusivity.try_acquire();
        self.guard.is_some()
    }

    fn refused_while_busy(&mut self, cx: &mut Context<Self>) -> bool {
        let refused = !self.acquire(cx);
        if refused {
            tracing::info!("transfer start ignored while another transfer runs");
            cx.push_toast(ToastKind::Warn, tr!("transfer_busy_already"));
        }
        refused
    }

    fn settle_guard(&mut self, cx: &mut Context<Self>) {
        if self.guard.is_some() && !self.routing && !self.any_flow_busy(cx) {
            self.guard = None;
            if let Some(scheduled) = &self.scheduled {
                scheduled.storage_changed();
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use forge_components::{ToastKind, Toasts, tr};
    use forge_storage::Language;
    use std::sync::Arc;

    use forge_transfer::{
        BundleKind, MIN_PASSPHRASE_CHARS, ScheduleState, ScheduledBackupHandle,
        ScheduledBackupParts, SystemBackupClock, TransferError, TransferExclusivity, backups_dir,
        read_bundle_kind, setup_staging_root, spawn_scheduled_backups,
    };
    use gpui::{AppContext, Entity, TestAppContext};

    use super::{TransferFlows, TransferRoute};
    use crate::backup_passphrase_modal::{BackupPassphraseEvent, BackupPassphraseModal};
    use crate::pack_services::PackServices;
    use crate::test_support::install_language;
    use crate::test_support::pack_flow::{
        PackWorld, export_pack, pack_world, queue_named, seed_queued_action,
    };
    use crate::test_support::{install_presentation, runtime, settle_until, within_hang_guard};

    struct Rig {
        rt: tokio::runtime::Runtime,
        world: PackWorld,
        services: PackServices,
        flows: Entity<TransferFlows>,
    }

    fn rig_with(cx: &mut TestAppContext, background_runs: bool) -> Rig {
        install_language(Language::En);
        install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let world = pack_world(&rt);
        let services = if background_runs {
            world.services.clone()
        } else {
            let stopped = runtime();
            let detached = world.with_runtime(&stopped);
            drop(stopped);
            detached
        };
        let data_dir = world.data_dir();
        let pack = services.clone();
        let flows = cx.new(|cx| TransferFlows::new(pack, data_dir, cx));
        Rig {
            rt,
            world,
            services,
            flows,
        }
    }

    fn stalled_rig(cx: &mut TestAppContext) -> Rig {
        rig_with(cx, false)
    }

    fn busy_flows(cx: &mut TestAppContext, rig: &Rig) -> (bool, bool, bool) {
        rig.flows.read_with(cx, |flows, cx| {
            (
                flows.restore.read(cx).is_busy(),
                flows.pack_import.read(cx).is_busy(),
                flows.setup_import.read(cx).is_busy(),
            )
        })
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| {
                    (
                        toast.kind,
                        toast
                            .message
                            .replace(crate::test_support::FORMAT_ISOLATES, ""),
                    )
                })
                .collect()
        })
    }

    type Start = fn(&mut TransferFlows, &mut gpui::Context<TransferFlows>);
    type Probe = fn(&TransferFlows, &gpui::App) -> bool;

    mod start {
        use super::super::TransferFlows;
        use forge_types::ActionId;

        type Cx<'a> = gpui::Context<'a, TransferFlows>;

        pub(super) fn backup(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.export_full_backup(cx)
        }

        pub(super) fn export_pack(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.export_pack(cx)
        }

        pub(super) fn export_pack_of(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.export_pack_of(vec![ActionId::new()], cx)
        }

        pub(super) fn export_setup(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.export_setup(cx)
        }

        pub(super) fn start_restore(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.start_restore(cx)
        }

        pub(super) fn backup_to_backups_dir(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.backup_to_backups_dir(cx)
        }

        pub(super) fn request_import(flows: &mut TransferFlows, cx: &mut Cx) {
            flows.request_import(cx)
        }
    }

    mod opened {
        use super::super::TransferFlows;

        pub(super) fn backup(flows: &TransferFlows, cx: &gpui::App) -> bool {
            flows.backup.read(cx).is_busy()
        }

        pub(super) fn pack_export(flows: &TransferFlows, cx: &gpui::App) -> bool {
            flows.pack_export.read(cx).is_busy()
        }

        pub(super) fn setup_export(flows: &TransferFlows, cx: &gpui::App) -> bool {
            flows.setup_export.read(cx).is_busy()
        }

        pub(super) fn restore(flows: &TransferFlows, cx: &gpui::App) -> bool {
            flows.restore.read(cx).is_busy()
        }

        pub(super) fn routing(flows: &TransferFlows, _: &gpui::App) -> bool {
            flows.routing
        }
    }

    fn entries(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |listing| listing.count())
    }

    fn route_picked(cx: &mut TestAppContext, rig: &Rig, kind: BundleKind) {
        rig.flows.update(cx, |flows, cx| {
            flows.route_import(PathBuf::from("picked.forgebundle"), Ok(kind), cx)
        });
    }

    fn busy_warning() -> Vec<(ToastKind, String)> {
        vec![(ToastKind::Warn, tr!("transfer_busy_already"))]
    }

    fn toast_kinds(cx: &mut TestAppContext) -> Vec<ToastKind> {
        toasts(cx).into_iter().map(|toast| toast.0).collect()
    }

    struct SharedLock {
        exclusivity: TransferExclusivity,
        scheduled: ScheduledBackupHandle,
    }

    fn shared_rig(cx: &mut TestAppContext, background_runs: bool) -> (Rig, SharedLock) {
        let mut rig = rig_with(cx, background_runs);
        let exclusivity = TransferExclusivity::new();
        let parts = ScheduledBackupParts {
            provider: Arc::clone(rig.world.provider()),
            data_dir: rig.world.data_dir(),
            exclusivity: exclusivity.clone(),
            clock: Arc::new(SystemBackupClock),
        };
        let scheduled = rig.rt.block_on(async { spawn_scheduled_backups(parts) });
        let pack = rig.services.clone();
        let data_dir = rig.world.data_dir();
        let (shared, handle) = (exclusivity.clone(), scheduled.clone());
        rig.flows = cx.new(|cx| {
            TransferFlows::new(pack, data_dir, cx).with_shared_exclusivity(shared, handle)
        });
        (
            rig,
            SharedLock {
                exclusivity,
                scheduled,
            },
        )
    }

    fn measured_backups(lock: &SharedLock) -> Option<u64> {
        lock.scheduled
            .status()
            .current()
            .storage_used
            .map(|used| used.backups)
    }

    fn backup_prompt(cx: &mut TestAppContext, rig: &Rig) -> Entity<BackupPassphraseModal> {
        rig.flows
            .read_with(cx, |flows, cx| flows.backup.read(cx).passphrase_prompt())
            .expect("the backup asks for a passphrase")
    }

    fn start_backup_to_backups_dir(
        cx: &mut TestAppContext,
        rig: &Rig,
    ) -> Entity<BackupPassphraseModal> {
        rig.flows
            .update(cx, |flows, cx| flows.backup_to_backups_dir(cx));
        backup_prompt(cx, rig)
    }

    fn confirm_passphrase(cx: &mut TestAppContext, prompt: &Entity<BackupPassphraseModal>) {
        let passphrase: String = std::iter::repeat_n('p', MIN_PASSPHRASE_CHARS).collect();
        prompt.update(cx, |modal, cx| {
            modal.fill(None, &passphrase, &passphrase, cx);
            modal.submit(cx);
        });
        cx.run_until_parked();
    }

    fn backup_running(cx: &mut TestAppContext, rig: &Rig) -> bool {
        rig.flows
            .read_with(cx, |flows, cx| flows.backup.read(cx).is_busy())
    }

    mod route_import {
        use super::*;

        fn routed(cx: &mut TestAppContext, kind: BundleKind) -> (bool, bool, bool) {
            let rig = stalled_rig(cx);
            route_picked(cx, &rig, kind);
            busy_flows(cx, &rig)
        }

        fn busy_after_routing(cx: &mut TestAppContext, kind: BundleKind) -> bool {
            let rig = stalled_rig(cx);
            route_picked(cx, &rig, kind);
            rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx))
        }

        fn route_json(cx: &mut TestAppContext) -> Rig {
            let rig = stalled_rig(cx);
            let dir = tempfile::tempdir().unwrap();
            let json = dir.path().join("action.json");
            std::fs::write(&json, br#"{"name":"Greeter"}"#).unwrap();
            let kind = rig.rt.block_on(read_bundle_kind(json.clone()));

            rig.flows
                .update(cx, |flows, cx| flows.route_import(json, kind, cx));
            rig
        }

        #[gpui::test]
        fn opens_restore_for_full_bundle(cx: &mut TestAppContext) {
            assert_eq!(routed(cx, BundleKind::Full), (true, false, false));
        }

        #[gpui::test]
        fn opens_pack_import_for_pack_bundle(cx: &mut TestAppContext) {
            assert_eq!(routed(cx, BundleKind::Pack), (false, true, false));
        }

        #[gpui::test]
        fn opens_setup_import_for_setup_bundle(cx: &mut TestAppContext) {
            assert_eq!(routed(cx, BundleKind::Setup), (false, false, true));
        }

        #[gpui::test]
        fn marks_busy_during_full_import(cx: &mut TestAppContext) {
            assert!(busy_after_routing(cx, BundleKind::Full));
        }

        #[gpui::test]
        fn marks_busy_during_pack_import(cx: &mut TestAppContext) {
            assert!(busy_after_routing(cx, BundleKind::Pack));
        }

        #[gpui::test]
        fn marks_busy_during_setup_import(cx: &mut TestAppContext) {
            assert!(busy_after_routing(cx, BundleKind::Setup));
        }

        #[gpui::test]
        fn json_shows_error(cx: &mut TestAppContext) {
            route_json(cx);

            assert_eq!(toast_kinds(cx), vec![ToastKind::Error]);
        }

        #[gpui::test]
        fn json_opens_no_flow(cx: &mut TestAppContext) {
            let rig = route_json(cx);

            assert_eq!(busy_flows(cx, &rig), (false, false, false));
        }
    }

    mod busy {
        use super::*;

        fn refusal(
            cx: &mut TestAppContext,
            start: Start,
            opened: Probe,
        ) -> (bool, Vec<(ToastKind, String)>) {
            let rig = stalled_rig(cx);
            route_picked(cx, &rig, BundleKind::Pack);

            rig.flows.update(cx, start);

            (rig.flows.read_with(cx, opened), toasts(cx))
        }

        #[gpui::test]
        fn refuses_backup(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::backup, opened::backup),
                (false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_pack(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_pack, opened::pack_export),
                (false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_pack_of(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_pack_of, opened::pack_export),
                (false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_setup(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_setup, opened::setup_export),
                (false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_start_restore(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::start_restore, opened::restore),
                (false, busy_warning())
            );
        }
    }

    mod idle {
        use super::*;

        fn start_outcome(cx: &mut TestAppContext, start: Start, opened: Probe) -> (bool, usize) {
            let rig = stalled_rig(cx);

            rig.flows.update(cx, start);

            (rig.flows.read_with(cx, opened), toasts(cx).len())
        }

        #[gpui::test]
        fn backup_opens_flow_silently(cx: &mut TestAppContext) {
            assert_eq!(start_outcome(cx, start::backup, opened::backup), (true, 0));
        }

        #[gpui::test]
        fn export_pack_opens_flow_silently(cx: &mut TestAppContext) {
            assert_eq!(
                start_outcome(cx, start::export_pack, opened::pack_export),
                (true, 0)
            );
        }

        #[gpui::test]
        fn export_pack_of_opens_flow_silently(cx: &mut TestAppContext) {
            assert_eq!(
                start_outcome(cx, start::export_pack_of, opened::pack_export),
                (true, 0)
            );
        }

        #[gpui::test]
        fn export_setup_opens_flow_silently(cx: &mut TestAppContext) {
            assert_eq!(
                start_outcome(cx, start::export_setup, opened::setup_export),
                (true, 0)
            );
        }
    }

    mod dropped_port {
        use super::*;

        fn mismatched_import_after_port_drop(cx: &mut TestAppContext) -> Rig {
            let rig = rig_with(cx, true);
            cx.update(|cx| cx.set_global(TransferRoute(rig.flows.clone())));
            let port = cx.update(|cx| TransferFlows::port(&rig.flows, cx));
            let queue = queue_named("Alerts");
            let action = seed_queued_action(&rig.rt, &rig.world, "Greeter", &queue);
            let pack_bundle = export_pack(&rig.rt, &rig.world, &[action]);
            let route = cx.update(|cx| TransferFlows::route(cx).expect("the route is installed"));

            route.update(cx, |flows, cx| {
                flows.route_import(pack_bundle, Ok(BundleKind::Setup), cx)
            });
            cx.update(move |_| drop(port));
            settle_until(cx, &rig.rt, |cx| !toasts(cx).is_empty());
            rig
        }

        #[gpui::test]
        fn import_result_shows_toast(cx: &mut TestAppContext) {
            mismatched_import_after_port_drop(cx);
            let kind_mismatch = crate::restore_problem::RestoreProblem::KindMismatch {
                expected: BundleKind::Setup,
                found: BundleKind::Pack,
            }
            .message()
            .replace(&crate::test_support::FORMAT_ISOLATES[..], "");

            let shown = toasts(cx);

            assert!(
                matches!(
                    shown.as_slice(),
                    [(ToastKind::Error, message)] if message.contains(kind_mismatch.as_str())
                ),
                "toasts {shown:?}"
            );
        }

        #[gpui::test]
        fn import_cleans_staging(cx: &mut TestAppContext) {
            let rig = mismatched_import_after_port_drop(cx);

            assert_eq!(entries(&setup_staging_root(&rig.world.data_dir())), 0);
        }

        #[gpui::test]
        fn flows_become_idle(cx: &mut TestAppContext) {
            let rig = mismatched_import_after_port_drop(cx);

            assert!(!rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx)));
        }
    }

    mod scheduler_lock {
        use super::*;

        fn refusal(
            cx: &mut TestAppContext,
            start: Start,
            opened: Probe,
        ) -> (bool, bool, Vec<(ToastKind, String)>) {
            let (rig, lock) = shared_rig(cx, false);
            let _scheduler = lock.exclusivity.try_acquire().unwrap();

            rig.flows.update(cx, start);

            let holds = rig.flows.read_with(cx, |flows, _| flows.guard.is_some());
            (rig.flows.read_with(cx, opened), holds, toasts(cx))
        }

        #[gpui::test]
        fn refuses_backup(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::backup, opened::backup),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_pack(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_pack, opened::pack_export),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_pack_of(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_pack_of, opened::pack_export),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_export_setup(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::export_setup, opened::setup_export),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_start_restore(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::start_restore, opened::restore),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_backup_to_backups_dir(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::backup_to_backups_dir, opened::backup),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn refuses_request_import(cx: &mut TestAppContext) {
            assert_eq!(
                refusal(cx, start::request_import, opened::routing),
                (false, false, busy_warning())
            );
        }

        #[gpui::test]
        fn marks_busy_while_held(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, false);

            let _scheduler = lock.exclusivity.try_acquire().unwrap();

            assert!(rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx)));
        }

        #[gpui::test]
        fn clears_busy_on_release(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, false);
            let scheduler = lock.exclusivity.try_acquire().unwrap();

            drop(scheduler);

            assert!(!rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx)));
        }
    }

    mod shared_lock {
        use super::*;

        fn held_after_start(cx: &mut TestAppContext, start: Start) -> bool {
            let (rig, lock) = shared_rig(cx, false);

            rig.flows.update(cx, start);

            lock.exclusivity.try_acquire().is_none()
        }

        fn held_after_routing(cx: &mut TestAppContext, kind: BundleKind) -> bool {
            let (rig, lock) = shared_rig(cx, false);

            route_picked(cx, &rig, kind);

            lock.exclusivity.is_held()
        }

        #[gpui::test]
        fn held_by_open_backup(cx: &mut TestAppContext) {
            assert!(held_after_start(cx, start::backup));
        }

        #[gpui::test]
        fn held_by_open_pack_export(cx: &mut TestAppContext) {
            assert!(held_after_start(cx, start::export_pack));
        }

        #[gpui::test]
        fn held_by_open_setup_export(cx: &mut TestAppContext) {
            assert!(held_after_start(cx, start::export_setup));
        }

        #[gpui::test]
        fn held_while_backup_asks_passphrase(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, false);

            start_backup_to_backups_dir(cx, &rig);

            assert!(lock.exclusivity.is_held());
        }

        #[gpui::test]
        fn held_by_routed_full_import(cx: &mut TestAppContext) {
            assert!(held_after_routing(cx, BundleKind::Full));
        }

        #[gpui::test]
        fn held_by_routed_pack_import(cx: &mut TestAppContext) {
            assert!(held_after_routing(cx, BundleKind::Pack));
        }

        #[gpui::test]
        fn held_by_routed_setup_import(cx: &mut TestAppContext) {
            assert!(held_after_routing(cx, BundleKind::Setup));
        }

        #[gpui::test]
        fn released_by_unreadable_import(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, false);
            let kind = Err(TransferError::NotABundle);

            rig.flows.update(cx, |flows, cx| {
                flows.route_import(PathBuf::from("picked.forgebundle"), kind, cx)
            });

            assert!(!lock.exclusivity.is_held());
        }

        #[gpui::test]
        fn released_by_finished_backup(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, true);
            let prompt = start_backup_to_backups_dir(cx, &rig);

            confirm_passphrase(cx, &prompt);
            settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));

            assert!(!lock.exclusivity.is_held());
        }

        #[gpui::test]
        fn released_by_failed_backup(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, true);
            std::fs::write(backups_dir(&rig.world.data_dir()), b"not a folder").unwrap();
            let prompt = start_backup_to_backups_dir(cx, &rig);

            confirm_passphrase(cx, &prompt);
            settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));

            assert!(!lock.exclusivity.is_held());
        }

        #[gpui::test]
        fn released_by_cancelled_backup(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, false);
            let prompt = start_backup_to_backups_dir(cx, &rig);

            prompt.update(cx, |_, cx| cx.emit(BackupPassphraseEvent::Cancelled));
            cx.run_until_parked();

            assert!(!lock.exclusivity.is_held());
        }
    }

    mod manual_backup {
        use super::*;

        #[gpui::test]
        fn finished_shows_success_toast(cx: &mut TestAppContext) {
            let (rig, _lock) = shared_rig(cx, true);
            let prompt = start_backup_to_backups_dir(cx, &rig);

            confirm_passphrase(cx, &prompt);
            settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));

            assert_eq!(toast_kinds(cx), vec![ToastKind::Success]);
        }

        #[gpui::test]
        fn finished_remeasures_storage(cx: &mut TestAppContext) {
            let (rig, lock) = shared_rig(cx, true);
            settle_until(cx, &rig.rt, |_| measured_backups(&lock).is_some());
            let before = measured_backups(&lock);
            let prompt = start_backup_to_backups_dir(cx, &rig);

            confirm_passphrase(cx, &prompt);
            settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));
            settle_until(cx, &rig.rt, |_| measured_backups(&lock) != before);

            assert_eq!(
                (
                    before,
                    measured_backups(&lock).is_some_and(|bytes| bytes > 0)
                ),
                (Some(0), true)
            );
        }

        #[gpui::test]
        fn failed_shows_error_toast(cx: &mut TestAppContext) {
            let (rig, _lock) = shared_rig(cx, true);
            std::fs::write(backups_dir(&rig.world.data_dir()), b"not a folder").unwrap();
            let prompt = start_backup_to_backups_dir(cx, &rig);

            confirm_passphrase(cx, &prompt);
            settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));

            assert_eq!(toast_kinds(cx), vec![ToastKind::Error]);
        }
    }

    mod watching_scheduled {
        use super::*;

        #[gpui::test]
        fn repaints_only_on_running_state_change(cx: &mut TestAppContext) {
            let rig = rig_with(cx, true);
            let schedule = rig
                .rt
                .block_on(async { crate::test_support::gated_running_schedule() });
            let (pack, data_dir) = (rig.services.clone(), rig.world.data_dir());
            let handle = schedule.handle.clone();
            let flows = cx.new(|cx| {
                TransferFlows::new(pack, data_dir, cx)
                    .with_shared_exclusivity(TransferExclusivity::new(), handle)
                    .watching_scheduled(cx)
            });
            cx.run_until_parked();
            let repaints = std::rc::Rc::new(std::cell::Cell::new(0));
            let counter = std::rc::Rc::clone(&repaints);
            cx.update(|cx| {
                cx.observe(&flows, move |_, _| counter.set(counter.get() + 1))
                    .detach();
            });
            let mut status = schedule.handle.status();
            let mut settle_on = |cx: &mut TestAppContext, state: ScheduleState| {
                rig.rt.block_on(async {
                    within_hang_guard(status.wait_for(|s| s.state == state))
                        .await
                        .unwrap();
                });
                cx.run_until_parked();
                repaints.get()
            };

            let started = settle_on(cx, ScheduleState::Running);
            schedule.export_gate.notify_one();
            let stopped = settle_on(cx, ScheduleState::Idle);
            schedule.handle.set_suspended(true);
            let suspended = settle_on(cx, ScheduleState::Suspended);

            assert_eq!((started, stopped, suspended), (1, 2, 2));
        }
    }
}
