use std::sync::Arc;

use forge_components::{Icon, PushToast, ToastAction, ToastData, ToastKind, Toasts, tr};
use forge_storage::SettingsRepo;
use forge_transfer::{ScheduleKey, ScheduledBackupHandle};
use gpui::{
    AnyView, App, AppContext, Context, Entity, EventEmitter, Global, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div,
};
use tokio::runtime::Handle;

use crate::backup_passphrase_modal::{
    BackupPassphraseEvent, BackupPassphraseModal, PassphrasePurpose,
};
use crate::backup_schedule::{KeyFailure, KeyWork, outdated_schedule_key, store_key};

pub(crate) struct ScheduleKeyRenewed(pub(crate) ScheduleKey);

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

pub fn install_schedule_key_renewal(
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

pub fn schedule_key_renewal_view(cx: &App) -> Option<AnyView> {
    schedule_key_renewal(cx).map(AnyView::from)
}

pub fn look_for_outdated_schedule_key(cx: &mut App) {
    if let Some(renewal) = schedule_key_renewal(cx) {
        renewal.update(cx, |renewal, cx| renewal.look_for_outdated_key(cx));
    }
}

impl ScheduleKeyRenewal {
    fn new(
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

    fn look_for_outdated_key(&mut self, cx: &mut Context<Self>) {
        forge_ui_base::run_async(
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
        forge_ui_base::run_async(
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

    fn renew_finished(&mut self, result: Result<ScheduleKey, KeyFailure>, cx: &mut Context<Self>) {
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use forge_components::{ToastKind, Toasts};
    use forge_storage::settings::core_settings::BACKUP_SCHEDULE_ENABLED;
    use forge_transfer::Passphrase;
    use gpui::TestAppContext;

    use super::*;
    use crate::backup_schedule::tests::{
        CLASSIC_PASSPHRASE, ScheduleRig, ScheduleSeed, classic_key, key_for, schedule_rig,
    };
    use crate::test_support::settle_until;

    const WRONG_PASSPHRASE: &str = "incorrect donkey battery clip";

    impl ScheduleKeyRenewal {
        pub(crate) fn dialog(&self) -> Option<Entity<BackupPassphraseModal>> {
            self.prompt.as_ref().map(|prompt| prompt.modal.clone())
        }
    }

    fn renewal_rig(cx: &mut TestAppContext) -> (ScheduleRig, Entity<ScheduleKeyRenewal>) {
        let rig = schedule_rig(
            cx,
            &[
                ScheduleSeed::Enabled(false),
                ScheduleSeed::Key(classic_key().encode().unwrap()),
            ],
        );
        let renewal = rig.install_renewal(cx);
        (rig, renewal)
    }

    fn announce(
        cx: &mut TestAppContext,
        renewal: &Entity<ScheduleKeyRenewal>,
        key: Option<ScheduleKey>,
    ) {
        renewal.update(cx, |renewal, cx| renewal.outdated_key_found(key, cx));
    }

    fn toasts_of(cx: &mut TestAppContext, kind: ToastKind) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == kind)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn clear_toasts(cx: &mut TestAppContext) {
        cx.update(|cx| *cx.global_mut::<Toasts>() = Toasts::new());
    }

    fn dialog_of(
        cx: &mut TestAppContext,
        renewal: &Entity<ScheduleKeyRenewal>,
    ) -> Option<Entity<BackupPassphraseModal>> {
        renewal.read_with(cx, |renewal, _| renewal.dialog())
    }

    fn answer(cx: &mut TestAppContext, renewal: &Entity<ScheduleKeyRenewal>, current: &str) {
        let modal = dialog_of(cx, renewal).expect("an open renewal dialog");
        modal.update(cx, |modal, cx| {
            modal.fill(Some(current), "", "", cx);
            modal.submit(cx);
        });
    }

    fn renewals(
        cx: &mut TestAppContext,
        renewal: &Entity<ScheduleKeyRenewal>,
    ) -> Rc<RefCell<Vec<ScheduleKey>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        cx.update(|cx| {
            cx.subscribe(renewal, move |_, event: &ScheduleKeyRenewed, _| {
                sink.borrow_mut().push(event.0.clone());
            })
            .detach();
        });
        seen
    }

    fn opened_renewal(cx: &mut TestAppContext) -> (ScheduleRig, Entity<ScheduleKeyRenewal>) {
        let (rig, renewal) = renewal_rig(cx);
        announce(cx, &renewal, Some(classic_key()));
        renewal.update(cx, |renewal, cx| renewal.open(cx));
        (rig, renewal)
    }

    fn renewed(
        cx: &mut TestAppContext,
    ) -> (
        ScheduleRig,
        Entity<ScheduleKeyRenewal>,
        Rc<RefCell<Vec<ScheduleKey>>>,
    ) {
        let (rig, renewal) = renewal_rig(cx);
        let announced = renewals(cx, &renewal);
        announce(cx, &renewal, Some(classic_key()));
        renewal.update(cx, |renewal, cx| renewal.open(cx));
        answer(cx, &renewal, CLASSIC_PASSPHRASE);
        settle_until(cx, &rig.rt, |cx| dialog_of(cx, &renewal).is_none());
        (rig, renewal, announced)
    }

    mod notice {
        use rstest::rstest;

        use super::*;
        use crate::test_support::in_test_app;

        #[gpui::test]
        fn raises_one_warning_for_repeated_classic_key(cx: &mut TestAppContext) {
            let (_rig, renewal) = renewal_rig(cx);

            announce(cx, &renewal, Some(classic_key()));
            announce(cx, &renewal, Some(classic_key()));

            let raised: Vec<(String, Option<String>)> = cx.update(|cx| {
                cx.global::<Toasts>()
                    .items()
                    .iter()
                    .filter(|toast| toast.kind == ToastKind::Warn)
                    .map(|toast| {
                        (
                            toast.message.to_string(),
                            toast.action.as_ref().map(|action| action.label.to_string()),
                        )
                    })
                    .collect()
            });
            assert_eq!(
                raised,
                vec![(
                    tr!("backup_schedule_renew_notice"),
                    Some(tr!("backup_schedule_renew_btn"))
                )]
            );
        }

        #[gpui::test]
        fn action_opens_renewal_dialog(cx: &mut TestAppContext) {
            let (_rig, renewal) = renewal_rig(cx);
            announce(cx, &renewal, Some(classic_key()));
            let action = cx.update(|cx| {
                let toasts = cx.global_mut::<Toasts>();
                let id = toasts.items()[0].id;
                toasts.take(id).and_then(|toast| toast.action).unwrap()
            });
            let window = cx.add_empty_window();

            window.update(|window, cx| (action.on_action)(window, cx));

            assert!(dialog_of(cx, &renewal).is_some());
        }

        #[gpui::test]
        fn stays_absent_for_current_key(cx: &mut TestAppContext) {
            let (_rig, renewal) = renewal_rig(cx);

            announce(cx, &renewal, Some(key_for(CLASSIC_PASSPHRASE)));

            assert_eq!(toasts_of(cx, ToastKind::Warn).len(), 0);
        }

        #[rstest]
        #[case::by_current_key(Some(key_for(CLASSIC_PASSPHRASE)))]
        #[case::by_missing_key(None)]
        fn withdrawn(#[case] reported: Option<ScheduleKey>) {
            in_test_app(move |cx| {
                let (_rig, renewal) = renewal_rig(cx);
                announce(cx, &renewal, Some(classic_key()));

                announce(cx, &renewal, reported);

                assert_eq!(toasts_of(cx, ToastKind::Warn).len(), 0);
            });
        }
    }

    mod open {
        use super::*;

        #[gpui::test]
        fn shows_no_dialog_without_outdated_key(cx: &mut TestAppContext) {
            let (_rig, renewal) = renewal_rig(cx);

            renewal.update(cx, |renewal, cx| renewal.open(cx));

            assert!(dialog_of(cx, &renewal).is_none());
        }

        #[gpui::test]
        fn keeps_open_dialog(cx: &mut TestAppContext) {
            let (_rig, renewal) = opened_renewal(cx);
            let first = dialog_of(cx, &renewal)
                .map(|modal| modal.entity_id())
                .expect("an open renewal dialog");

            renewal.update(cx, |renewal, cx| renewal.open(cx));

            assert_eq!(
                dialog_of(cx, &renewal).map(|modal| modal.entity_id()),
                Some(first)
            );
        }
    }

    mod wrong_passphrase {
        use super::*;

        fn answered_wrong(cx: &mut TestAppContext) -> (ScheduleRig, Entity<ScheduleKeyRenewal>) {
            let (rig, renewal) = opened_renewal(cx);
            answer(cx, &renewal, WRONG_PASSPHRASE);
            settle_until(cx, &rig.rt, |cx| {
                dialog_of(cx, &renewal).is_some_and(|modal| {
                    modal.read_with(cx, |m, _| m.shown_current_error().is_some())
                })
            });
            (rig, renewal)
        }

        #[gpui::test]
        fn keeps_dialog_open(cx: &mut TestAppContext) {
            let (_rig, renewal) = answered_wrong(cx);

            assert!(dialog_of(cx, &renewal).is_some());
        }

        #[gpui::test]
        fn keeps_stored_key(cx: &mut TestAppContext) {
            let (rig, _renewal) = answered_wrong(cx);

            assert_eq!(rig.stored_key(), Some(classic_key()));
        }
    }

    mod renewal {
        use super::*;

        #[gpui::test]
        fn stores_current_key(cx: &mut TestAppContext) {
            let (rig, _renewal, _announced) = renewed(cx);

            let stored = rig.stored_key().unwrap();

            assert_eq!(
                (
                    stored.is_outdated(),
                    stored.recipient != classic_key().recipient
                ),
                (false, true)
            );
        }

        #[gpui::test]
        fn leaves_schedule_switch_off(cx: &mut TestAppContext) {
            let (rig, _renewal, _announced) = renewed(cx);

            assert_eq!(rig.stored(&BACKUP_SCHEDULE_ENABLED), Some(false));
        }

        #[gpui::test]
        fn announces_renewed_key(cx: &mut TestAppContext) {
            let (rig, _renewal, announced) = renewed(cx);

            assert_eq!(announced.borrow().clone(), vec![rig.stored_key().unwrap()]);
        }

        #[gpui::test]
        fn withdraws_notice(cx: &mut TestAppContext) {
            let (_rig, _renewal, _announced) = renewed(cx);

            assert_eq!(toasts_of(cx, ToastKind::Warn), Vec::<String>::new());
        }

        #[gpui::test]
        fn shows_success_toast(cx: &mut TestAppContext) {
            let (_rig, _renewal, _announced) = renewed(cx);

            assert_eq!(
                toasts_of(cx, ToastKind::Success),
                vec![tr!("backup_schedule_renew_done")]
            );
        }
    }

    mod cancel {
        use super::*;

        fn cancelled(cx: &mut TestAppContext) -> (ScheduleRig, Entity<ScheduleKeyRenewal>) {
            let (rig, renewal) = opened_renewal(cx);
            clear_toasts(cx);
            let modal = dialog_of(cx, &renewal).unwrap();
            modal.update(cx, |_, cx| cx.emit(BackupPassphraseEvent::Cancelled));
            cx.run_until_parked();
            (rig, renewal)
        }

        #[gpui::test]
        fn closes_dialog(cx: &mut TestAppContext) {
            let (_rig, renewal) = cancelled(cx);

            assert!(dialog_of(cx, &renewal).is_none());
        }

        #[gpui::test]
        fn restores_notice(cx: &mut TestAppContext) {
            let (_rig, _renewal) = cancelled(cx);

            assert_eq!(toasts_of(cx, ToastKind::Warn).len(), 1);
        }
    }

    mod damaged_identity {
        use super::*;

        fn damaged() -> ScheduleKey {
            ScheduleKey {
                wrapped_identity: "not base64 at all".to_owned(),
                ..classic_key()
            }
        }

        fn answered(cx: &mut TestAppContext) -> ScheduleRig {
            let (rig, renewal) = renewal_rig(cx);
            announce(cx, &renewal, Some(damaged()));
            renewal.update(cx, |renewal, cx| renewal.open(cx));
            clear_toasts(cx);
            answer(cx, &renewal, CLASSIC_PASSPHRASE);
            settle_until(cx, &rig.rt, |cx| dialog_of(cx, &renewal).is_none());
            rig
        }

        #[gpui::test]
        fn reports_failure(cx: &mut TestAppContext) {
            let _rig = answered(cx);

            let reason = KeyWork::Renew {
                key: damaged(),
                current: Passphrase::new(CLASSIC_PASSPHRASE.to_owned()),
            }
            .run()
            .unwrap_err()
            .text();

            assert_eq!(
                toasts_of(cx, ToastKind::Error),
                vec![tr!("backup_schedule_key_failed", error = reason.as_str())]
            );
        }

        #[gpui::test]
        fn restores_notice(cx: &mut TestAppContext) {
            let _rig = answered(cx);

            assert_eq!(toasts_of(cx, ToastKind::Warn).len(), 1);
        }
    }
}
