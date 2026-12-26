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
