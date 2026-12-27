use std::sync::Arc;

use forge_components::{
    ActivePresentation, Icon, PushToast, ToastKind, setting_row, setting_rows, toggle, tr,
};
use forge_integration_lifecycle::{NotificationPolicyHandle, NotificationPreferences};
use forge_storage::{Flag, Setting, SettingsRepo, StorageError, write_setting};
use gpui::{App, ClickEvent, Context, IntoElement, ParentElement, Render, Styled, Window, div};
use tokio::runtime::Handle;

use crate::settings_pane_header::SettingsPaneHeader;
use forge_maintenance::BackupFailureNoticePreference;
use forge_maintenance::SCHEDULED_BACKUP_FAILURE_OS_NOTICE;
use forge_ui_base::SettingsSection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotificationToggle {
    ActionFailureNotice,
    ConnectionLossCue,
}

impl NotificationToggle {
    const ALL: [NotificationToggle; 2] = [
        NotificationToggle::ActionFailureNotice,
        NotificationToggle::ConnectionLossCue,
    ];

    fn declaration(self) -> &'static Setting<Flag> {
        match self {
            NotificationToggle::ActionFailureNotice => {
                &forge_integration_lifecycle::ACTION_FAILURE_OS_NOTICE
            }
            NotificationToggle::ConnectionLossCue => {
                &forge_integration_lifecycle::CONNECTION_LOSS_SOUND
            }
        }
    }

    fn read(self, preferences: &NotificationPreferences) -> bool {
        match self {
            NotificationToggle::ActionFailureNotice => preferences.action_failure_notice,
            NotificationToggle::ConnectionLossCue => preferences.connection_loss_cue,
        }
    }

    fn write(self, preferences: &mut NotificationPreferences, value: bool) {
        match self {
            NotificationToggle::ActionFailureNotice => preferences.action_failure_notice = value,
            NotificationToggle::ConnectionLossCue => preferences.connection_loss_cue = value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum NotificationSetting {
    Policy(NotificationToggle),
    ScheduledBackupFailureNotice,
}

impl From<NotificationToggle> for NotificationSetting {
    fn from(toggle: NotificationToggle) -> Self {
        NotificationSetting::Policy(toggle)
    }
}

impl NotificationSetting {
    fn all() -> impl Iterator<Item = NotificationSetting> {
        NotificationToggle::ALL
            .into_iter()
            .map(NotificationSetting::from)
            .chain([NotificationSetting::ScheduledBackupFailureNotice])
    }

    fn declaration(self) -> &'static Setting<Flag> {
        match self {
            NotificationSetting::Policy(toggle) => toggle.declaration(),
            NotificationSetting::ScheduledBackupFailureNotice => {
                &SCHEDULED_BACKUP_FAILURE_OS_NOTICE
            }
        }
    }

    fn element_id(self) -> &'static str {
        match self {
            NotificationSetting::Policy(NotificationToggle::ActionFailureNotice) => {
                "settings-notifications-action-failure"
            }
            NotificationSetting::Policy(NotificationToggle::ConnectionLossCue) => {
                "settings-notifications-connection-loss"
            }
            NotificationSetting::ScheduledBackupFailureNotice => {
                "settings-notifications-scheduled-backup-failure"
            }
        }
    }

    fn icon(self) -> Icon {
        match self {
            NotificationSetting::Policy(NotificationToggle::ActionFailureNotice) => Icon::Bell,
            NotificationSetting::Policy(NotificationToggle::ConnectionLossCue) => {
                Icon::AlertTriangle
            }
            NotificationSetting::ScheduledBackupFailureNotice => Icon::Database,
        }
    }

    fn label(self) -> String {
        match self {
            NotificationSetting::Policy(NotificationToggle::ActionFailureNotice) => {
                tr!("settings_notifications_action_failure_label")
            }
            NotificationSetting::Policy(NotificationToggle::ConnectionLossCue) => {
                tr!("settings_notifications_connection_loss_label")
            }
            NotificationSetting::ScheduledBackupFailureNotice => {
                tr!("settings_notifications_scheduled_backup_failure_label")
            }
        }
    }

    fn hint(self) -> String {
        match self {
            NotificationSetting::Policy(NotificationToggle::ActionFailureNotice) => {
                tr!("settings_notifications_action_failure_hint")
            }
            NotificationSetting::Policy(NotificationToggle::ConnectionLossCue) => {
                tr!("settings_notifications_connection_loss_hint")
            }
            NotificationSetting::ScheduledBackupFailureNotice => {
                tr!("settings_notifications_scheduled_backup_failure_hint")
            }
        }
    }
}

