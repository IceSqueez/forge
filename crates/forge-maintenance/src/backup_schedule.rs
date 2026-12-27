mod model;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod rig;
mod rows;

use forge_components::design_rems;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{
    BORDER_THIN, DISABLED_OPACITY, Density, FONT_SM, FONT_XS, ForgePalette, Icon, InputEvent,
    KeyActivated, PushToast, Radius, SettingRow, Spacing, TextInput, ToastKind, checkbox,
    error_row_with_retry, fmt_bytes, ghost_button, ghost_button_with_icon, radius, setting_row,
    setting_rows, spacing, toggle, tr,
};
use forge_storage::settings::core_settings::{
    BACKUP_SCHEDULE_DESTINATION, BACKUP_SCHEDULE_ENABLED,
};
use forge_storage::{DataProvider, SettingsRepo, StorageError, write_setting};
use forge_transfer::{
    BackupCategory, ScheduleKey, ScheduleState, ScheduledBackupHandle, ScheduledBackupStatus,
    TransferExclusivity, backups_dir,
};
use gpui::{
    AnyView, ClickEvent, Context, Entity, Rems, SharedString, Subscription, Task, Window, div,
    prelude::*, px,
};

use crate::backup_passphrase_modal::{
    BackupPassphraseEvent, BackupPassphraseModal, PassphrasePurpose,
};
use crate::schedule_key_renewal::{ScheduleKeyRenewed, schedule_key_renewal};
use forge_ui_base::RepoFailure;
use forge_ui_base::{
    ErrorSink, Generation, Loadable, SLIDER_PERSIST_DEBOUNCE, SnapshotWriter, WriteOutcome,
};

pub(crate) use model::*;

const NUMBER_INPUT_W: Rems = design_rems(120.0);
const UNKNOWN_VALUE: &str = "-";

struct NumberField {
    number: ScheduleNumber,
    input: Entity<TextInput>,
    pending_save: Generation,
    value: u32,
    invalid: bool,
}

struct PassphrasePrompt {
    purpose: PassphrasePurpose,
    modal: Entity<BackupPassphraseModal>,
    _sub: Subscription,
}

pub struct BackupScheduleView {
    backend: Arc<dyn DataProvider>,
    rt_handle: tokio::runtime::Handle,
    service: ScheduledBackupHandle,
    exclusivity: TransferExclusivity,
    data_dir: PathBuf,
    settings: Loadable<ScheduleSettings>,
    writers: HashMap<&'static str, SnapshotWriter>,
    status: ScheduledBackupStatus,
    manual_run: Option<ManualRunWatch>,
    numbers: Vec<NumberField>,
    prompt: Option<PassphrasePrompt>,
    _subs: Vec<Subscription>,
    _status_bridge: Option<Task<()>>,
}

impl BackupScheduleView {
    pub fn new(
        backend: Arc<dyn DataProvider>,
        rt_handle: tokio::runtime::Handle,
        service: ScheduledBackupHandle,
        exclusivity: TransferExclusivity,
        data_dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = Vec::with_capacity(ScheduleNumber::ALL.len());
        let mut numbers = Vec::with_capacity(ScheduleNumber::ALL.len());
        for number in ScheduleNumber::ALL {
            let value = number.default_value();
            let input = cx.new(|cx| {
                TextInput::new(UNKNOWN_VALUE, cx)
                    .with_font_size(FONT_SM)
                    .read_only(true)
            });
            subs.push(
                cx.subscribe(&input, move |this, _input, event: &InputEvent, cx| {
                    if let InputEvent::Changed(text) | InputEvent::Submitted(text) = event {
                        this.commit_number(number, text.as_ref(), cx);
                    }
                }),
            );
            numbers.push(NumberField {
                number,
                input,
                pending_save: Generation::default(),
                value,
                invalid: false,
            });
        }
        if let Some(renewal) = schedule_key_renewal(cx) {
            subs.push(cx.subscribe(
                &renewal,
                |this, _renewal, renewed: &ScheduleKeyRenewed, cx| {
                    this.key_renewed(renewed.0.clone(), cx);
                },
            ));
        }
        let status = service.status().current();
        let mut view = Self {
            backend,
            rt_handle,
            service,
            exclusivity,
            data_dir,
            settings: Loadable::Loading,
            writers: HashMap::new(),
            status,
            manual_run: None,
            numbers,
            prompt: None,
            _subs: subs,
            _status_bridge: None,
        };
        view.load(cx);
        view.start_status_bridge(cx);
        view.service.storage_changed();
        view
    }

    fn settings_repo(&self) -> Arc<dyn SettingsRepo> {
        self.backend.settings_repo()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.settings = Loadable::Loading;
        self.lock_numbers(cx);
        forge_ui_base::run_async(
            &self.rt_handle,
            load_schedule(self.settings_repo()),
            |this, result, cx| match result {
                Ok(snapshot) => this.apply_snapshot(snapshot, cx),
                Err(error) => {
                    tracing::warn!(%error, "failed to load the backup schedule settings");
                    this.settings = Loadable::Failed(RepoFailure::operation(&error));
                    cx.notify();
                }
            },
            cx,
        );
        cx.notify();
    }

    fn lock_numbers(&mut self, cx: &mut Context<Self>) {
        for field in &self.numbers {
            field.pending_save.next();
            field
                .input
                .update(cx, |input, cx| input.set_read_only(true, cx));
        }
    }

    fn apply_snapshot(&mut self, snapshot: ScheduleSnapshot, cx: &mut Context<Self>) {
        self.settings = Loadable::Loaded(snapshot.settings);
        for (number, value) in snapshot.numbers {
            if let Some(field) = self.numbers.iter_mut().find(|f| f.number == number) {
                field.value = value;
                field.invalid = false;
                field.input.update(cx, |input, cx| {
                    input.set_content(value.to_string(), cx);
                    input.set_invalid(false, cx);
                    input.set_read_only(false, cx);
                });
            }
        }
        cx.notify();
    }

    fn start_status_bridge(&mut self, cx: &mut Context<Self>) {
        let mut status = self.service.status();
        self._status_bridge = Some(cx.spawn(async move |this, cx| {
            loop {
                let current = status.latest();
                if this
                    .update(cx, |this, cx| this.apply_status(current, cx))
                    .is_err()
                    || status.changed().await.is_none()
                {
                    break;
                }
            }
        }));
    }

    fn apply_status(&mut self, status: ScheduledBackupStatus, cx: &mut Context<Self>) {
        if let Some(watch) = self.manual_run.as_mut() {
            match watch.observe(&status) {
                ManualRunProgress::Pending => {}
                ManualRunProgress::Succeeded => {
                    self.manual_run = None;
                    cx.push_toast(ToastKind::Success, tr!("backup_schedule_run_done"));
                }
                ManualRunProgress::Ended => self.manual_run = None,
            }
        }
        self.status = status;
        cx.notify();
    }

    pub fn backs_up_unattended(&self) -> bool {
        self.settings
            .loaded()
            .is_some_and(|settings| settings.key.is_some() && settings.enabled)
            && self.status.state != ScheduleState::Suspended
    }

    pub fn is_running(&self) -> bool {
        self.status.state == ScheduleState::Running
    }

    pub fn transfer_held(&self) -> bool {
        self.exclusivity.is_held()
    }

    pub fn run_now(&mut self, cx: &mut Context<Self>) {
        self.manual_run = Some(ManualRunWatch::since(self.status.last_success_at));
        self.service.run_now();
        cx.notify();
    }

    pub fn prompt_view(&self) -> Option<AnyView> {
        self.prompt
            .as_ref()
            .map(|prompt| AnyView::from(prompt.modal.clone()))
    }

    fn persist<F>(&mut self, key: &'static str, write: F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), StorageError>> + Send + 'static,
    {
        let service = self.service.clone();
        let handle = self.rt_handle.clone();
        self.writers
            .entry(key)
            .or_insert_with(|| SnapshotWriter::new(&handle))
            .write(
                async move {
                    write.await?;
                    service.settings_changed();
                    Ok::<(), StorageError>(())
                },
                Self::persist_settled,
                cx,
            );
    }

    fn persist_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(error) = outcome {
            ErrorSink::Toast.report(
                tr!(
                    "backup_schedule_persist_failed_reason",
                    reason = error.text()
                ),
                cx,
            );
            self.load(cx);
        }
    }

    fn commit_number(&mut self, number: ScheduleNumber, text: &str, cx: &mut Context<Self>) {
        if !self.settings.is_loaded() {
            return;
        }
        let parsed = number.parse(text);
        let Some(field) = self.numbers.iter_mut().find(|f| f.number == number) else {
            return;
        };
        field.invalid = parsed.is_none();
        let invalid = field.invalid;
        field
            .input
            .update(cx, |input, cx| input.set_invalid(invalid, cx));
        if let Some(value) = parsed {
            field.value = value;
            let ticket = field.pending_save.next();
            forge_ui_base::run_async(
                &self.rt_handle,
                async move { tokio::time::sleep(SLIDER_PERSIST_DEBOUNCE).await },
                move |this, (), cx| this.save_number(number, ticket, cx),
                cx,
            );
        }
        cx.notify();
    }

