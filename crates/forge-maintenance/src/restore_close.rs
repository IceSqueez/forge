use std::path::PathBuf;

use forge_components::{PushToast, ToastKind, tr};
use forge_transfer::{
    ScheduledBackupHandle, StagedRestore, UpdateActivity, cancel_pending_restore,
    discard_staged_restore,
};
use gpui::{App, Context, Entity, EventEmitter, Global};
use tokio::runtime::Handle;

use crate::maintenance_failure::transfer_failure;
use crate::update_exit::ExitHandoff;
use crate::update_flow::UpdateFlow;
use forge_ui_base::RepoFailure;
use forge_ui_base::run_async;

pub enum RestoreCloseEvent {
    CloseRequested,
}

enum PendingClose {
    Restore(StagedRestore),
    Restart,
}

pub struct RestoreClose {
    pending: Option<PendingClose>,
    update_flow: Entity<UpdateFlow>,
    data_dir: PathBuf,
    rt_handle: Handle,
    scheduled: Option<ScheduledBackupHandle>,
}

pub struct RestoreRoute(pub Entity<RestoreClose>);

impl Global for RestoreRoute {}

impl EventEmitter<RestoreCloseEvent> for RestoreClose {}

impl RestoreClose {
    pub fn new(update_flow: Entity<UpdateFlow>, data_dir: PathBuf, rt_handle: Handle) -> Self {
        Self {
            pending: None,
            update_flow,
            data_dir,
            rt_handle,
            scheduled: None,
        }
    }

    #[must_use]
    pub fn with_scheduled_backups(mut self, scheduled: ScheduledBackupHandle) -> Self {
        self.scheduled = Some(scheduled);
        self
    }

    fn suspend_scheduled_backups(&self, suspended: bool) {
        if let Some(scheduled) = &self.scheduled {
            scheduled.set_suspended(suspended);
        }
    }

    pub fn route(cx: &App) -> Option<Entity<RestoreClose>> {
        cx.try_global::<RestoreRoute>().map(|route| route.0.clone())
    }

    pub(crate) fn update_activity(&self, cx: &App) -> UpdateActivity {
        if self.update_flow.read(cx).has_staged_update() {
            UpdateActivity::Staged
        } else {
            UpdateActivity::Idle
        }
    }

    pub(crate) fn request(&mut self, staged: StagedRestore, cx: &mut Context<Self>) {
        self.arm(PendingClose::Restore(staged), cx);
    }

    pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
        if matches!(self.pending, Some(PendingClose::Restore(_))) {
            return;
        }
        self.arm(PendingClose::Restart, cx);
    }

    fn arm(&mut self, pending: PendingClose, cx: &mut Context<Self>) {
        if matches!(pending, PendingClose::Restore(_)) {
            self.suspend_scheduled_backups(true);
        }
        self.pending = Some(pending);
        if let Some(exit) = cx.try_global::<ExitHandoff>() {
            exit.arm_restore();
        }
        cx.emit(RestoreCloseEvent::CloseRequested);
        cx.notify();
    }

    pub fn abort(&mut self, cx: &mut Context<Self>) {
        self.withdraw(WithdrawNotice::Cancelled, cx);
    }

    pub fn yield_to_update(&mut self, cx: &mut Context<Self>) {
        if matches!(self.pending, Some(PendingClose::Restore(_))) {
            self.withdraw(WithdrawNotice::YieldedToUpdate, cx);
        }
    }

    fn withdraw(&mut self, notice: WithdrawNotice, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if let Some(exit) = cx.try_global::<ExitHandoff>() {
            exit.disarm_restore();
        }
        let PendingClose::Restore(staged) = pending else {
            cx.notify();
            return;
        };
        self.suspend_scheduled_backups(false);
        let data_dir = self.data_dir.clone();
        run_async(
            &self.rt_handle,
            withdraw(data_dir, staged),
            move |_: &mut Self, result, cx| match result {
                Ok(()) => cx.push_toast(notice.kind(), notice.message()),
                Err(error) => {
                    tracing::warn!(error = %error, "cancelled restore could not be withdrawn");
                    cx.push_toast(
                        ToastKind::Error,
                        tr!("restore_close_cancel_failed", error = error.text()),
                    );
                }
            },
            cx,
        );
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum WithdrawNotice {
    Cancelled,
    YieldedToUpdate,
}

impl WithdrawNotice {
    fn kind(self) -> ToastKind {
        match self {
            Self::Cancelled => ToastKind::Info,
            Self::YieldedToUpdate => ToastKind::Warn,
        }
    }

    fn message(self) -> String {
        match self {
            Self::Cancelled => tr!("restore_close_cancelled"),
            Self::YieldedToUpdate => tr!("restore_close_yielded_to_update"),
        }
    }
}

async fn withdraw(data_dir: PathBuf, staged: StagedRestore) -> Result<(), RepoFailure> {
    let cancelled = cancel_pending_restore(&data_dir).await;
    let discarded = discard_staged_restore(staged).await;
    cancelled.and(discarded).map_err(transfer_failure)
}
