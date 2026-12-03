use std::sync::Arc;

use forge_components::{Icon, PushToast, ToastAction, ToastData, ToastKind, Toasts, tr};
use forge_storage::SettingsRepo;
use forge_transfer::{ScheduleKey, ScheduledBackupHandle};
use gpui::{
    AnyView, App, AppContext, Context, Entity, EventEmitter, Global, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div,
};
use tokio::runtime::Handle;

use crate::app::async_bridge;
use crate::data_flows::backup_passphrase_modal::{
    BackupPassphraseEvent, BackupPassphraseModal, PassphrasePurpose,
};
use crate::data_flows::backup_schedule::{KeyFailure, KeyWork, outdated_schedule_key, store_key};

pub(crate) struct ScheduleKeyRenewed(pub ScheduleKey);

struct RenewPrompt {
    modal: Entity<BackupPassphraseModal>,
    _sub: Subscription,
}

pub(crate) struct ScheduleKeyRenewal {
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    service: ScheduledBackupHandle,
    outdated: Option<ScheduleKey>,
    notice: Option<u64>,
    prompt: Option<RenewPrompt>,
}

impl EventEmitter<ScheduleKeyRenewed> for ScheduleKeyRenewal {}

struct ActiveScheduleKeyRenewal(Entity<ScheduleKeyRenewal>);

impl Global for ActiveScheduleKeyRenewal {}

pub(crate) fn install_schedule_key_renewal(
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    service: ScheduledBackupHandle,
    cx: &mut App,
) {
    let renewal = cx.new(|_| ScheduleKeyRenewal::new(settings, rt_handle, service));
    cx.set_global(ActiveScheduleKeyRenewal(renewal));
}

pub(crate) fn schedule_key_renewal(cx: &App) -> Option<Entity<ScheduleKeyRenewal>> {
    cx.try_global::<ActiveScheduleKeyRenewal>()
        .map(|active| active.0.clone())
}

pub(crate) fn schedule_key_renewal_view(cx: &App) -> Option<AnyView> {
    schedule_key_renewal(cx).map(AnyView::from)
}

pub(crate) fn look_for_outdated_schedule_key(cx: &mut App) {
    if let Some(renewal) = schedule_key_renewal(cx) {
        renewal.update(cx, |renewal, cx| renewal.look_for_outdated_key(cx));
    }
}

impl ScheduleKeyRenewal {
    pub(crate) fn new(
        settings: Arc<dyn SettingsRepo>,
        rt_handle: Handle,
        service: ScheduledBackupHandle,
    ) -> Self {
        Self {
            settings,
            rt_handle,
            service,
            outdated: None,
            notice: None,
            prompt: None,
        }
    }

    pub(crate) fn look_for_outdated_key(&mut self, cx: &mut Context<Self>) {
        async_bridge::run_async(
            &self.rt_handle,
            outdated_schedule_key(Arc::clone(&self.settings)),
            |this, found, cx| match found {
                Ok(key) => this.outdated_key_found(key, cx),
                Err(error) => {
                    tracing::warn!(%error, "could not read the backup schedule key");
                }
            },
            cx,
        );
    }

    pub(crate) fn outdated_key_found(&mut self, key: Option<ScheduleKey>, cx: &mut Context<Self>) {
        self.outdated = key.filter(ScheduleKey::is_outdated);
        if self.outdated.is_some() {
            self.raise_notice(cx);
        } else {
            self.dismiss_notice(cx);
        }
        cx.notify();
    }

    pub(crate) fn key_replaced(&mut self, cx: &mut Context<Self>) {
        self.outdated = None;
        self.prompt = None;
        self.dismiss_notice(cx);
        cx.notify();
    }

    fn raise_notice(&mut self, cx: &mut Context<Self>) {
        if !cx.has_global::<Toasts>() {
            return;
        }
        if self
            .notice
            .is_some_and(|id| cx.global::<Toasts>().contains(id))
        {
            return;
        }
        let renewal = cx.weak_entity();
        let action = ToastAction::new(tr!("backup_schedule_renew_btn"), move |_window, cx| {
            if let Some(renewal) = renewal.upgrade() {
                renewal.update(cx, |renewal, cx| renewal.open(cx));
            }
        });
        self.notice = Some(cx.global_mut::<Toasts>().show(ToastData {
            id: 0,
            kind: ToastKind::Warn,
            message: tr!("backup_schedule_renew_notice").into(),
            icon: Some(Icon::Key),
            action: Some(action),
            secondary_action: None,
            progress: None,
        }));
    }

    fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.notice.take()
            && cx.has_global::<Toasts>()
        {
            cx.global_mut::<Toasts>().dismiss(id);
        }
    }

    pub(crate) fn open(&mut self, cx: &mut Context<Self>) {
        if self.prompt.is_some() || self.outdated.is_none() {
            return;
        }
        let modal =
            cx.new(|cx| BackupPassphraseModal::with_purpose(PassphrasePurpose::ScheduleRenew, cx));
        let sub = cx.subscribe(
            &modal,
            |this, _modal, event: &BackupPassphraseEvent, cx| match event {
                BackupPassphraseEvent::Confirmed => this.confirmed(cx),
                BackupPassphraseEvent::Cancelled => this.cancelled(cx),
            },
        );
        self.prompt = Some(RenewPrompt { modal, _sub: sub });
        cx.notify();
    }

    fn cancelled(&mut self, cx: &mut Context<Self>) {
        self.prompt = None;
        if self.outdated.is_some() {
            self.raise_notice(cx);
        }
        cx.notify();
    }

    fn confirmed(&mut self, cx: &mut Context<Self>) {
        let (Some(prompt), Some(key)) = (&self.prompt, self.outdated.clone()) else {
            return;
        };
        let modal = prompt.modal.clone();
        let Some(current) = modal.update(cx, |modal, cx| modal.entered_current(cx)) else {
            return;
        };
        modal.update(cx, |modal, cx| modal.set_working(true, cx));
        let settings = Arc::clone(&self.settings);
        let service = self.service.clone();
        let work = KeyWork::Renew { key, current };
        async_bridge::run_async(
            &self.rt_handle,
            async move {
                let key = tokio::task::spawn_blocking(move || work.run())
                    .await
                    .map_err(|error| KeyFailure::Failed(error.into()))??;
                store_key(settings.as_ref(), &key, false).await?;
                service.settings_changed();
                Ok::<ScheduleKey, KeyFailure>(key)
            },
            |this, result, cx| this.renew_finished(result, cx),
            cx,
        );
    }

    pub(crate) fn renew_finished(
        &mut self,
        result: Result<ScheduleKey, KeyFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(key) => {
                self.key_replaced(cx);
                cx.push_toast(ToastKind::Success, tr!("backup_schedule_renew_done"));
                cx.emit(ScheduleKeyRenewed(key));
            }
            Err(KeyFailure::WrongCurrent) => {
                if let Some(prompt) = &self.prompt {
                    prompt
                        .modal
                        .update(cx, |modal, cx| modal.reject_current(cx));
                }
            }
            Err(failure) => {
                let message = failure.text();
                tracing::warn!(error = %message, "backup schedule key renewal failed");
                self.cancelled(cx);
                cx.push_toast(
                    ToastKind::Error,
                    tr!("backup_schedule_key_failed", error = message.as_str()),
                );
            }
        }
        cx.notify();
    }
}

impl Render for ScheduleKeyRenewal {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        match &self.prompt {
            Some(prompt) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(prompt.modal.clone())
                .into_any_element(),
            None => div().into_any_element(),
        }
    }
}