    fn save_number(&mut self, number: ScheduleNumber, ticket: u64, cx: &mut Context<Self>) {
        if !self.settings.is_loaded() {
            return;
        }
        let Some(field) = self.numbers.iter().find(|f| f.number == number) else {
            return;
        };
        if !field.pending_save.is_current(ticket) || field.invalid {
            return;
        }
        let value = field.value;
        let repo = self.settings_repo();
        self.persist(
            number.storage_key(),
            async move { write_setting(repo.as_ref(), number.declaration(), &value).await },
            cx,
        );
    }

    fn toggle_enabled(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.loaded() else {
            return;
        };
        if settings.enabled {
            self.set_enabled(false, cx);
        } else if settings.key.is_some() {
            self.set_enabled(true, cx);
        } else {
            self.open_prompt(PassphrasePurpose::ScheduleSetup, cx);
        }
        cx.notify();
    }

    fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.loaded_mut() else {
            return;
        };
        settings.enabled = enabled;
        let repo = self.settings_repo();
        self.persist(
            BACKUP_SCHEDULE_ENABLED.name(),
            async move { write_setting(repo.as_ref(), &BACKUP_SCHEDULE_ENABLED, &enabled).await },
            cx,
        );
    }

    fn toggle_category(&mut self, category: BackupCategory, cx: &mut Context<Self>) {
        let Some(setting) = include_setting(category) else {
            return;
        };
        let Some(settings) = self.settings.loaded_mut() else {
            return;
        };
        let include = !settings.included.contains(&category);
        if include {
            settings.included.push(category);
        } else {
            settings.included.retain(|kept| *kept != category);
        }
        let repo = self.settings_repo();
        self.persist(
            setting.name(),
            async move { write_setting(repo.as_ref(), setting, &include).await },
            cx,
        );
        cx.notify();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        if !self.settings.is_loaded() {
            return;
        }
        forge_ui_base::run_async(
            &self.rt_handle,
            forge_ui_base::pick_folder(),
            |this, result, cx| this.folder_chosen(result, cx),
            cx,
        );
    }

    fn folder_chosen(&mut self, chosen: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = chosen {
            let Some(settings) = self.settings.loaded_mut() else {
                return;
            };
            let shown = path.to_string_lossy().into_owned();
            settings.destination = Some(shown.clone());
            let repo = self.settings_repo();
            self.persist(
                BACKUP_SCHEDULE_DESTINATION.name(),
                async move {
                    write_setting(repo.as_ref(), &BACKUP_SCHEDULE_DESTINATION, &Some(shown)).await
                },
                cx,
            );
        }
        cx.notify();
    }

    fn reset_folder(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.loaded_mut() else {
            return;
        };
        settings.destination = None;
        let repo = self.settings_repo();
        self.persist(
            BACKUP_SCHEDULE_DESTINATION.name(),
            async move { write_setting(repo.as_ref(), &BACKUP_SCHEDULE_DESTINATION, &None).await },
            cx,
        );
        cx.notify();
    }

    fn open_prompt(&mut self, purpose: PassphrasePurpose, cx: &mut Context<Self>) {
        if self.prompt.is_some() || !self.settings.is_loaded() {
            return;
        }
        let modal = cx.new(|cx| BackupPassphraseModal::with_purpose(purpose, cx));
        let sub = cx.subscribe(&modal, |this, _modal, event: &BackupPassphraseEvent, cx| {
            match event {
                BackupPassphraseEvent::Confirmed => this.prompt_confirmed(cx),
                BackupPassphraseEvent::Cancelled => this.prompt = None,
            }
            cx.notify();
        });
        self.prompt = Some(PassphrasePrompt {
            purpose,
            modal,
            _sub: sub,
        });
        cx.notify();
    }

    fn change_passphrase(&mut self, cx: &mut Context<Self>) {
        if self
            .settings
            .loaded()
            .is_some_and(|settings| settings.key.is_some())
        {
            self.open_prompt(PassphrasePurpose::ScheduleChange, cx);
        }
    }

    fn key_outdated(&self) -> bool {
        self.settings
            .loaded()
            .and_then(|settings| settings.key.as_ref())
            .is_some_and(ScheduleKey::is_outdated)
    }

    fn renew_key(&mut self, cx: &mut Context<Self>) {
        if !self.key_outdated() {
            return;
        }
        if let Some(renewal) = schedule_key_renewal(cx) {
            renewal.update(cx, |renewal, cx| renewal.open(cx));
        }
    }

    fn key_renewed(&mut self, key: ScheduleKey, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.loaded_mut() {
            settings.key = Some(key);
        }
        cx.notify();
    }

    fn prompt_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = &self.prompt else {
            return;
        };
        let purpose = prompt.purpose;
        let modal = prompt.modal.clone();
        let (replacement, current) = modal.update(cx, |modal, cx| {
            (modal.entered_passphrase(cx), modal.entered_current(cx))
        });
        let Some(replacement) = replacement else {
            return;
        };
        let Some(settings) = self.settings.loaded() else {
            return;
        };
        let wrapped_identity = settings
            .key
            .as_ref()
            .map(|key| key.wrapped_identity.clone());
        let work = match (purpose, current, wrapped_identity) {
            (PassphrasePurpose::ScheduleChange, Some(current), Some(wrapped)) => KeyWork::Change {
                wrapped,
                current,
                replacement,
            },
            (PassphrasePurpose::ScheduleSetup, _, _) => KeyWork::Create(replacement),
            _ => return,
        };
        modal.update(cx, |modal, cx| modal.set_working(true, cx));
        let repo = self.settings_repo();
        let service = self.service.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let enable = matches!(work, KeyWork::Create(_));
                let key = tokio::task::spawn_blocking(move || work.run())
                    .await
                    .map_err(|error| KeyFailure::Failed(error.into()))??;
                store_key(repo.as_ref(), &key, enable).await?;
                service.settings_changed();
                Ok::<ScheduleKey, KeyFailure>(key)
            },
            move |this, result, cx| this.key_finished(purpose, result, cx),
            cx,
        );
    }

    fn key_finished(
        &mut self,
        purpose: PassphrasePurpose,
        result: Result<ScheduleKey, KeyFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(key) => {
                if let Some(settings) = self.settings.loaded_mut() {
                    settings.key = Some(key);
                    if purpose == PassphrasePurpose::ScheduleSetup {
                        settings.enabled = true;
                    }
                }
                self.prompt = None;
                if let Some(renewal) = schedule_key_renewal(cx) {
                    renewal.update(cx, |renewal, cx| renewal.key_replaced(cx));
                }
                if purpose == PassphrasePurpose::ScheduleChange {
                    cx.push_toast(ToastKind::Success, tr!("backup_schedule_change_done"));
                }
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
                tracing::warn!(error = %message, "backup schedule key setup failed");
                self.prompt = None;
                cx.push_toast(
                    ToastKind::Error,
                    tr!("backup_schedule_key_failed", error = message.as_str()),
                );
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::test_support::in_test_app;
    use std::sync::Arc;

    use forge_components::{DateShape, Toasts, fmt_display, fmt_display_relative, tr};
    use forge_storage::settings::core_settings::{
        BACKUP_SCHEDULE_DESTINATION, BACKUP_SCHEDULE_ENABLED, BACKUP_SCHEDULE_INCLUDE_MEDIA,
        BACKUP_SCHEDULE_INCLUDE_VOICES, BACKUP_SCHEDULE_INTERVAL_MINUTES,
        BACKUP_SCHEDULE_KEEP_NEWEST, BACKUP_SCHEDULE_KEY,
    };
    use forge_storage::test_support::StoredSettingRow;
    use forge_storage::{
        DataProvider, Language, Setting, SettingCodec, SettingPortability, StorageError,
        load_setting_rows, read_stored_setting,
    };
    use forge_transfer::{
        BackupCategory, FailureCategory, FailureStreak, Passphrase, ScheduleKey, ScheduleState,
        ScheduledBackupHandle, ScheduledBackupParts, ScheduledBackupStatus, SystemBackupClock,
        TransferError, TransferExclusivity, change_schedule_passphrase, spawn_scheduled_backups,
    };
    use gpui::{AppContext as _, Entity, TestAppContext};
    use tempfile::TempDir;
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;

    pub(crate) use super::rig::{ScheduleRig, ScheduleSeed, just_now, key_for, unattended_seeds};
    use super::{
        BackupScheduleView, KeyFailure, KeyWork, OPTIONAL_CATEGORIES, ScheduleNumber,
        ScheduleSettings, ScheduleSnapshot, StatusLine, failure_reason, load_schedule,
        outdated_schedule_key,
    };
    use crate::backup_passphrase_modal::PassphrasePurpose;
    use crate::schedule_key_renewal::{
        ScheduleKeyRenewal, ScheduleKeyRenewed, install_schedule_key_renewal, schedule_key_renewal,
    };
    use crate::test_support::install_language;
    use crate::test_support::{install_presentation, settle_until};
    use crate::test_support::{pump, runtime};

    pub(crate) fn schedule_rig(cx: &mut TestAppContext, seeds: &[ScheduleSeed]) -> ScheduleRig {
        install_language(Language::En);
        super::rig::schedule_rig(cx, seeds)
    }

    const OLD_PASSPHRASE: &str = "the old schedule passphrase";
    const NEW_PASSPHRASE: &str = "a brand new schedule passphrase";

    const CLASSIC_KEY_JSON: &str = include_str!(
        "../../forge-transfer/tests/fixtures/classic_scheduled_backup/schedule_key.json"
    );
    pub(crate) const CLASSIC_PASSPHRASE: &str = "correct horse battery staple";
    const RENEW_BUTTON: &str = "backup-schedule-renew-key";
    const CHANGE_BUTTON: &str = "backup-schedule-change-passphrase";

    pub(crate) fn classic_key() -> ScheduleKey {
        ScheduleKey::decode(CLASSIC_KEY_JSON).unwrap()
    }

    impl ScheduleRig {
        pub(crate) fn stored<C: SettingCodec>(&self, setting: &Setting<C>) -> Option<C::Value> {
            self.rt
                .block_on(read_stored_setting(
                    self.world.provider().settings_repo().as_ref(),
                    setting,
                ))
                .unwrap()
        }

        fn stored_portability(&self, key: &str) -> Option<SettingPortability> {
            self.rt
                .block_on(load_setting_rows(
                    self.world.provider().settings_repo().as_ref(),
                ))
                .unwrap()
                .into_iter()
                .find(|row| row.key() == key)
                .map(|row| row.classes().portability)
        }

        pub(crate) fn stored_key(&self) -> Option<ScheduleKey> {
            self.stored(&BACKUP_SCHEDULE_KEY)
                .flatten()
                .map(|stored| ScheduleKey::decode(&stored).unwrap())
        }

        fn prompt_purpose(&self, cx: &mut TestAppContext) -> Option<PassphrasePurpose> {
            self.view
                .read_with(cx, |view, _| view.prompt.as_ref().map(|p| p.purpose))
        }

        pub(crate) fn install_renewal(
            &self,
            cx: &mut TestAppContext,
        ) -> Entity<ScheduleKeyRenewal> {
            let settings = self.world.provider().settings_repo();
            let handle = self.rt.handle().clone();
            let service = self._service.clone();
            cx.update(|cx| {
                install_schedule_key_renewal(settings, handle, service, cx);
                schedule_key_renewal(cx).unwrap()
            })
        }

        fn view_after_renewal_install(
            &self,
            cx: &mut TestAppContext,
        ) -> Entity<BackupScheduleView> {
            let provider = Arc::clone(self.world.provider());
            let handle = self.rt.handle().clone();
            let service = self._service.clone();
            let data_dir = self.world.data_dir();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    BackupScheduleView::new(
                        provider,
                        handle,
                        service,
                        TransferExclusivity::new(),
                        data_dir,
                        cx,
                    )
                })
            });
            settle_until(cx, &self.rt, |cx| {
                view.read_with(cx, |view, _| view.settings.loaded().is_some())
            });
            view
        }

        fn view_key(&self, cx: &mut TestAppContext) -> Option<ScheduleKey> {
            self.view.read_with(cx, |view, _| {
                view.settings
                    .loaded()
                    .and_then(|settings| settings.key.clone())
            })
        }

        fn view_enabled(&self, cx: &mut TestAppContext) -> bool {
            self.view.read_with(cx, |view, _| {
                view.settings
                    .loaded()
                    .is_some_and(|settings| settings.enabled)
            })
        }

        fn view_included(&self, cx: &mut TestAppContext) -> Vec<BackupCategory> {
            self.view.read_with(cx, |view, _| {
                view.settings.loaded().unwrap().included.clone()
            })
        }

        fn answer_prompt(
            &self,
            cx: &mut TestAppContext,
            current: Option<&str>,
            passphrase: &str,
            confirmation: &str,
        ) {
            let modal = self
                .view
                .read_with(cx, |view, _| view.prompt.as_ref().unwrap().modal.clone());
            modal.update(cx, |modal, cx| {
                modal.fill(current, passphrase, confirmation, cx);
                modal.submit(cx);
            });
        }

        fn settle_until_prompt_closes(&self, cx: &mut TestAppContext) {
            settle_until(cx, &self.rt, |cx| {
                self.view.read_with(cx, |view, _| view.prompt.is_none())
            });
        }
    }

    fn opens_with(wrapped: &str, passphrase: &str) -> Result<(), TransferError> {
        change_schedule_passphrase(
            wrapped,
            &Passphrase::new(passphrase.to_owned()),
            &Passphrase::new(NEW_PASSPHRASE.to_owned()),
        )
        .map(|_| ())
    }

    fn unmarked(text: String) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    #[derive(Clone, Copy, Debug)]
    enum Typed {
        Min,
        Max,
        PaddedMax,
        BelowMin,
        AboveMax,
        Word,
        Empty,
        Fraction,
        Negative,
    }

    impl Typed {
        fn text(self, number: ScheduleNumber) -> String {
            let (min, max) = (*number.range().start(), *number.range().end());
            match self {
                Self::Min => min.to_string(),
                Self::Max => max.to_string(),
                Self::PaddedMax => format!(" {max} "),
                Self::BelowMin => (min - 1).to_string(),
                Self::AboveMax => (max + 1).to_string(),
                Self::Word => "abc".to_owned(),
                Self::Empty => String::new(),
                Self::Fraction => "1.5".to_owned(),
                Self::Negative => "-1".to_owned(),
            }
        }
    }

    mod schedule_number {
        use rstest::rstest;

        use super::*;

        #[rstest]
        fn parses_bound(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
            #[values(Typed::Min, Typed::Max)] typed: Typed,
        ) {
            let expected = typed.text(number).parse::<u32>().ok();

            assert_eq!(number.parse(&typed.text(number)), expected);
        }

        #[rstest]
        fn parses_padded_max(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
        ) {
            assert_eq!(
                number.parse(&Typed::PaddedMax.text(number)),
                Some(*number.range().end())
            );
        }

        #[rstest]
        fn rejects(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
            #[values(
                Typed::AboveMax,
                Typed::Word,
                Typed::Empty,
                Typed::Fraction,
                Typed::Negative
            )]
            typed: Typed,
        ) {
            assert_eq!(number.parse(&typed.text(number)), None);
        }

        #[rstest]
        fn rejects_below_minimum(
            #[values(ScheduleNumber::Interval, ScheduleNumber::KeepNewest)] number: ScheduleNumber,
        ) {
            assert_eq!(number.parse(&Typed::BelowMin.text(number)), None);
        }

        #[rstest]
        fn hint_carries_bounds(
            #[values(Language::En, Language::Uk)] lang: Language,
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
        ) {
            install_language(lang);
            let (min, max) = (*number.range().start(), *number.range().end());

            let hint = unmarked(number.hint());

            assert!(
                hint.contains(&min.to_string()) && hint.contains(&max.to_string()),
                "{hint}"
            );
        }

        #[rstest]
        fn range_error_carries_bounds(
            #[values(Language::En, Language::Uk)] lang: Language,
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
        ) {
            install_language(lang);
            let (min, max) = (*number.range().start(), *number.range().end());

            let error = unmarked(number.range_error());

            assert!(
                error.contains(&min.to_string()) && error.contains(&max.to_string()),
                "{error}"
            );
        }
    }

    mod stored_number {
        use rstest::rstest;

        use super::*;

        fn loaded(number: ScheduleNumber, stored: Option<String>) -> u32 {
            let rt = runtime();
            let (backend, _writes) = crate::test_support::test_backend();
            if let Some(raw) = &stored {
                backend.seed_raw(number.declaration(), raw);
            }
            rt.block_on(read_stored_setting(
                backend.settings_repo().as_ref(),
                number.declaration(),
            ))
            .unwrap()
            .unwrap_or_else(|| number.default_value())
        }

        #[rstest]
        fn reads_default_when_absent(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
        ) {
            assert_eq!(loaded(number, None), number.default_value());
        }

        #[rstest]
        fn clamps_above_max_to_max(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
        ) {
            let stored = Typed::AboveMax.text(number);

            assert_eq!(loaded(number, Some(stored)), *number.range().end());
        }

        #[rstest]
        fn clamps_below_min_to_min(
            #[values(ScheduleNumber::Interval, ScheduleNumber::KeepNewest)] number: ScheduleNumber,
        ) {
            let stored = Typed::BelowMin.text(number);

            assert_eq!(loaded(number, Some(stored)), *number.range().start());
        }
    }

    mod load_schedule {
        use super::*;

        #[test]
        fn fails_on_blank_number() {
            let rt = runtime();
            let (backend, _writes) = crate::test_support::test_backend();
            backend.seed_raw(&BACKUP_SCHEDULE_INTERVAL_MINUTES, "");

            let loaded = rt.block_on(load_schedule(backend.settings_repo()));

            assert!(matches!(
                loaded,
                Err(StorageError::UndecodableSetting { ref key })
                    if key == BACKUP_SCHEDULE_INTERVAL_MINUTES.name()
            ));
        }
    }

    fn fixed_instant() -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + time::Duration::days(1)
    }

    fn disk_full_streak() -> FailureStreak {
        FailureStreak {
            category: FailureCategory::DiskFull,
            since: fixed_instant(),
            attempts: 2,
        }
    }

    mod status_line {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::disabled_shows_off(
            ScheduleState::Disabled,
            Some(disk_full_streak()),
            StatusLine::Off { last_success_at: Some(fixed_instant()) }
        )]
        #[case::suspended_shows_paused(
            ScheduleState::Suspended,
            Some(disk_full_streak()),
            StatusLine::Paused
        )]
        #[case::running_shows_running(
            ScheduleState::Running,
            Some(disk_full_streak()),
            StatusLine::Running
        )]
        #[case::idle_streak_shows_failing(
            ScheduleState::Idle,
            Some(disk_full_streak()),
            StatusLine::Failing {
                category: FailureCategory::DiskFull,
                since: fixed_instant(),
                attempts: 2,
            }
        )]
        #[case::idle_shows_scheduled(
            ScheduleState::Idle,
            None,
            StatusLine::Scheduled {
                last_success_at: Some(fixed_instant()),
                next_due: Some(fixed_instant()),
            }
        )]
        fn of_status(
            #[case] state: ScheduleState,
            #[case] failure: Option<FailureStreak>,
            #[case] expected: StatusLine,
        ) {
            let status = ScheduledBackupStatus {
                state,
                last_success_at: Some(fixed_instant()),
                failure,
                next_due: Some(fixed_instant()),
                prune_failures: 0,
                storage_used: None,
            };

            assert_eq!(StatusLine::of(&status), expected);
        }
    }

    mod status_text {
        use rstest::rstest;

        use super::*;

        fn last() -> OffsetDateTime {
            OffsetDateTime::now_utc() - time::Duration::hours(2)
        }

        fn next() -> OffsetDateTime {
            OffsetDateTime::now_utc() + time::Duration::hours(1)
        }

        fn failing(since: OffsetDateTime, attempts: u32) -> String {
            unmarked(
                StatusLine::Failing {
                    category: FailureCategory::DiskFull,
                    since,
                    attempts,
                }
                .text(),
            )
        }

        #[rstest]
        fn off_shows_never(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);

            let text = unmarked(
                StatusLine::Off {
                    last_success_at: None,
                }
                .text(),
            );

            assert!(
                text.contains(&unmarked(tr!("fmt_relative_never"))),
                "{text}"
            );
        }

        #[rstest]
        fn scheduled_shows_relative_last_success(
            #[values(Language::En, Language::Uk)] lang: Language,
        ) {
            install_language(lang);
            let last = last();

            let text = unmarked(
                StatusLine::Scheduled {
                    last_success_at: Some(last),
                    next_due: Some(next()),
                }
                .text(),
            );

            assert!(
                text.contains(&unmarked(fmt_display_relative(Some(last)))),
                "{text}"
            );
        }

        #[rstest]
        fn scheduled_shows_next_due(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);
            let next = next();

            let text = unmarked(
                StatusLine::Scheduled {
                    last_success_at: Some(last()),
                    next_due: Some(next),
                }
                .text(),
            );

            assert!(
                text.contains(&fmt_display(DateShape::DateTime, next)),
                "{text}"
            );
        }

        #[rstest]
        fn scheduled_without_next_due_shows_last_success_only(
            #[values(Language::En, Language::Uk)] lang: Language,
        ) {
            install_language(lang);
            let (last, next) = (last(), next());

            let text = unmarked(
                StatusLine::Scheduled {
                    last_success_at: Some(last),
                    next_due: None,
                }
                .text(),
            );

            assert!(
                text.contains(&unmarked(fmt_display_relative(Some(last))))
                    && !text.contains(&fmt_display(DateShape::DateTime, next)),
                "{text}"
            );
        }

        #[rstest]
        fn failing_shows_since_time(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);
            let since = last();

            let text = failing(since, 1);

            assert!(
                text.contains(&fmt_display(DateShape::DateTime, since)),
                "{text}"
            );
        }

        #[rstest]
        fn failing_shows_reason(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);

            let text = failing(last(), 1);

            assert!(
                text.contains(&failure_reason(FailureCategory::DiskFull)),
                "{text}"
            );
        }

        #[rstest]
        fn failing_shows_repeated_attempt_count(
            #[values(Language::En, Language::Uk)] lang: Language,
        ) {
            install_language(lang);
            let since = last();

            let (once, thrice) = (failing(since, 1), failing(since, 3));

            assert!(thrice.contains('3') && thrice != once, "{thrice}");
        }
    }

    mod failure_reason {
        use rstest::rstest;

        use super::*;

        const CATEGORIES: [FailureCategory; 10] = [
            FailureCategory::DestinationMissing,
            FailureCategory::DestinationNotWritable,
            FailureCategory::DiskFull,
            FailureCategory::DestinationInsideBackupScope,
            FailureCategory::KeyMissing,
            FailureCategory::KeyUnreadable,
            FailureCategory::KeyOutdated,
            FailureCategory::SnapshotFailed,
            FailureCategory::StateNotSaved,
            FailureCategory::Interrupted,
        ];

        #[rstest]
        fn distinct_per_category(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);

            let reasons: std::collections::BTreeSet<String> =
                CATEGORIES.iter().map(|c| failure_reason(*c)).collect();

            assert_eq!(reasons.len(), CATEGORIES.len(), "{reasons:?}");
        }

        #[rstest]
        fn translated_for_every_category(#[values(Language::En, Language::Uk)] lang: Language) {
            install_language(lang);

            let untranslated: Vec<String> = CATEGORIES
                .iter()
                .map(|c| failure_reason(*c))
                .filter(|r| r.starts_with("backup_schedule_"))
                .collect();

            assert_eq!(untranslated, Vec::<String>::new());
        }
    }

    fn unattended(has_key: bool, enabled: bool, state: ScheduleState) -> bool {
        let slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let seen = std::rc::Rc::clone(&slot);
        in_test_app(move |cx| {
            let rig = schedule_rig(cx, &[]);
            let key = ScheduleKey {
                recipient: "recipient".to_owned(),
                wrapped_identity: "wrapped".to_owned(),
            };
            let unattended = rig.view.update(cx, |view, cx| {
                view.apply_snapshot(
                    ScheduleSnapshot {
                        settings: ScheduleSettings {
                            enabled,
                            key: has_key.then_some(key),
                            included: OPTIONAL_CATEGORIES.to_vec(),
                            destination: None,
                        },
                        numbers: Vec::new(),
                    },
                    cx,
                );
                let mut status = view.status.clone();
                status.state = state;
                view.apply_status(status, cx);
                view.backs_up_unattended()
            });
            seen.set(Some(unattended));
        });
        slot.get().expect("test app ran")
    }

    mod backs_up_unattended {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::idle(ScheduleState::Idle)]
        #[case::running(ScheduleState::Running)]
        fn allowed_when_keyed_schedule_enabled(#[case] state: ScheduleState) {
            assert!(unattended(true, true, state));
        }

        #[rstest]
        #[case::suspended_for_pending_restore(true, true, ScheduleState::Suspended)]
        #[case::without_key(false, true, ScheduleState::Idle)]
        #[case::disabled(true, false, ScheduleState::Disabled)]
        fn refused(#[case] has_key: bool, #[case] enabled: bool, #[case] state: ScheduleState) {
            assert!(!unattended(has_key, enabled, state));
        }
    }

    fn setup_confirmed(cx: &mut TestAppContext) -> ScheduleRig {
        let rig = schedule_rig(cx, &[]);
        rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
        cx.run_until_parked();
        rig.answer_prompt(cx, None, NEW_PASSPHRASE, NEW_PASSPHRASE);
        rig.settle_until_prompt_closes(cx);
        rig
    }

    mod enable {
        use super::*;

        #[gpui::test]
        fn asks_setup_passphrase_without_key(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[]);

            rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
            cx.run_until_parked();

            assert_eq!(
                rig.prompt_purpose(cx),
                Some(PassphrasePurpose::ScheduleSetup)
            );
        }

        #[gpui::test]
        fn stays_off_until_key_set(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[]);

            rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
            cx.run_until_parked();

            let enabled = rig.view_enabled(cx);
            assert_eq!(
                (enabled, rig.stored(&BACKUP_SCHEDULE_ENABLED)),
                (false, None)
            );
        }

        #[gpui::test]
        fn skips_prompt_with_stored_key(cx: &mut TestAppContext) {
            let key = key_for(OLD_PASSPHRASE);
            let mut seeds = unattended_seeds(&key);
            seeds[0] = ScheduleSeed::Enabled(false);
            let rig = schedule_rig(cx, &seeds);

            rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
            settle_until(cx, &rig.rt, |_| {
                rig.stored(&BACKUP_SCHEDULE_ENABLED) == Some(true)
            });

            assert_eq!(rig.prompt_purpose(cx), None);
        }

        #[gpui::test]
        fn asks_setup_passphrase_for_unreadable_key(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[ScheduleSeed::Key("{\"recipient\":".to_owned())]);

            rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
            cx.run_until_parked();

            assert_eq!(
                rig.prompt_purpose(cx),
                Some(PassphrasePurpose::ScheduleSetup)
            );
        }
    }

    mod setup {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::short(
            "s".repeat(forge_transfer::MIN_PASSPHRASE_CHARS - 1),
            "s".repeat(forge_transfer::MIN_PASSPHRASE_CHARS - 1)
        )]
        #[case::mismatched(NEW_PASSPHRASE.to_owned(), OLD_PASSPHRASE.to_owned())]
        fn stores_no_key_when_passphrase_invalid(
            #[case] passphrase: String,
            #[case] confirmation: String,
        ) {
            in_test_app(move |cx| {
                let rig = schedule_rig(cx, &[]);
                rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
                cx.run_until_parked();

                rig.answer_prompt(cx, None, &passphrase, &confirmation);
                pump(&rig.rt);
                cx.run_until_parked();

                assert_eq!(
                    (rig.prompt_purpose(cx), rig.view_key(cx), rig.stored_key()),
                    (Some(PassphrasePurpose::ScheduleSetup), None, None)
                );
            });
        }

        #[gpui::test]
        fn stores_key(cx: &mut TestAppContext) {
            let rig = setup_confirmed(cx);

            let key = rig.view_key(cx).expect("a schedule key");

            assert_eq!(rig.stored_key(), Some(key));
        }

        #[gpui::test]
        fn stores_key_machine_local(cx: &mut TestAppContext) {
            let rig = setup_confirmed(cx);

            assert_eq!(
                rig.stored_portability(BACKUP_SCHEDULE_KEY.name()),
                Some(SettingPortability::MachineLocal)
            );
        }

        #[gpui::test]
        fn turns_schedule_on(cx: &mut TestAppContext) {
            let rig = setup_confirmed(cx);

            let enabled = rig.view_enabled(cx);
            assert_eq!(
                (enabled, rig.stored(&BACKUP_SCHEDULE_ENABLED)),
                (true, Some(true))
            );
        }

        #[gpui::test]
        fn wraps_key_with_entered_passphrase(cx: &mut TestAppContext) {
            let rig = setup_confirmed(cx);

            let wrapped = rig
                .stored_key()
                .expect("a stored schedule key")
                .wrapped_identity;

            assert!(opens_with(&wrapped, NEW_PASSPHRASE).is_ok());
        }
    }

    mod disable {
        use super::*;

        #[gpui::test]
        fn keeps_key(cx: &mut TestAppContext) {
            let key = key_for(OLD_PASSPHRASE);
            let rig = schedule_rig(cx, &unattended_seeds(&key));

            rig.view.update(cx, |view, cx| view.toggle_enabled(cx));
            settle_until(cx, &rig.rt, |_| {
                rig.stored(&BACKUP_SCHEDULE_ENABLED) == Some(false)
            });

            assert_eq!(
                (rig.view_key(cx), rig.stored_key()),
                (Some(key.clone()), Some(key))
            );
        }
    }

    mod change {
        use super::*;

        fn answered_wrong(cx: &mut TestAppContext) -> (ScheduleRig, ScheduleKey) {
            let key = key_for(OLD_PASSPHRASE);
            let rig = schedule_rig(cx, &unattended_seeds(&key));
            rig.view.update(cx, |view, cx| view.change_passphrase(cx));
            cx.run_until_parked();
            rig.answer_prompt(
                cx,
                Some("not the old passphrase"),
                NEW_PASSPHRASE,
                NEW_PASSPHRASE,
            );
            settle_until(cx, &rig.rt, |cx| {
                rig.view.read_with(cx, |view, cx| {
                    view.prompt
                        .as_ref()
                        .is_some_and(|p| p.modal.read(cx).shown_current_error().is_some())
                })
            });
            (rig, key)
        }

        fn changed(cx: &mut TestAppContext) -> (ScheduleRig, ScheduleKey) {
            let key = key_for(OLD_PASSPHRASE);
            let rig = schedule_rig(cx, &unattended_seeds(&key));
            rig.view.update(cx, |view, cx| view.change_passphrase(cx));
            cx.run_until_parked();
            rig.answer_prompt(cx, Some(OLD_PASSPHRASE), NEW_PASSPHRASE, NEW_PASSPHRASE);
            rig.settle_until_prompt_closes(cx);
            (rig, key)
        }

        #[gpui::test]
        fn rejects_wrong_current_inline(cx: &mut TestAppContext) {
            let (rig, _key) = answered_wrong(cx);

            assert_eq!(
                rig.prompt_purpose(cx),
                Some(PassphrasePurpose::ScheduleChange)
            );
        }

        #[gpui::test]
        fn keeps_old_key_on_wrong_current(cx: &mut TestAppContext) {
            let (rig, key) = answered_wrong(cx);

            assert_eq!(
                rig.stored_key().map(|stored| stored.recipient),
                Some(key.recipient)
            );
        }

        #[gpui::test]
        fn replaces_stored_key(cx: &mut TestAppContext) {
            let (rig, old) = changed(cx);

            let recipient = rig.stored_key().unwrap().recipient;

            assert_eq!(
                (
                    recipient != old.recipient,
                    rig.view_key(cx).map(|k| k.recipient)
                ),
                (true, Some(recipient))
            );
        }

        #[gpui::test]
        fn wraps_key_with_new_passphrase(cx: &mut TestAppContext) {
            let (rig, _old) = changed(cx);

            let wrapped = rig.stored_key().unwrap().wrapped_identity;

            assert!(opens_with(&wrapped, NEW_PASSPHRASE).is_ok());
        }

        #[gpui::test]
        fn clears_renewal_notice_when_outdated(cx: &mut TestAppContext) {
            let (rig, renewal, view) = classic_view_with_renewal(cx);
            renewal.update(cx, |renewal, cx| {
                renewal.outdated_key_found(Some(classic_key()), cx)
            });
            let noticed = warn_toasts(cx);
            view.update(cx, |view, cx| view.change_passphrase(cx));
            cx.run_until_parked();
            let modal = view.read_with(cx, |view, _| view.prompt.as_ref().unwrap().modal.clone());
            modal.update(cx, |modal, cx| {
                modal.fill(Some(CLASSIC_PASSPHRASE), NEW_PASSPHRASE, NEW_PASSPHRASE, cx);
                modal.submit(cx);
            });
            settle_until(cx, &rig.rt, |cx| {
                view.read_with(cx, |view, _| view.prompt.is_none())
            });

            assert_eq!((noticed, warn_toasts(cx)), (1, 0));
        }
    }

    const MIN_INTERVAL: u32 = forge_storage::settings::MIN_BACKUP_SCHEDULE_INTERVAL_MINUTES;

    #[derive(Clone, Copy, Debug)]
    enum Bound {
        Min,
        Max,
    }

    impl Bound {
        fn of(self, number: ScheduleNumber) -> u32 {
            match self {
                Self::Min => *number.range().start(),
                Self::Max => *number.range().end(),
            }
        }
    }

    mod commit_number {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::below_min((MIN_INTERVAL - 1).to_string())]
        #[case::text("abc".to_owned())]
        #[case::empty(String::new())]
        fn marks_invalid_without_saving(#[case] typed: String) {
            in_test_app(move |cx| {
                let rig = schedule_rig(cx, &[]);
                let _runtime = rig.rt.enter();

                let flagged = rig.view.update(cx, |view, cx| {
                    view.commit_number(ScheduleNumber::Interval, &typed, cx);
                    let field = view
                        .numbers
                        .iter()
                        .find(|f| f.number == ScheduleNumber::Interval)
                        .unwrap();
                    let flagged = (field.invalid, field.value);
                    view.commit_number(ScheduleNumber::KeepNewest, "30", cx);
                    flagged
                });
                settle_until(cx, &rig.rt, |_| {
                    rig.stored(&BACKUP_SCHEDULE_KEEP_NEWEST) == Some(30)
                });

                assert_eq!(
                    (flagged, rig.stored(&BACKUP_SCHEDULE_INTERVAL_MINUTES)),
                    ((true, ScheduleNumber::Interval.default_value()), None)
                );
            });
        }

        #[rstest]
        fn saves_bound(
            #[values(
                ScheduleNumber::Interval,
                ScheduleNumber::KeepNewest,
                ScheduleNumber::KeepDailyDays
            )]
            number: ScheduleNumber,
            #[values(Bound::Min, Bound::Max)] bound: Bound,
        ) {
            in_test_app(move |cx| {
                let rig = schedule_rig(cx, &[]);
                let _runtime = rig.rt.enter();
                let value = bound.of(number);

                let invalid = rig.view.update(cx, |view, cx| {
                    view.commit_number(number, &value.to_string(), cx);
                    view.numbers
                        .iter()
                        .find(|f| f.number == number)
                        .unwrap()
                        .invalid
                });
                settle_until(cx, &rig.rt, |_| {
                    rig.stored(number.declaration()) == Some(value)
                });

                assert!(!invalid);
            });
        }

        #[gpui::test]
        fn interval_moves_next_due(cx: &mut TestAppContext) {
            let key = key_for(OLD_PASSPHRASE);
            let seeds = unattended_seeds(&key);
            let stored_last = seeds
                .iter()
                .find_map(|seed| match seed {
                    ScheduleSeed::LastSuccessAt(at) => Some(at.as_str()),
                    _ => None,
                })
                .unwrap();
            let last = OffsetDateTime::parse(stored_last, &Rfc3339).unwrap();
            let moved = Some(last + time::Duration::minutes(30));
            let rig = schedule_rig(cx, &seeds);
            let _runtime = rig.rt.enter();

            rig.view.update(cx, |view, cx| {
                view.commit_number(ScheduleNumber::Interval, "30", cx)
            });
            settle_until(cx, &rig.rt, |cx| {
                rig.view
                    .read_with(cx, |view, _| view.status.next_due == moved)
            });

            assert_eq!(
                rig.view.read_with(cx, |view, _| view.status.next_due),
                moved
            );
        }
    }

    mod category {
        use super::*;

        #[gpui::test]
        fn unchecked_stays_out_after_reload(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[]);

            rig.view.update(cx, |view, cx| {
                view.toggle_category(BackupCategory::Media, cx)
            });
            settle_until(cx, &rig.rt, |_| {
                rig.stored(&BACKUP_SCHEDULE_INCLUDE_MEDIA) == Some(false)
            });
            let reloaded = rig
                .rt
                .block_on(load_schedule(rig.world.provider().settings_repo()))
                .unwrap()
                .settings
                .included;

            assert_eq!(
                reloaded,
                vec![
                    BackupCategory::Voices,
                    BackupCategory::Overlays,
                    BackupCategory::Assets
                ]
            );
        }

        #[gpui::test]
        fn rechecked_is_included(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[]);

            rig.view.update(cx, |view, cx| {
                view.toggle_category(BackupCategory::Voices, cx);
                view.toggle_category(BackupCategory::Voices, cx);
            });
            settle_until(cx, &rig.rt, |_| {
                rig.stored(&BACKUP_SCHEDULE_INCLUDE_VOICES) == Some(true)
            });

            let included = rig.view_included(cx);
            assert!(included.contains(&BackupCategory::Voices));
        }

        #[gpui::test]
        fn database_stays_checked(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &[]);

            rig.view.update(cx, |view, cx| {
                view.toggle_category(BackupCategory::Database, cx)
            });
            cx.run_until_parked();

            let included = rig.view_included(cx);
            assert_eq!(included, OPTIONAL_CATEGORIES.to_vec());
        }
    }

    fn measured(destination_outside_data_dir: u64) -> forge_transfer::StorageUsed {
        forge_transfer::StorageUsed {
            database: 1,
            media: 2,
            voices: 3,
            overlays: 4,
            assets: 5,
            logs: 6,
            backups: 7,
            destination_outside_data_dir,
        }
    }

    fn destination_part(outside: u64) -> Option<(super::StoragePart, u64)> {
        super::storage_parts(&measured(outside))
            .into_iter()
            .find(|(part, _)| *part == super::StoragePart::Destination)
    }

    mod storage_parts {
        use rstest::rstest;

        use super::*;

        #[test]
        fn lists_parts_in_order() {
            let parts = super::super::storage_parts(&measured(0));

            assert_eq!(
                parts,
                vec![
                    (super::super::StoragePart::Database, 1),
                    (super::super::StoragePart::Media, 2),
                    (super::super::StoragePart::Voices, 3),
                    (super::super::StoragePart::Overlays, 4),
                    (super::super::StoragePart::Assets, 5),
                    (super::super::StoragePart::Logs, 6),
                    (super::super::StoragePart::Backups, 7),
                ]
            );
        }

        #[test]
        fn hides_empty_destination() {
            assert_eq!(destination_part(0), None);
        }

        #[rstest]
        #[case::one_byte(1)]
        #[case::max(u64::MAX)]
        fn shows_destination_holding_bytes(#[case] outside: u64) {
            assert_eq!(
                destination_part(outside),
                Some((super::super::StoragePart::Destination, outside))
            );
        }

        #[test]
        fn lists_every_part_at_zero_when_empty() {
            let parts = super::super::storage_parts(&forge_transfer::StorageUsed::default());

            assert_eq!(
                (parts.len(), parts.iter().all(|(_, bytes)| *bytes == 0)),
                (7, true)
            );
        }
    }

    mod manual_run_watch {
        use rstest::rstest;

        use super::super::{ManualRunProgress as Progress, ManualRunWatch};
        use super::*;

        fn status_at(
            state: ScheduleState,
            last_success_at: Option<OffsetDateTime>,
        ) -> ScheduledBackupStatus {
            ScheduledBackupStatus {
                state,
                last_success_at,
                failure: None,
                next_due: None,
                prune_failures: 0,
                storage_used: None,
            }
        }

        fn clicked() -> Option<OffsetDateTime> {
            Some(fixed_instant())
        }

        fn later() -> Option<OffsetDateTime> {
            Some(fixed_instant() + time::Duration::seconds(1))
        }

        fn earlier() -> Option<OffsetDateTime> {
            Some(fixed_instant() - time::Duration::seconds(1))
        }

        #[rstest]
        #[case::first_backup_succeeds(
            None,
            vec![(ScheduleState::Running, None), (ScheduleState::Idle, later())],
            vec![Progress::Pending, Progress::Succeeded]
        )]
        #[case::failed_run_ends(
            clicked(),
            vec![(ScheduleState::Running, clicked()), (ScheduleState::Idle, clicked())],
            vec![Progress::Pending, Progress::Ended]
        )]
        #[case::unstarted_run_stays_pending(
            clicked(),
            vec![(ScheduleState::Idle, clicked()), (ScheduleState::Idle, clicked())],
            vec![Progress::Pending, Progress::Pending]
        )]
        #[case::success_before_running_seen(
            clicked(),
            vec![(ScheduleState::Idle, later())],
            vec![Progress::Succeeded]
        )]
        #[case::older_stamp_ends(
            clicked(),
            vec![(ScheduleState::Running, clicked()), (ScheduleState::Idle, earlier())],
            vec![Progress::Pending, Progress::Ended]
        )]
        #[case::suspended_run_ends(
            clicked(),
            vec![(ScheduleState::Running, clicked()), (ScheduleState::Suspended, clicked())],
            vec![Progress::Pending, Progress::Ended]
        )]
        fn reports_progress(
            #[case] baseline: Option<OffsetDateTime>,
            #[case] steps: Vec<(ScheduleState, Option<OffsetDateTime>)>,
            #[case] expected: Vec<Progress>,
        ) {
            let mut watch = ManualRunWatch::since(baseline);

            let observed: Vec<Progress> = steps
                .into_iter()
                .map(|(state, last)| watch.observe(&status_at(state, last)))
                .collect();

            assert_eq!(observed, expected);
        }
    }

    fn success_toasts(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == forge_components::ToastKind::Success)
                .map(|toast| unmarked(toast.message.to_string()))
                .collect()
        })
    }

    mod run_now {
        use super::*;

        #[gpui::test]
        fn toasts_when_backup_saved(cx: &mut TestAppContext) {
            let rig = schedule_rig(cx, &unattended_seeds(&key_for(OLD_PASSPHRASE)));
            settle_until(cx, &rig.rt, |cx| {
                rig.view
                    .read_with(cx, |view, _| view.status.last_success_at.is_some())
            });

            rig.view.update(cx, |view, cx| view.run_now(cx));
            settle_until(cx, &rig.rt, |cx| !success_toasts(cx).is_empty());

            assert_eq!(
                (success_toasts(cx), rig.scheduled_bundles().len()),
                (vec![tr!("backup_schedule_run_done")], 1)
            );
        }
    }

    mod automatic_run {
        use super::*;

        #[gpui::test]
        fn shows_no_success_toast(cx: &mut TestAppContext) {
            let overdue = just_now() - time::Duration::days(2);
            let mut seeds = unattended_seeds(&key_for(OLD_PASSPHRASE));
            seeds[2] = ScheduleSeed::LastSuccessAt(overdue.format(&Rfc3339).unwrap());
            let rig = schedule_rig(cx, &seeds);

            settle_until(cx, &rig.rt, |cx| {
                rig.view.read_with(cx, |view, _| {
                    view.status.last_success_at > Some(overdue) && !view.is_running()
                })
            });

            assert_eq!(
                (success_toasts(cx), rig.scheduled_bundles().len()),
                (Vec::<String>::new(), 1)
            );
        }
    }

    const STORED_DESTINATION: &str = "/stored/backups";
    const STORED_INTERVAL: &str = "120";
    const CHOSEN_DESTINATION: &str = "/chosen/backups";

    struct FakeSchedule {
        rt: tokio::runtime::Runtime,
        backend: Arc<crate::test_support::TestBackend>,
        writes: std::cell::RefCell<
            tokio::sync::mpsc::UnboundedReceiver<crate::test_support::SettingWrite>,
        >,
        service: ScheduledBackupHandle,
        _service_rt: tokio::runtime::Runtime,
        data_dir: TempDir,
    }

    impl FakeSchedule {
        fn new(cx: &mut TestAppContext, key: &ScheduleKey) -> Self {
            install_language(Language::En);
            install_presentation(cx);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = crate::test_support::paused_runtime();
            let service_rt = runtime();
            let (backend, writes) = crate::test_support::test_backend();
            backend.seed(&BACKUP_SCHEDULE_ENABLED, &true);
            backend.seed(&BACKUP_SCHEDULE_KEY, &Some(key.encode().unwrap()));
            backend.seed_raw(&BACKUP_SCHEDULE_INTERVAL_MINUTES, STORED_INTERVAL);
            backend.seed(&BACKUP_SCHEDULE_INCLUDE_MEDIA, &false);
            backend.seed(
                &BACKUP_SCHEDULE_DESTINATION,
                &Some(STORED_DESTINATION.to_owned()),
            );
            let (service_backend, _) = crate::test_support::test_backend();
            let data_dir = tempfile::tempdir().unwrap();
            let service = {
                let _entered = service_rt.enter();
                spawn_scheduled_backups(ScheduledBackupParts {
                    provider: service_backend,
                    data_dir: data_dir.path().to_path_buf(),
                    exclusivity: TransferExclusivity::new(),
                    clock: Arc::new(SystemBackupClock),
                })
            };
            Self {
                rt,
                backend,
                writes: std::cell::RefCell::new(writes),
                service,
                _service_rt: service_rt,
                data_dir,
            }
        }

        fn open(&self, cx: &mut TestAppContext) -> Entity<BackupScheduleView> {
            let backend = Arc::clone(&self.backend) as Arc<dyn DataProvider>;
            let handle = self.rt.handle().clone();
            let service = self.service.clone();
            let data_dir = self.data_dir.path().to_path_buf();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    BackupScheduleView::new(
                        backend,
                        handle,
                        service,
                        TransferExclusivity::new(),
                        data_dir,
                        cx,
                    )
                })
            });
            self.settle(cx);
            view
        }

        fn settle(&self, cx: &mut TestAppContext) {
            crate::test_support::settle_paused_runtime_work(cx, &self.rt);
        }

        fn past_the_save_debounce(&self, cx: &mut TestAppContext) {
            self.settle(cx);
            self.rt
                .block_on(tokio::time::advance(super::SLIDER_PERSIST_DEBOUNCE * 2));
            self.settle(cx);
        }

        fn stored(&self) -> Vec<StoredSettingRow> {
            self.backend.all_rows()
        }

        fn untouched_since(&self, before: &[StoredSettingRow]) -> bool {
            let mut writes = self.writes.borrow_mut();
            let mut written = Vec::new();
            while let Ok(write) = writes.try_recv() {
                written.push(write);
            }
            written.is_empty() && self.stored() == before
        }

        fn shown_schedule(
            &self,
            view: &Entity<BackupScheduleView>,
            cx: &mut TestAppContext,
        ) -> Option<(bool, bool, Option<String>)> {
            view.read_with(cx, |view, _| {
                view.settings.loaded().map(|settings| {
                    (
                        settings.enabled,
                        settings.included.contains(&BackupCategory::Media),
                        settings.destination.clone(),
                    )
                })
            })
        }
    }

    fn stored_schedule() -> Option<(bool, bool, Option<String>)> {
        Some((true, false, Some(STORED_DESTINATION.to_owned())))
    }

    #[derive(Clone, Copy, Debug)]
    enum EditPath {
        Interval,
        KeepNewest,
        KeepDailyDays,
        ScheduleSwitch,
        Media,
        Voices,
        Overlays,
        Assets,
        ChooseFolder,
        ResetFolder,
        ChangePassphrase,
    }

    impl EditPath {
        fn apply(self, view: &mut BackupScheduleView, cx: &mut gpui::Context<BackupScheduleView>) {
            match self {
                Self::Interval => view.commit_number(ScheduleNumber::Interval, "30", cx),
                Self::KeepNewest => view.commit_number(ScheduleNumber::KeepNewest, "30", cx),
                Self::KeepDailyDays => view.commit_number(ScheduleNumber::KeepDailyDays, "30", cx),
                Self::ScheduleSwitch => view.toggle_enabled(cx),
                Self::Media => view.toggle_category(BackupCategory::Media, cx),
                Self::Voices => view.toggle_category(BackupCategory::Voices, cx),
                Self::Overlays => view.toggle_category(BackupCategory::Overlays, cx),
                Self::Assets => view.toggle_category(BackupCategory::Assets, cx),
                Self::ChooseFolder => {
                    view.folder_chosen(Some(std::path::PathBuf::from(CHOSEN_DESTINATION)), cx)
                }
                Self::ResetFolder => view.reset_folder(cx),
                Self::ChangePassphrase => view.change_passphrase(cx),
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum LoadFault {
        UnreachableStore,
        UndecodableNumber,
        UndecodableFlag,
        BlankFlag,
    }

    impl LoadFault {
        fn inject(self, backend: &crate::test_support::TestBackend) {
            match self {
                Self::UnreachableStore => backend.fault_reads(
                    BACKUP_SCHEDULE_INTERVAL_MINUTES.name(),
                    crate::test_support::ReadFault::Fails,
                ),
                Self::UndecodableNumber => {
                    backend.seed_raw(&BACKUP_SCHEDULE_INTERVAL_MINUTES, "abc")
                }
                Self::UndecodableFlag => backend.seed_raw(&BACKUP_SCHEDULE_INCLUDE_MEDIA, "maybe"),
                Self::BlankFlag => backend.seed_raw(&BACKUP_SCHEDULE_ENABLED, ""),
            }
        }
    }

    mod failed_load {
        use rstest::rstest;

        use super::*;

        #[rstest]
        fn edit_writes_nothing(
            #[values(
                LoadFault::UnreachableStore,
                LoadFault::UndecodableNumber,
                LoadFault::UndecodableFlag,
                LoadFault::BlankFlag
            )]
            fault: LoadFault,
            #[values(
                EditPath::Interval,
                EditPath::KeepNewest,
                EditPath::KeepDailyDays,
                EditPath::ScheduleSwitch,
                EditPath::Media,
                EditPath::Voices,
                EditPath::Overlays,
                EditPath::Assets,
                EditPath::ChooseFolder,
                EditPath::ResetFolder,
                EditPath::ChangePassphrase
            )]
            edit: EditPath,
        ) {
            in_test_app(move |cx| {
                let reason =
                    crate::test_support::shown_in_english(forge_ui_base::RepoFailure::operation(
                        crate::test_support::SETTINGS_READ_FAILED,
                    ));
                let schedule = FakeSchedule::new(cx, &key_for(OLD_PASSPHRASE));
                fault.inject(&schedule.backend);
                let before = schedule.stored();
                let view = schedule.open(cx);

                view.update(cx, |view, cx| edit.apply(view, cx));
                schedule.past_the_save_debounce(cx);

                assert_eq!(
                    (
                        schedule.untouched_since(&before),
                        view.read_with(cx, |view, _| view.settings.failure()),
                        view.read_with(cx, |view, _| view.prompt.as_ref().map(|p| p.purpose)),
                    ),
                    (true, Some(reason), None)
                );
            });
        }
    }

    fn edited_while_pending(
        cx: &mut TestAppContext,
        edit: EditPath,
    ) -> (FakeSchedule, Entity<BackupScheduleView>, bool) {
        let schedule = FakeSchedule::new(cx, &key_for(OLD_PASSPHRASE));
        let gate = Arc::new(tokio::sync::Notify::new());
        schedule.backend.fault_reads(
            BACKUP_SCHEDULE_DESTINATION.name(),
            crate::test_support::ReadFault::Held(Arc::clone(&gate)),
        );
        let before = schedule.stored();
        let view = schedule.open(cx);
        view.update(cx, |view, cx| edit.apply(view, cx));
        schedule.past_the_save_debounce(cx);
        let untouched = schedule.untouched_since(&before);
        schedule
            .backend
            .heal_reads(BACKUP_SCHEDULE_DESTINATION.name());
        gate.notify_one();
        schedule.settle(cx);
        (schedule, view, untouched)
    }

    mod pending_load {
        use rstest::rstest;

        use super::*;

        #[rstest]
        fn edit_writes_nothing(
            #[values(
                EditPath::Interval,
                EditPath::KeepNewest,
                EditPath::KeepDailyDays,
                EditPath::ScheduleSwitch,
                EditPath::Media,
                EditPath::Voices,
                EditPath::Overlays,
                EditPath::Assets,
                EditPath::ChooseFolder,
                EditPath::ResetFolder,
                EditPath::ChangePassphrase
            )]
            edit: EditPath,
        ) {
            in_test_app(move |cx| {
                let (_schedule, _view, untouched) = edited_while_pending(cx, edit);

                assert!(untouched);
            });
        }

        #[rstest]
        fn lands_intact_after_edit(
            #[values(
                EditPath::Interval,
                EditPath::KeepNewest,
                EditPath::KeepDailyDays,
                EditPath::ScheduleSwitch,
                EditPath::Media,
                EditPath::Voices,
                EditPath::Overlays,
                EditPath::Assets,
                EditPath::ChooseFolder,
                EditPath::ResetFolder,
                EditPath::ChangePassphrase
            )]
            edit: EditPath,
        ) {
            in_test_app(move |cx| {
                let (schedule, view, _untouched) = edited_while_pending(cx, edit);

                assert_eq!(schedule.shown_schedule(&view, cx), stored_schedule());
            });
        }
    }

    fn retried(cx: &mut TestAppContext) -> FakeSchedule {
        let schedule = FakeSchedule::new(cx, &key_for(OLD_PASSPHRASE));
        let _runtime = schedule.rt.enter();
        schedule.backend.fault_reads(
            BACKUP_SCHEDULE_INTERVAL_MINUTES.name(),
            crate::test_support::ReadFault::Fails,
        );
        let view = schedule.open(cx);
        schedule
            .backend
            .heal_reads(BACKUP_SCHEDULE_INTERVAL_MINUTES.name());
        view.update(cx, |view, cx| view.load(cx));
        schedule.settle(cx);
        view.update(cx, |view, cx| {
            view.toggle_category(BackupCategory::Media, cx);
            view.commit_number(ScheduleNumber::KeepNewest, "30", cx);
        });
        schedule.past_the_save_debounce(cx);
        drop(_runtime);
        schedule
    }

    fn stored_value(schedule: &FakeSchedule, key: &str) -> Option<String> {
        schedule.backend.row(key).map(|row| row.value)
    }

    mod retry {
        use super::*;

        #[gpui::test]
        fn edits_persist(cx: &mut TestAppContext) {
            let schedule = retried(cx);

            assert_eq!(
                (
                    stored_value(&schedule, BACKUP_SCHEDULE_INCLUDE_MEDIA.name()),
                    stored_value(&schedule, BACKUP_SCHEDULE_KEEP_NEWEST.name()),
                ),
                (Some("true".to_owned()), Some("30".to_owned()))
            );
        }

        #[gpui::test]
        fn keeps_unedited_rows(cx: &mut TestAppContext) {
            let schedule = retried(cx);

            assert_eq!(
                (
                    stored_value(&schedule, BACKUP_SCHEDULE_INTERVAL_MINUTES.name()),
                    stored_value(&schedule, BACKUP_SCHEDULE_DESTINATION.name()),
                ),
                (
                    Some(STORED_INTERVAL.to_owned()),
                    Some(STORED_DESTINATION.to_owned())
                )
            );
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum FailedSave {
        Media,
        ScheduleSwitch,
        ChooseFolder,
        Interval,
    }

    impl FailedSave {
        fn failing_key(self) -> &'static str {
            match self {
                Self::Media => BACKUP_SCHEDULE_INCLUDE_MEDIA.name(),
                Self::ScheduleSwitch => BACKUP_SCHEDULE_ENABLED.name(),
                Self::ChooseFolder => BACKUP_SCHEDULE_DESTINATION.name(),
                Self::Interval => BACKUP_SCHEDULE_INTERVAL_MINUTES.name(),
            }
        }

        fn edit(self) -> EditPath {
            match self {
                Self::Media => EditPath::Media,
                Self::ScheduleSwitch => EditPath::ScheduleSwitch,
                Self::ChooseFolder => EditPath::ChooseFolder,
                Self::Interval => EditPath::Interval,
            }
        }
    }

    fn saved_failing(
        cx: &mut TestAppContext,
        failing: FailedSave,
    ) -> (FakeSchedule, Entity<BackupScheduleView>) {
        let schedule = FakeSchedule::new(cx, &key_for(OLD_PASSPHRASE));
        let runtime = schedule.rt.enter();
        schedule.backend.fail_writes(failing.failing_key());
        let view = schedule.open(cx);
        view.update(cx, |view, cx| failing.edit().apply(view, cx));
        schedule.past_the_save_debounce(cx);
        drop(runtime);
        (schedule, view)
    }

    mod failed_save {
        use rstest::rstest;

        use super::*;

        #[rstest]
        fn toasts_error(
            #[values(
                FailedSave::Media,
                FailedSave::ScheduleSwitch,
                FailedSave::ChooseFolder,
                FailedSave::Interval
            )]
            failing: FailedSave,
        ) {
            in_test_app(move |cx| {
                let (_schedule, _view) = saved_failing(cx, failing);

                assert_eq!(cx.update(|cx| crate::test_support::error_toasts(cx)), 1);
            });
        }

        #[rstest]
        fn reloads_stored_schedule(
            #[values(
                FailedSave::Media,
                FailedSave::ScheduleSwitch,
                FailedSave::ChooseFolder
            )]
            failing: FailedSave,
        ) {
            in_test_app(move |cx| {
                let (schedule, view) = saved_failing(cx, failing);

                assert_eq!(schedule.shown_schedule(&view, cx), stored_schedule());
            });
        }

        #[gpui::test]
        fn reloads_stored_number(cx: &mut TestAppContext) {
            let (_schedule, view) = saved_failing(cx, FailedSave::Interval);

            let shown = view.read_with(cx, |view, cx| {
                view.numbers
                    .iter()
                    .find(|field| field.number == ScheduleNumber::Interval)
                    .map(|field| (field.value, field.input.read(cx).content().to_owned()))
            });
            assert_eq!(
                shown,
                Some((
                    STORED_INTERVAL.parse::<u32>().unwrap(),
                    STORED_INTERVAL.to_owned()
                ))
            );
        }
    }

    fn warn_toasts(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == forge_components::ToastKind::Warn)
                .count()
        })
    }

    mod outdated_schedule_key {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::classic(Some(classic_key().encode().unwrap()), Some(classic_key()))]
        #[case::post_quantum(Some(key_for(CLASSIC_PASSPHRASE).encode().unwrap()), None)]
        #[case::undecodable(Some("{\"recipient\":".to_owned()), None)]
        #[case::missing(None, None)]
        fn reports_only_outdated_key(
            #[case] stored: Option<String>,
            #[case] expected: Option<ScheduleKey>,
        ) {
            let rt = runtime();
            let (backend, _writes) = crate::test_support::test_backend();
            backend.seed(&BACKUP_SCHEDULE_KEY, &stored);

            let found = rt
                .block_on(outdated_schedule_key(backend.settings_repo()))
                .unwrap();

            assert_eq!(found, expected);
        }
    }

    mod key_work {
        use super::*;

        #[test]
        fn renew_reports_wrong_current() {
            let work = KeyWork::Renew {
                key: classic_key(),
                current: Passphrase::new("incorrect donkey battery clip".to_owned()),
            };

            assert!(matches!(work.run(), Err(KeyFailure::WrongCurrent)));
        }
    }

    fn classic_view_with_renewal(
        cx: &mut TestAppContext,
    ) -> (
        ScheduleRig,
        Entity<ScheduleKeyRenewal>,
        Entity<BackupScheduleView>,
    ) {
        let rig = schedule_rig(cx, &[ScheduleSeed::Key(classic_key().encode().unwrap())]);
        let renewal = rig.install_renewal(cx);
        let view = rig.view_after_renewal_install(cx);
        (rig, renewal, view)
    }

    mod renew_button {
        use super::*;

        #[gpui::test]
        fn replaces_change_button_when_outdated(cx: &mut TestAppContext) {
            let (_rig, _renewal, view) = classic_view_with_renewal(cx);
            let (screen, vcx) = crate::test_support::open_under_root(cx, |_| view.clone());

            let shown = (
                screen.read_with(vcx, |view, _| view.key_outdated()),
                vcx.debug_bounds(RENEW_BUTTON).is_some(),
                vcx.debug_bounds(CHANGE_BUTTON).is_some(),
            );

            assert_eq!(shown, (true, true, false));
        }

        #[gpui::test]
        fn opens_renewal_dialog(cx: &mut TestAppContext) {
            let (_rig, renewal, view) = classic_view_with_renewal(cx);
            renewal.update(cx, |renewal, cx| {
                renewal.outdated_key_found(Some(classic_key()), cx)
            });
            let (_screen, vcx) = crate::test_support::open_under_root(cx, |_| view.clone());

            crate::test_support::click_selector(vcx, RENEW_BUTTON);
            vcx.run_until_parked();

            assert!(renewal.read_with(vcx, |renewal, _| renewal.dialog().is_some()));
        }
    }

    mod renewed_key {
        use super::*;

        #[gpui::test]
        fn replaces_shown_key(cx: &mut TestAppContext) {
            let (_rig, renewal, view) = classic_view_with_renewal(cx);
            let renewed = key_for(CLASSIC_PASSPHRASE);
            let (screen, vcx) = crate::test_support::open_under_root(cx, |_| view.clone());

            renewal.update(vcx, |_, cx| cx.emit(ScheduleKeyRenewed(renewed.clone())));
            vcx.run_until_parked();

            let shown = screen.read_with(vcx, |view, _| {
                (
                    view.key_outdated(),
                    view.settings.loaded().and_then(|s| s.key.clone()),
                )
            });
            assert_eq!(shown, (false, Some(renewed)));
        }

        #[gpui::test]
        fn restores_change_button(cx: &mut TestAppContext) {
            let (_rig, renewal, view) = classic_view_with_renewal(cx);
            let (_screen, vcx) = crate::test_support::open_under_root(cx, |_| view.clone());

            renewal.update(vcx, |_, cx| {
                cx.emit(ScheduleKeyRenewed(key_for(CLASSIC_PASSPHRASE)))
            });
            vcx.run_until_parked();

            assert_eq!(
                (
                    vcx.debug_bounds(RENEW_BUTTON).is_some(),
                    vcx.debug_bounds(CHANGE_BUTTON).is_some()
                ),
                (false, true)
            );
        }
    }
}
