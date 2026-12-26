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