pub(crate) struct SettingsNotificationsView {
    settings: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    policy: NotificationPolicyHandle,
    preferences: NotificationPreferences,
    stored: NotificationPreferences,
    backup_failure_notice: bool,
    stored_backup_failure_notice: bool,
    writing: Vec<NotificationSetting>,
}

impl SettingsNotificationsView {
    pub(crate) fn new(
        settings: Arc<dyn SettingsRepo>,
        rt_handle: Handle,
        policy: NotificationPolicyHandle,
    ) -> Self {
        let preferences = policy.preferences();
        let backup_failure_notice = BackupFailureNoticePreference::default().0;
        Self {
            settings,
            rt_handle,
            policy,
            preferences,
            stored: preferences,
            backup_failure_notice,
            stored_backup_failure_notice: backup_failure_notice,
            writing: Vec::new(),
        }
    }

    #[must_use]
    pub(crate) fn with_backup_failure_notice(mut self, cx: &App) -> Self {
        let enabled = BackupFailureNoticePreference::current(cx);
        self.backup_failure_notice = enabled;
        self.stored_backup_failure_notice = enabled;
        self
    }

    fn shown(&self, setting: NotificationSetting) -> bool {
        match setting {
            NotificationSetting::Policy(toggle) => toggle.read(&self.preferences),
            NotificationSetting::ScheduledBackupFailureNotice => self.backup_failure_notice,
        }
    }

    fn stored_value(&self, setting: NotificationSetting) -> bool {
        match setting {
            NotificationSetting::Policy(toggle) => toggle.read(&self.stored),
            NotificationSetting::ScheduledBackupFailureNotice => self.stored_backup_failure_notice,
        }
    }

    fn show(&mut self, setting: NotificationSetting, value: bool) {
        match setting {
            NotificationSetting::Policy(toggle) => toggle.write(&mut self.preferences, value),
            NotificationSetting::ScheduledBackupFailureNotice => {
                self.backup_failure_notice = value;
            }
        }
    }

    fn record_stored(&mut self, setting: NotificationSetting, value: bool, cx: &mut App) {
        match setting {
            NotificationSetting::Policy(toggle) => {
                toggle.write(&mut self.stored, value);
                self.policy.set_preferences(self.stored);
            }
            NotificationSetting::ScheduledBackupFailureNotice => {
                self.stored_backup_failure_notice = value;
                cx.set_global(BackupFailureNoticePreference(value));
            }
        }
    }

    fn flip(&mut self, setting: impl Into<NotificationSetting>, cx: &mut Context<Self>) {
        let setting = setting.into();
        let value = !self.shown(setting);
        self.show(setting, value);
        if !self.writing.contains(&setting) {
            self.start_write(setting, value, cx);
        }
        cx.notify();
    }

    fn start_write(&mut self, setting: NotificationSetting, value: bool, cx: &mut Context<Self>) {
        self.writing.push(setting);
        let repo = Arc::clone(&self.settings);
        let declaration = setting.declaration();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { write_setting(repo.as_ref(), declaration, &value).await },
            move |this, result, cx| this.finish_write(setting, value, result, cx),
            cx,
        );
    }

    fn finish_write(
        &mut self,
        setting: NotificationSetting,
        written: bool,
        result: Result<(), StorageError>,
        cx: &mut Context<Self>,
    ) {
        self.writing.retain(|pending| *pending != setting);
        match result {
            Ok(()) => {
                self.record_stored(setting, written, cx);
                let wanted = self.shown(setting);
                if wanted != written {
                    self.start_write(setting, wanted, cx);
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, key = setting.declaration().name(), "notification preference not saved");
                self.show(setting, self.stored_value(setting));
                cx.push_toast(
                    ToastKind::Error,
                    tr!("settings_notifications_persist_failed"),
                );
            }
        }
        cx.notify();
    }
}

