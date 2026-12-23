use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{PushToast, ToastKind, tr};
use forge_transfer::{
    BundleKind, ScheduleState, ScheduledBackupHandle, TransferError, TransferExclusivity,
    TransferGuard, read_bundle_kind,
};
use forge_types::ActionId;
use gpui::{AnyView, App, AppContext, Context, Entity, EventEmitter, Global, Subscription};

use crate::data_flows::backup_flow::{BackupFlow, BackupTarget};
use crate::data_flows::pack_export::PackExportFlow;
use crate::data_flows::pack_import_flow::{PackImportFlow, PackImported};
use crate::data_flows::pack_import_live::SetupLiveHandles;
use crate::data_flows::pack_services::PackServices;
use crate::data_flows::restore_flow::{LEGACY_ARCHIVE_DIALOG_EXTENSION, RestoreFlow};
use crate::data_flows::restore_problem::RestoreProblem;
use crate::data_flows::setup_export::SetupExportFlow;
use crate::data_flows::setup_import_flow::{SetupImportFlow, SetupImported};
use crate::ui_base::async_bridge::{self, DialogFilter};
use crate::ui_base::transfer_port::{TransferPort, TransferRequest, TransferStatus};

pub(crate) struct TransferFlows {
    pub(crate) restore: Entity<RestoreFlow>,
    pub(crate) backup: Entity<BackupFlow>,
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

pub(crate) struct TransferRoute(pub(crate) Entity<TransferFlows>);

pub(crate) struct TransferImported;

impl EventEmitter<TransferImported> for TransferFlows {}

impl Global for TransferRoute {}

impl TransferFlows {
    pub(crate) fn new(pack: PackServices, data_dir: PathBuf, cx: &mut Context<Self>) -> Self {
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
    pub(crate) fn with_shared_exclusivity(
        mut self,
        exclusivity: TransferExclusivity,
        scheduled: ScheduledBackupHandle,
    ) -> Self {
        self.exclusivity = exclusivity;
        self.scheduled = Some(scheduled);
        self
    }

    #[must_use]
    pub(crate) fn watching_scheduled(self, cx: &mut Context<Self>) -> Self {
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
    pub(crate) fn with_setup_live(self, live: SetupLiveHandles, cx: &mut Context<Self>) -> Self {
        self.setup_import
            .update(cx, |setup_import, _| setup_import.set_live(live));
        self
    }

    pub(crate) fn route(cx: &App) -> Option<Entity<TransferFlows>> {
        cx.try_global::<TransferRoute>()
            .map(|route| route.0.clone())
    }

    pub(crate) fn is_busy(&self, cx: &App) -> bool {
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
        async_bridge::run_async(
            &self.rt_handle,
            async_bridge::pick_file(Some(filter)),
            |this, result, cx| this.import_picked(result, cx),
            cx,
        );
        cx.notify();
    }

    fn import_picked(&mut self, picked: Option<PathBuf>, cx: &mut Context<Self>) {
        match picked {
            Some(path) => {
                let bundle = path.clone();
                async_bridge::run_async(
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

    pub(crate) fn backup_to_backups_dir(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn start_restore(&mut self, cx: &mut Context<Self>) {
        if self.refused_while_busy(cx) {
            return;
        }
        self.restore.update(cx, |restore, cx| restore.start(cx));
        self.settle_guard(cx);
    }

    pub(crate) fn request(&mut self, request: &TransferRequest, cx: &mut Context<Self>) {
        match request {
            TransferRequest::Import => self.request_import(cx),
            TransferRequest::FullBackup => self.export_full_backup(cx),
            TransferRequest::Pack => self.export_pack(cx),
            TransferRequest::PackOf(preselected) => self.export_pack_of(preselected.clone(), cx),
            TransferRequest::Setup => self.export_setup(cx),
        }
    }

    pub(crate) fn port(flows: &Entity<Self>, cx: &mut App) -> TransferPort {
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

    pub(crate) fn views(&self) -> [AnyView; 6] {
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
    use forge_types::ActionId;
    use gpui::{AppContext, Entity, TestAppContext};

    use super::{TransferFlows, TransferRoute};
    use crate::app::i18n::install_language;
    use crate::audience::event_loss::EventLoss;
    use crate::audience::home::HomeView;
    use crate::audience::home_stats::HomeStats;
    use crate::data_flows::backup_passphrase_modal::{
        BackupPassphraseEvent, BackupPassphraseModal,
    };
    use crate::data_flows::pack_services::PackServices;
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
        let stats = cx.new(|_| HomeStats::new());
        let data_dir = world.data_dir();
        let pack = services.clone();
        let flows = cx.new(|cx| TransferFlows::new(stats, pack, data_dir, cx));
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

    fn starts() -> [(&'static str, Start, Probe); 5] {
        [
            (
                "backup",
                |flows, cx| flows.export_full_backup(cx),
                |flows, cx| flows.backup.read(cx).is_busy(),
            ),
            (
                "export_pack",
                |flows, cx| flows.export_pack(cx),
                |flows, cx| flows.pack_export.read(cx).is_busy(),
            ),
            (
                "export_pack_of",
                |flows, cx| flows.export_pack_of(vec![ActionId::new()], cx),
                |flows, cx| flows.pack_export.read(cx).is_busy(),
            ),
            (
                "export_setup",
                |flows, cx| flows.export_setup(cx),
                |flows, cx| flows.setup_export.read(cx).is_busy(),
            ),
            (
                "start_restore",
                |flows, cx| flows.start_restore(cx),
                |flows, cx| flows.restore.read(cx).is_busy(),
            ),
        ]
    }

    fn entries(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |listing| listing.count())
    }

    #[gpui::test]
    fn each_bundle_kind_opens_its_own_import_flow(cx: &mut TestAppContext) {
        let mut routed = Vec::new();

        for kind in [BundleKind::Full, BundleKind::Pack, BundleKind::Setup] {
            let rig = stalled_rig(cx);
            rig.flows.update(cx, |flows, cx| {
                flows.route_import(PathBuf::from("picked.forgebundle"), Ok(kind), cx)
            });
            routed.push(busy_flows(cx, &rig));
        }

        assert_eq!(
            routed,
            vec![
                (true, false, false),
                (false, true, false),
                (false, false, true)
            ]
        );
    }

    #[gpui::test]
    fn a_json_file_is_refused_with_an_error_and_opens_no_flow(cx: &mut TestAppContext) {
        let rig = stalled_rig(cx);
        let dir = tempfile::tempdir().unwrap();
        let json = dir.path().join("action.json");
        std::fs::write(&json, br#"{"name":"Greeter"}"#).unwrap();
        let kind = rig.rt.block_on(read_bundle_kind(json.clone()));

        rig.flows
            .update(cx, |flows, cx| flows.route_import(json, kind, cx));

        let kinds: Vec<ToastKind> = toasts(cx).into_iter().map(|toast| toast.0).collect();
        assert_eq!(
            (busy_flows(cx, &rig), kinds),
            ((false, false, false), vec![ToastKind::Error])
        );
    }

    #[gpui::test]
    fn every_transfer_start_is_refused_with_a_warning_while_another_transfer_runs(
        cx: &mut TestAppContext,
    ) {
        let mut outcomes = Vec::new();
        let mut expected = Vec::new();

        for (name, start, started) in starts() {
            let rig = stalled_rig(cx);
            rig.flows.update(cx, |flows, cx| {
                flows.route_import(
                    PathBuf::from("picked.forgebundle"),
                    Ok(BundleKind::Pack),
                    cx,
                )
            });

            rig.flows.update(cx, start);

            let opened = rig.flows.read_with(cx, started);
            outcomes.push((name, opened, toasts(cx)));
            expected.push((
                name,
                false,
                vec![(ToastKind::Warn, tr!("transfer_busy_already"))],
            ));
        }

        assert_eq!(outcomes, expected);
    }

    #[gpui::test]
    fn an_idle_transfer_start_opens_its_flow_without_a_warning(cx: &mut TestAppContext) {
        let mut outcomes = Vec::new();

        for (name, start, started) in starts()
            .into_iter()
            .filter(|(name, _, _)| *name != "start_restore")
        {
            let rig = stalled_rig(cx);

            rig.flows.update(cx, start);

            let opened = rig.flows.read_with(cx, started);
            outcomes.push((name, opened, toasts(cx).len()));
        }

        assert_eq!(
            outcomes,
            vec![
                ("backup", true, 0),
                ("export_pack", true, 0),
                ("export_pack_of", true, 0),
                ("export_setup", true, 0),
            ]
        );
    }

    #[gpui::test]
    fn a_running_import_of_any_kind_marks_the_transfers_busy(cx: &mut TestAppContext) {
        let mut busy = Vec::new();

        for kind in [BundleKind::Full, BundleKind::Pack, BundleKind::Setup] {
            let rig = stalled_rig(cx);
            let idle = rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx));
            rig.flows.update(cx, |flows, cx| {
                flows.route_import(PathBuf::from("picked.forgebundle"), Ok(kind), cx)
            });
            let running = rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx));
            busy.push((idle, running));
        }

        assert_eq!(busy, vec![(false, true); 3]);
    }

    #[gpui::test]
    fn an_import_result_lands_with_its_toast_and_cleanup_after_home_is_dropped(
        cx: &mut TestAppContext,
    ) {
        let rig = rig_with(cx, true);
        cx.update(|cx| cx.set_global(TransferRoute(rig.flows.clone())));
        let stats = cx.new(|_| HomeStats::new());
        let event_loss = cx.new(|_| EventLoss::new());
        let services = rig.services.clone();
        let home = cx.new(|cx| HomeView::new(stats, event_loss, services, cx));
        let queue = queue_named("Alerts");
        let action = seed_queued_action(&rig.rt, &rig.world, "Greeter", &queue);
        let pack_bundle = export_pack(&rig.rt, &rig.world, &[action]);
        let route = cx.update(|cx| TransferFlows::route(cx).expect("the route is installed"));

        route.update(cx, |flows, cx| {
            flows.route_import(pack_bundle, Ok(BundleKind::Setup), cx)
        });
        cx.update(move |_| drop(home));
        settle_until(cx, &rig.rt, |cx| !toasts(cx).is_empty());

        let staging = setup_staging_root(&rig.world.data_dir());
        let shown = toasts(cx);
        let kind_mismatch = crate::data_flows::restore_problem::RestoreProblem::KindMismatch {
            expected: BundleKind::Setup,
            found: BundleKind::Pack,
        }
        .message()
        .replace(&crate::test_support::FORMAT_ISOLATES[..], "");
        assert!(
            matches!(
                shown.as_slice(),
                [(ToastKind::Error, message)] if message.contains(kind_mismatch.as_str())
            ) && entries(&staging) == 0
                && !rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx)),
            "toasts {shown:?}, {} staged setups left",
            entries(&staging)
        );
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
        let stats = cx.new(|_| HomeStats::new());
        let pack = rig.services.clone();
        let data_dir = rig.world.data_dir();
        let (shared, handle) = (exclusivity.clone(), scheduled.clone());
        rig.flows = cx.new(|cx| {
            TransferFlows::new(stats, pack, data_dir, cx).with_shared_exclusivity(shared, handle)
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

    #[gpui::test]
    fn every_manual_transfer_is_refused_with_a_warning_while_the_scheduler_holds_the_lock(
        cx: &mut TestAppContext,
    ) {
        let mut outcomes = Vec::new();
        let mut expected = Vec::new();
        let extra: [(&'static str, Start, Probe); 2] = [
            (
                "backup_to_backups_dir",
                |flows, cx| flows.backup_to_backups_dir(cx),
                |flows, cx| flows.backup.read(cx).is_busy(),
            ),
            (
                "request_import",
                |flows, cx| flows.request_import(cx),
                |flows, _| flows.routing,
            ),
        ];

        for (name, start, started) in starts().into_iter().chain(extra) {
            let (rig, lock) = shared_rig(cx, false);
            let scheduler = lock.exclusivity.try_acquire().unwrap();

            rig.flows.update(cx, start);

            let opened = rig.flows.read_with(cx, started);
            let holds = rig.flows.read_with(cx, |flows, _| flows.guard.is_some());
            outcomes.push((name, opened, holds, toasts(cx)));
            expected.push((
                name,
                false,
                false,
                vec![(ToastKind::Warn, tr!("transfer_busy_already"))],
            ));
            drop(scheduler);
        }

        assert_eq!(outcomes, expected);
    }

    #[gpui::test]
    fn the_scheduler_holding_the_lock_marks_the_transfers_busy_until_it_lets_go(
        cx: &mut TestAppContext,
    ) {
        let (rig, lock) = shared_rig(cx, false);
        let busy = |cx: &mut TestAppContext| rig.flows.read_with(cx, |flows, cx| flows.is_busy(cx));

        let idle = busy(cx);
        let scheduler = lock.exclusivity.try_acquire().unwrap();
        let held = busy(cx);
        drop(scheduler);
        let released = busy(cx);

        assert_eq!((idle, held, released), (false, true, false));
    }

    #[gpui::test]
    fn an_open_manual_flow_keeps_the_scheduler_out_of_the_shared_lock(cx: &mut TestAppContext) {
        let mut outcomes = Vec::new();

        for (name, start, _) in starts()
            .into_iter()
            .filter(|(name, _, _)| !matches!(*name, "start_restore" | "export_pack_of"))
        {
            let (rig, lock) = shared_rig(cx, false);

            rig.flows.update(cx, start);

            outcomes.push((name, lock.exclusivity.try_acquire().is_none()));
        }

        assert_eq!(
            outcomes,
            vec![
                ("backup", true),
                ("export_pack", true),
                ("export_setup", true)
            ]
        );
    }

    #[gpui::test]
    fn a_routed_import_keeps_the_lock_while_its_flow_is_open(cx: &mut TestAppContext) {
        let mut held = Vec::new();

        for kind in [BundleKind::Full, BundleKind::Pack, BundleKind::Setup] {
            let (rig, lock) = shared_rig(cx, false);
            rig.flows.update(cx, |flows, cx| {
                flows.route_import(PathBuf::from("picked.forgebundle"), Ok(kind), cx)
            });
            held.push(lock.exclusivity.is_held());
        }

        assert_eq!(held, vec![true; 3]);
    }

    #[gpui::test]
    fn an_unreadable_import_releases_the_lock_it_took(cx: &mut TestAppContext) {
        let (rig, lock) = shared_rig(cx, false);
        let kind = Err(TransferError::NotABundle);

        rig.flows.update(cx, |flows, cx| {
            flows.route_import(PathBuf::from("picked.forgebundle"), kind, cx)
        });

        assert!(!lock.exclusivity.is_held());
    }

    #[gpui::test]
    fn a_finished_manual_backup_releases_the_lock_and_asks_for_a_storage_remeasure(
        cx: &mut TestAppContext,
    ) {
        let (rig, lock) = shared_rig(cx, true);
        settle_until(cx, &rig.rt, |_| measured_backups(&lock).is_some());
        let before = measured_backups(&lock);
        let prompt = start_backup_to_backups_dir(cx, &rig);

        confirm_passphrase(cx, &prompt);
        settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));
        settle_until(cx, &rig.rt, |_| measured_backups(&lock) != before);

        let kinds: Vec<ToastKind> = toasts(cx).into_iter().map(|toast| toast.0).collect();
        assert_eq!(
            (
                lock.exclusivity.is_held(),
                kinds,
                before,
                measured_backups(&lock).is_some_and(|bytes| bytes > 0)
            ),
            (false, vec![ToastKind::Success], Some(0), true)
        );
    }

    #[gpui::test]
    fn a_failed_manual_backup_releases_the_lock(cx: &mut TestAppContext) {
        let (rig, lock) = shared_rig(cx, true);
        std::fs::write(backups_dir(&rig.world.data_dir()), b"not a folder").unwrap();
        let prompt = start_backup_to_backups_dir(cx, &rig);

        confirm_passphrase(cx, &prompt);
        settle_until(cx, &rig.rt, |cx| !backup_running(cx, &rig));

        let kinds: Vec<ToastKind> = toasts(cx).into_iter().map(|toast| toast.0).collect();
        assert_eq!(
            (lock.exclusivity.is_held(), kinds),
            (false, vec![ToastKind::Error])
        );
    }

    #[gpui::test]
    fn a_cancelled_manual_backup_releases_the_lock(cx: &mut TestAppContext) {
        let (rig, lock) = shared_rig(cx, false);
        let prompt = start_backup_to_backups_dir(cx, &rig);
        let while_asking = lock.exclusivity.is_held();

        prompt.update(cx, |_, cx| cx.emit(BackupPassphraseEvent::Cancelled));
        cx.run_until_parked();

        assert_eq!((while_asking, lock.exclusivity.is_held()), (true, false));
    }

    #[gpui::test]
    fn the_flows_repaint_only_when_a_scheduled_run_starts_or_stops(cx: &mut TestAppContext) {
        let rig = rig_with(cx, true);
        let schedule = rig
            .rt
            .block_on(async { crate::test_support::gated_running_schedule() });
        let stats = cx.new(|_| HomeStats::new());
        let (pack, data_dir) = (rig.services.clone(), rig.world.data_dir());
        let handle = schedule.handle.clone();
        let flows = cx.new(|cx| {
            TransferFlows::new(stats, pack, data_dir, cx)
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
