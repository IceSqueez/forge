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