impl Render for SettingsNotificationsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let rows = NotificationSetting::all().map(|setting| {
            let glyph_color = match setting {
                NotificationSetting::Policy(NotificationToggle::ActionFailureNotice) => {
                    palette.brand
                }
                NotificationSetting::Policy(NotificationToggle::ConnectionLossCue) => {
                    palette.warning
                }
                NotificationSetting::ScheduledBackupFailureNotice => palette.info,
            };
            setting_row(
                setting.label(),
                Some(setting.hint().into()),
                toggle(self.shown(setting), &palette).on_click(
                    setting.element_id(),
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.flip(setting, cx)),
                ),
                &palette,
                density,
            )
            .leading(setting.icon(), glyph_color)
            .into_any_element()
        });

        div()
            .flex()
            .flex_col()
            .child(
                SettingsPaneHeader::new(SettingsSection::Notifications)
                    .subtitle(tr!("settings_notifications_subtitle")),
            )
            .child(setting_rows(&palette).rows(rows))
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{Density, Presentation, ThemeId, Toasts};
    use forge_integration_lifecycle::spawn_notification_policy;
    use forge_integration_lifecycle::{ACTION_FAILURE_OS_NOTICE, CONNECTION_LOSS_SOUND};
    use forge_maintenance::SCHEDULED_BACKUP_FAILURE_OS_NOTICE;
    use forge_storage::Language;
    use forge_storage::test_support::MemorySettings;
    use gpui::{AppContext, Entity, TestAppContext};

    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{in_test_app, quiet_bus, runtime, test_backend};

    const STORED: NotificationPreferences = NotificationPreferences {
        action_failure_notice: false,
        connection_loss_cue: true,
    };

    fn policy(
        rt: &tokio::runtime::Runtime,
        initial: NotificationPreferences,
    ) -> NotificationPolicyHandle {
        let bus = quiet_bus(rt);
        rt.block_on(async {
            spawn_notification_policy(&bus, initial, &forge_net::TaskOwner::new())
        })
    }

    fn mount(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        settings: Arc<dyn SettingsRepo>,
        policy: NotificationPolicyHandle,
    ) -> Entity<SettingsNotificationsView> {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let handle = rt.handle().clone();
        cx.update(|cx| cx.new(|_| SettingsNotificationsView::new(settings, handle, policy)))
    }

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        crate::test_support::settle_runtime_work(cx, rt);
    }

    fn shown(
        view: &Entity<SettingsNotificationsView>,
        cx: &mut TestAppContext,
    ) -> NotificationPreferences {
        view.read_with(cx, |view, _| view.preferences)
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| (t.kind, t.message.to_string()))
                .collect()
        })
    }

    fn failing_settings() -> Arc<dyn SettingsRepo> {
        let repo = MemorySettings::new();
        repo.fail_writes(true);
        Arc::new(repo)
    }

    fn flipped(
        preferences: NotificationPreferences,
        setting: NotificationToggle,
    ) -> NotificationPreferences {
        let mut next = preferences;
        setting.write(&mut next, !setting.read(&preferences));
        next
    }

    fn persist_failed_toast() -> Vec<(ToastKind, String)> {
        vec![(
            ToastKind::Error,
            tr!("settings_notifications_persist_failed"),
        )]
    }

    struct FailedFlip {
        _rt: tokio::runtime::Runtime,
        view: Entity<SettingsNotificationsView>,
        policy: NotificationPolicyHandle,
    }

    fn failed_flip(cx: &mut TestAppContext, setting: NotificationToggle) -> FailedFlip {
        let rt = runtime();
        let policy = policy(&rt, STORED);
        let view = mount(cx, &rt, failing_settings(), policy.clone());

        view.update(cx, |view, cx| view.flip(setting, cx));
        settle(cx, &rt);
        FailedFlip {
            _rt: rt,
            view,
            policy,
        }
    }

    mod open {
        use super::*;

        #[rstest]
        #[case::default(NotificationPreferences::default())]
        #[case::stored(STORED)]
        #[case::inverted(NotificationPreferences {
            action_failure_notice: true,
            connection_loss_cue: false,
        })]
        fn shows_policy_preferences(#[case] initial: NotificationPreferences) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, _writes) = test_backend();

                let view = mount(cx, &rt, backend.settings_repo(), policy(&rt, initial));

                assert_eq!(shown(&view, cx), initial);
            });
        }
    }

    mod flip {
        use super::*;

        #[rstest]
        #[case::action_failure(
            NotificationToggle::ActionFailureNotice,
            ACTION_FAILURE_OS_NOTICE.name(),
            "true"
        )]
        #[case::connection_loss(
            NotificationToggle::ConnectionLossCue,
            CONNECTION_LOSS_SOUND.name(),
            "false"
        )]
        fn persists_key_once(
            #[case] setting: NotificationToggle,
            #[case] key: &'static str,
            #[case] value: &'static str,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, mut writes) = test_backend();
                let view = mount(cx, &rt, backend.settings_repo(), policy(&rt, STORED));

                view.update(cx, |view, cx| view.flip(setting, cx));
                settle(cx, &rt);

                assert_eq!(
                    (writes.try_recv().ok(), writes.try_recv().ok()),
                    (Some((key.to_owned(), value.to_owned())), None)
                );
            });
        }

        #[rstest]
        #[case::action_failure(NotificationToggle::ActionFailureNotice)]
        #[case::connection_loss(NotificationToggle::ConnectionLossCue)]
        fn pushes_new_preferences(#[case] setting: NotificationToggle) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, _writes) = test_backend();
                let policy = policy(&rt, STORED);
                let view = mount(cx, &rt, backend.settings_repo(), policy.clone());

                view.update(cx, |view, cx| view.flip(setting, cx));
                settle(cx, &rt);

                let expected = flipped(STORED, setting);
                assert_eq!(
                    (policy.preferences(), shown(&view, cx)),
                    (expected, expected)
                );
            });
        }

        #[gpui::test]
        fn shows_before_write_lands(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let policy = policy(&rt, STORED);
            let view = mount(cx, &rt, backend.settings_repo(), policy.clone());

            view.update(cx, |view, cx| {
                view.flip(NotificationToggle::ConnectionLossCue, cx)
            });

            assert_eq!(
                (shown(&view, cx), policy.preferences()),
                (
                    flipped(STORED, NotificationToggle::ConnectionLossCue),
                    STORED
                )
            );
        }
    }

    mod flip_failure {
        use super::*;

        #[rstest]
        #[case::action_failure(NotificationToggle::ActionFailureNotice)]
        #[case::connection_loss(NotificationToggle::ConnectionLossCue)]
        fn reverts_toggle(#[case] setting: NotificationToggle) {
            in_test_app(move |cx| {
                let flip = failed_flip(cx, setting);

                assert_eq!(shown(&flip.view, cx), STORED);
            });
        }

        #[rstest]
        #[case::action_failure(NotificationToggle::ActionFailureNotice)]
        #[case::connection_loss(NotificationToggle::ConnectionLossCue)]
        fn keeps_policy(#[case] setting: NotificationToggle) {
            in_test_app(move |cx| {
                let flip = failed_flip(cx, setting);

                assert_eq!(flip.policy.preferences(), STORED);
            });
        }

        #[rstest]
        #[case::action_failure(NotificationToggle::ActionFailureNotice)]
        #[case::connection_loss(NotificationToggle::ConnectionLossCue)]
        fn shows_error_toast(#[case] setting: NotificationToggle) {
            in_test_app(move |cx| {
                let _flip = failed_flip(cx, setting);

                assert_eq!(toasts(cx), persist_failed_toast());
            });
        }

        #[gpui::test]
        fn double_flip_keeps_stored_value(cx: &mut TestAppContext) {
            let rt = runtime();
            let policy = policy(&rt, STORED);
            let view = mount(cx, &rt, failing_settings(), policy.clone());
            let setting = NotificationToggle::ActionFailureNotice;

            view.update(cx, |view, cx| {
                view.flip(setting, cx);
                view.flip(setting, cx);
            });
            settle(cx, &rt);

            assert_eq!((shown(&view, cx), policy.preferences()), (STORED, STORED));
        }
    }

    fn mount_with_backup_notice(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        settings: Arc<dyn SettingsRepo>,
        enabled: bool,
    ) -> (Entity<SettingsNotificationsView>, NotificationPolicyHandle) {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
            cx.set_global(BackupFailureNoticePreference(enabled));
        });
        let policy = policy(rt, STORED);
        let handle = rt.handle().clone();
        let shared = policy.clone();
        let view = cx.update(|cx| {
            cx.new(|cx| {
                SettingsNotificationsView::new(settings, handle, shared)
                    .with_backup_failure_notice(cx)
            })
        });
        (view, policy)
    }

    fn backup_notice(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| BackupFailureNoticePreference::current(cx))
    }

    fn shown_backup_notice(
        view: &Entity<SettingsNotificationsView>,
        cx: &mut TestAppContext,
    ) -> bool {
        view.read_with(cx, |view, _| {
            view.shown(NotificationSetting::ScheduledBackupFailureNotice)
        })
    }

    fn flip_backup_notice(view: &Entity<SettingsNotificationsView>, cx: &mut TestAppContext) {
        view.update(cx, |view, cx| {
            view.flip(NotificationSetting::ScheduledBackupFailureNotice, cx)
        });
    }

    mod backup_failure_toggle {
        use super::*;

        #[rstest]
        #[case::enabled(true)]
        #[case::disabled(false)]
        fn opens_with_global(#[case] enabled: bool) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (backend, _writes) = test_backend();

                let (view, _policy) =
                    mount_with_backup_notice(cx, &rt, backend.settings_repo(), enabled);

                assert_eq!(shown_backup_notice(&view, cx), enabled);
            });
        }

        #[gpui::test]
        fn persists_key_once(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, backend.settings_repo(), true);

            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            assert_eq!(
                (writes.try_recv().ok(), writes.try_recv().ok()),
                (
                    Some((
                        SCHEDULED_BACKUP_FAILURE_OS_NOTICE.name().to_owned(),
                        "false".to_owned()
                    )),
                    None,
                )
            );
        }

        #[gpui::test]
        fn updates_only_global(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let (view, policy) = mount_with_backup_notice(cx, &rt, backend.settings_repo(), true);

            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            assert_eq!((backup_notice(cx), policy.preferences()), (false, STORED));
        }

        #[gpui::test]
        fn shows_before_write_lands(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, backend.settings_repo(), true);

            flip_backup_notice(&view, cx);

            assert!(!shown_backup_notice(&view, cx));
        }

        #[gpui::test]
        fn global_waits_for_write(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, _writes) = test_backend();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, backend.settings_repo(), true);

            flip_backup_notice(&view, cx);

            assert!(backup_notice(cx));
        }

        #[gpui::test]
        fn write_failure_reverts_toggle(cx: &mut TestAppContext) {
            let rt = runtime();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, failing_settings(), true);

            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            assert!(shown_backup_notice(&view, cx));
        }

        #[gpui::test]
        fn write_failure_keeps_global(cx: &mut TestAppContext) {
            let rt = runtime();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, failing_settings(), true);

            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            assert!(backup_notice(cx));
        }

        #[gpui::test]
        fn write_failure_shows_error_toast(cx: &mut TestAppContext) {
            let rt = runtime();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, failing_settings(), true);

            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            assert_eq!(toasts(cx), persist_failed_toast());
        }

        #[gpui::test]
        fn double_flip_settles_on_original(cx: &mut TestAppContext) {
            let rt = runtime();
            let (backend, mut writes) = test_backend();
            let (view, _policy) = mount_with_backup_notice(cx, &rt, backend.settings_repo(), true);

            flip_backup_notice(&view, cx);
            flip_backup_notice(&view, cx);
            settle(cx, &rt);

            let mut written = Vec::new();
            while let Ok((_, value)) = writes.try_recv() {
                written.push(value);
            }
            assert_eq!(
                (written, backup_notice(cx)),
                (vec!["false".to_owned(), "true".to_owned()], true)
            );
        }
    }
}
