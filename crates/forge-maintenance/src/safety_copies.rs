use forge_components::design_rems;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, ConfirmTone, Density, FONT_SM, FONT_XS, ForgePalette, InputEvent,
    PushToast, SettingRow, Spacing, TextInput, ToastKind, choice_trigger, confirm_modal,
    drive_overlay_focus, dropdown, dropdown_list, dropdown_row, fmt_bytes, overlay,
    secondary_button, setting_row, setting_rows, spacing, tr,
};
use forge_storage::settings::{
    MAX_SAFETY_COPIES_DELETE_AFTER_DAYS, MAX_SAFETY_COPIES_KEEP_NEWEST,
    MIN_SAFETY_COPIES_DELETE_AFTER_DAYS, MIN_SAFETY_COPIES_KEEP_NEWEST,
};
use forge_storage::{DataProvider, SettingsRepo};
use forge_transfer::{
    SafetyCopyMode, SafetyCopyReport, SafetyCopySettings, SafetyCopyUsage, ScheduledBackupHandle,
    TransferExclusivity, change_safety_copy_settings, clean_up_safety_copies, safety_copy_usage,
};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, Rems, SharedString, Subscription, Window,
    div, prelude::*,
};

use crate::maintenance_failure::transfer_failure;
use forge_ui_base::RepoFailure;

const MODE_SELECT_W: Rems = design_rems(200.0);
const NUMBER_INPUT_W: Rems = design_rems(96.0);

const MODES: [SafetyCopyMode; 3] = [
    SafetyCopyMode::KeepNewest,
    SafetyCopyMode::DeleteAfterDays,
    SafetyCopyMode::Never,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SafetyCopyNumber {
    KeepNewest,
    DeleteAfterDays,
}

impl SafetyCopyNumber {
    fn for_mode(mode: SafetyCopyMode) -> Option<Self> {
        match mode {
            SafetyCopyMode::KeepNewest => Some(Self::KeepNewest),
            SafetyCopyMode::DeleteAfterDays => Some(Self::DeleteAfterDays),
            SafetyCopyMode::Never => None,
        }
    }

    fn range(self) -> RangeInclusive<u32> {
        match self {
            Self::KeepNewest => MIN_SAFETY_COPIES_KEEP_NEWEST..=MAX_SAFETY_COPIES_KEEP_NEWEST,
            Self::DeleteAfterDays => {
                MIN_SAFETY_COPIES_DELETE_AFTER_DAYS..=MAX_SAFETY_COPIES_DELETE_AFTER_DAYS
            }
        }
    }

    fn parse(self, text: &str) -> Option<u32> {
        text.trim()
            .parse::<u32>()
            .ok()
            .filter(|value| self.range().contains(value))
    }

    fn value_in(self, settings: &SafetyCopySettings) -> u32 {
        match self {
            Self::KeepNewest => settings.keep_newest,
            Self::DeleteAfterDays => settings.delete_after_days,
        }
    }

    fn with_value(self, settings: SafetyCopySettings, value: u32) -> SafetyCopySettings {
        match self {
            Self::KeepNewest => SafetyCopySettings {
                keep_newest: value,
                ..settings
            },
            Self::DeleteAfterDays => SafetyCopySettings {
                delete_after_days: value,
                ..settings
            },
        }
    }

    fn unit(self, count: u32) -> String {
        match self {
            Self::KeepNewest => tr!("safety_copies_unit_copies", count = count),
            Self::DeleteAfterDays => tr!("safety_copies_unit_days", count = count),
        }
    }

    fn range_error(self) -> String {
        let range = self.range();
        tr!(
            "backup_schedule_range_error",
            min = *range.start(),
            max = *range.end()
        )
    }
}

fn mode_label(mode: SafetyCopyMode) -> String {
    match mode {
        SafetyCopyMode::KeepNewest => tr!("safety_copies_mode_keep_newest"),
        SafetyCopyMode::DeleteAfterDays => tr!("safety_copies_mode_delete_after_days"),
        SafetyCopyMode::Never => tr!("safety_copies_mode_never"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SweepOrigin {
    SettingChange,
    CleanUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SafetyCopyNotice {
    Deferred(SweepOrigin),
    Failed(SweepOrigin, String),
    NotDeleted {
        count: usize,
        name: String,
        reason: String,
    },
    Freed {
        removed: u32,
        bytes: u64,
    },
    Saved,
    NothingToRemove,
}

fn notices(
    origin: SweepOrigin,
    result: &Result<SafetyCopyReport, RepoFailure>,
) -> Vec<SafetyCopyNotice> {
    let report = match result {
        Ok(report) => report,
        Err(error) => return vec![SafetyCopyNotice::Failed(origin, error.clone().text())],
    };
    if report.deferred_by_transfer {
        return vec![SafetyCopyNotice::Deferred(origin)];
    }
    let mut shown = Vec::with_capacity(2);
    if report.removed > 0 {
        shown.push(SafetyCopyNotice::Freed {
            removed: report.removed,
            bytes: report.freed_bytes,
        });
    }
    if let Some(first) = report.failures.first() {
        shown.push(SafetyCopyNotice::NotDeleted {
            count: report.failures.len(),
            name: first.path.file_name().map_or_else(
                || first.path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            reason: first.reason.clone(),
        });
    }
    if shown.is_empty() {
        shown.push(match origin {
            SweepOrigin::SettingChange => SafetyCopyNotice::Saved,
            SweepOrigin::CleanUp => SafetyCopyNotice::NothingToRemove,
        });
    }
    shown
}

fn notice_toast(notice: &SafetyCopyNotice) -> (ToastKind, String) {
    match notice {
        SafetyCopyNotice::Deferred(SweepOrigin::SettingChange) => {
            (ToastKind::Warn, tr!("safety_copies_change_deferred"))
        }
        SafetyCopyNotice::Deferred(SweepOrigin::CleanUp) => {
            (ToastKind::Warn, tr!("safety_copies_clean_up_deferred"))
        }
        SafetyCopyNotice::Failed(SweepOrigin::SettingChange, error) => (
            ToastKind::Error,
            tr!("safety_copies_change_failed", error = error.as_str()),
        ),
        SafetyCopyNotice::Failed(SweepOrigin::CleanUp, error) => (
            ToastKind::Error,
            tr!("safety_copies_clean_up_failed", error = error.as_str()),
        ),
        SafetyCopyNotice::NotDeleted {
            count,
            name,
            reason,
        } => (
            ToastKind::Error,
            tr!(
                "safety_copies_not_deleted",
                count = *count,
                name = name.as_str(),
                reason = reason.as_str()
            ),
        ),
        SafetyCopyNotice::Freed { removed, bytes } => (
            ToastKind::Success,
            tr!(
                "safety_copies_freed",
                count = *removed,
                size = fmt_bytes(*bytes)
            ),
        ),
        SafetyCopyNotice::Saved => (ToastKind::Success, tr!("safety_copies_saved")),
        SafetyCopyNotice::NothingToRemove => {
            (ToastKind::Info, tr!("safety_copies_nothing_to_remove"))
        }
    }
}

struct NumberField {
    number: SafetyCopyNumber,
    input: Entity<TextInput>,
    invalid: bool,
}

pub struct SafetyCopiesView {
    backend: Arc<dyn DataProvider>,
    rt_handle: tokio::runtime::Handle,
    exclusivity: TransferExclusivity,
    scheduled: ScheduledBackupHandle,
    data_dir: PathBuf,
    settings: SafetyCopySettings,
    numbers: [NumberField; 2],
    usage: Option<SafetyCopyUsage>,
    menu_open: bool,
    clean_up_pending: bool,
    cleaning: bool,
    changed_locally: bool,
    overlay_focus: FocusHandle,
    focus_restore: Option<FocusHandle>,
    _subs: Vec<Subscription>,
}

impl SafetyCopiesView {
    pub fn new(
        backend: Arc<dyn DataProvider>,
        rt_handle: tokio::runtime::Handle,
        exclusivity: TransferExclusivity,
        scheduled: ScheduledBackupHandle,
        data_dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = SafetyCopySettings::default();
        let mut subs = Vec::with_capacity(2);
        let numbers = [
            SafetyCopyNumber::KeepNewest,
            SafetyCopyNumber::DeleteAfterDays,
        ]
        .map(|number| {
            let input = cx.new(|cx| {
                TextInput::new(number.value_in(&settings).to_string(), cx).with_font_size(FONT_SM)
            });
            subs.push(
                cx.subscribe(&input, move |this, _input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Submitted(_) | InputEvent::Blurred(_)) {
                        this.commit_number(number, cx);
                    }
                }),
            );
            NumberField {
                number,
                input,
                invalid: false,
            }
        });
        let mut view = Self {
            backend,
            rt_handle,
            exclusivity,
            scheduled,
            data_dir,
            settings,
            numbers,
            usage: None,
            menu_open: false,
            clean_up_pending: false,
            cleaning: false,
            changed_locally: false,
            overlay_focus: cx.focus_handle(),
            focus_restore: None,
            _subs: subs,
        };
        view.load(cx);
        view.refresh_usage(cx);
        view
    }

    fn settings_repo(&self) -> Arc<dyn SettingsRepo> {
        self.backend.settings_repo()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let repo = self.settings_repo();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                SafetyCopySettings::load(repo.as_ref())
                    .await
                    .map_err(RepoFailure::from)
            },
            |this, result, cx| match result {
                Ok(_) if this.changed_locally => {}
                Ok(settings) => this.apply_settings(settings, cx),
                Err(error) => {
                    tracing::warn!(%error, "failed to load the safety copy settings");
                }
            },
            cx,
        );
    }

    fn apply_settings(&mut self, settings: SafetyCopySettings, cx: &mut Context<Self>) {
        self.settings = settings;
        for field in &mut self.numbers {
            field.invalid = false;
            let shown = field.number.value_in(&settings).to_string();
            field.input.update(cx, |input, cx| {
                input.set_content(shown, cx);
                input.set_invalid(false, cx);
            });
        }
        cx.notify();
    }

    fn refresh_usage(&mut self, cx: &mut Context<Self>) {
        let data_dir = self.data_dir.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { safety_copy_usage(&data_dir).await.map_err(transfer_failure) },
            |this, result, cx| this.apply_usage(result, cx),
            cx,
        );
    }

    fn apply_usage(
        &mut self,
        result: Result<SafetyCopyUsage, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        self.usage = match result {
            Ok(usage) => Some(usage),
            Err(error) => {
                tracing::warn!(%error, "failed to measure the safety copies");
                None
            }
        };
        cx.notify();
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = !self.menu_open;
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu_open {
            self.menu_open = false;
            cx.notify();
        }
    }

    fn pick_mode(&mut self, mode: SafetyCopyMode, cx: &mut Context<Self>) {
        self.menu_open = false;
        if mode != self.settings.mode {
            self.change_settings(
                SafetyCopySettings {
                    mode,
                    ..self.settings
                },
                cx,
            );
        }
        cx.notify();
    }

    fn commit_number(&mut self, number: SafetyCopyNumber, cx: &mut Context<Self>) {
        let Some(index) = self.numbers.iter().position(|f| f.number == number) else {
            return;
        };
        let typed = self.numbers[index].input.read(cx).content().to_owned();
        let parsed = number.parse(&typed);
        let field = &mut self.numbers[index];
        field.invalid = parsed.is_none();
        let invalid = field.invalid;
        field
            .input
            .update(cx, |input, cx| input.set_invalid(invalid, cx));
        if let Some(value) = parsed {
            field
                .input
                .update(cx, |input, cx| input.set_content(value.to_string(), cx));
            if value != number.value_in(&self.settings) {
                self.change_settings(number.with_value(self.settings, value), cx);
            }
        }
        cx.notify();
    }

    fn change_settings(&mut self, changed: SafetyCopySettings, cx: &mut Context<Self>) {
        self.settings = changed;
        self.changed_locally = true;
        let repo = self.settings_repo();
        let data_dir = self.data_dir.clone();
        let exclusivity = self.exclusivity.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                change_safety_copy_settings(repo.as_ref(), &data_dir, &exclusivity, changed)
                    .await
                    .map_err(transfer_failure)
            },
            |this, result, cx| this.sweep_finished(SweepOrigin::SettingChange, result, cx),
            cx,
        );
        cx.notify();
    }

    fn request_clean_up(&mut self, cx: &mut Context<Self>) {
        if !self.clean_up_blocked() {
            self.clean_up_pending = true;
        }
        cx.notify();
    }

    fn cancel_clean_up(&mut self, cx: &mut Context<Self>) {
        self.clean_up_pending = false;
        cx.notify();
    }

    fn clean_up(&mut self, cx: &mut Context<Self>) {
        self.clean_up_pending = false;
        if self.cleaning {
            cx.notify();
            return;
        }
        self.cleaning = true;
        let data_dir = self.data_dir.clone();
        let exclusivity = self.exclusivity.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                clean_up_safety_copies(&data_dir, &exclusivity)
                    .await
                    .map_err(transfer_failure)
            },
            |this, result, cx| {
                this.cleaning = false;
                this.sweep_finished(SweepOrigin::CleanUp, result, cx);
            },
            cx,
        );
        cx.notify();
    }

    fn sweep_finished(
        &mut self,
        origin: SweepOrigin,
        result: Result<SafetyCopyReport, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = &result {
            tracing::warn!(%error, ?origin, "safety copy sweep failed");
        }
        if result
            .as_ref()
            .is_ok_and(|report| report.removed > 0 || !report.failures.is_empty())
        {
            self.scheduled.storage_changed();
        }
        for notice in notices(origin, &result) {
            let (kind, message) = notice_toast(&notice);
            cx.push_toast(kind, message);
        }
        self.refresh_usage(cx);
        cx.notify();
    }

    pub fn transfer_lock_changed(&mut self, cx: &mut Context<Self>) {
        if !self.exclusivity.is_held() {
            self.refresh_usage(cx);
        }
        cx.notify();
    }

    fn clean_up_blocked(&self) -> bool {
        self.cleaning
            || self.exclusivity.is_held()
            || self.usage.is_some_and(|usage| usage.count == 0)
    }

    fn policy_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> SettingRow {
        let active = SafetyCopyNumber::for_mode(self.settings.mode)
            .and_then(|number| self.numbers.iter().find(|f| f.number == number));
        let mut control = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .child(self.mode_select(palette, cx));
        if let Some(field) = active {
            control = control
                .child(
                    div()
                        .w(NUMBER_INPUT_W)
                        .min_w(NUMBER_INPUT_W)
                        .max_w(NUMBER_INPUT_W)
                        .child(field.input.clone()),
                )
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.text_muted)
                        .child(field.number.unit(field.number.value_in(&self.settings))),
                );
        }
        let invalid = active.filter(|field| field.invalid);
        let hint = invalid.map_or_else(
            || tr!("safety_copies_hint"),
            |field| field.number.range_error(),
        );
        let row = setting_row(
            tr!("safety_copies_label"),
            Some(SharedString::from(hint)),
            control,
            palette,
            density,
        );
        if invalid.is_some() {
            row.hint_color(palette.danger)
        } else {
            row
        }
    }

    fn mode_select(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let trigger = choice_trigger(
            "safety-copies-mode-trigger",
            mode_label(self.settings.mode).into(),
            true,
            palette,
            cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_menu(cx)),
            density,
            cx,
        );
        let mut field = div()
            .relative()
            .w(MODE_SELECT_W)
            .min_w(MODE_SELECT_W)
            .max_w(MODE_SELECT_W)
            .child(trigger);
        if self.menu_open {
            field = field.child(self.mode_menu(palette, cx));
        }
        field.into_any_element()
    }

    fn mode_menu(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = dropdown_list("safety-copies-mode-list", palette);
        for (idx, mode) in MODES.into_iter().enumerate() {
            panel = panel.child(
                dropdown_row(("safety-copies-mode", idx), mode_label(mode), palette)
                    .current(mode == self.settings.mode)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_mode(mode, cx)),
                    ),
            );
        }
        let view = cx.entity();
        dropdown(panel)
            .dismiss_on_escape(&self.overlay_focus)
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_menu(cx));
            })
            .into_any_element()
    }

    fn usage_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> SettingRow {
        let usage = self.usage.map_or_else(
            || tr!("safety_copies_usage_unknown"),
            |usage| {
                tr!(
                    "safety_copies_usage",
                    count = usage.count,
                    size = fmt_bytes(usage.bytes)
                )
            },
        );
        let hint = if self.exclusivity.is_held() && !self.cleaning {
            tr!("settings_storage_transfer_busy_hint")
        } else {
            usage
        };
        let label = if self.cleaning {
            tr!("safety_copies_clean_up_btn_busy")
        } else {
            tr!("safety_copies_clean_up_btn")
        };
        let button = secondary_button(label, palette)
            .busy(self.cleaning)
            .disabled(self.clean_up_blocked())
            .on_click(
                "safety-copies-clean-up",
                cx.listener(|this, _: &ClickEvent, _, cx| this.request_clean_up(cx)),
            );
        setting_row(
            tr!("safety_copies_usage_label"),
            Some(hint.into()),
            button,
            palette,
            density,
        )
    }

    fn clean_up_overlay(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.clean_up_pending {
            return None;
        }
        let modal = confirm_modal(
            tr!("safety_copies_clean_up_confirm_title"),
            tr!("safety_copies_clean_up_confirm_body"),
            ConfirmTone::Destructive,
            palette,
        )
        .esc_hint(tr!("widget_confirm_esc_to_cancel"))
        .on_cancel(
            "safety-copies-clean-up-cancel",
            tr!("common_cancel"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_clean_up(cx)),
        )
        .on_confirm(
            "safety-copies-clean-up-confirm",
            tr!("safety_copies_clean_up_confirm_action"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.clean_up(cx)),
        );
        let weak = cx.entity().downgrade();
        Some(
            overlay(modal, palette)
                .on_dismiss("safety-copies-clean-up-dismiss", move |_window, cx| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel_clean_up(cx));
                })
                .into_any_element(),
        )
    }
}

impl Render for SafetyCopiesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive_overlay_focus(
            self.menu_open,
            &self.overlay_focus,
            &mut self.focus_restore,
            window,
            cx,
        );
        let palette = cx.palette();
        let density = cx.density();
        let rows = setting_rows(&palette)
            .row(self.policy_row(&palette, density, cx))
            .row(self.usage_row(&palette, density, cx))
            .in_card(&palette);
        div()
            .child(rows)
            .children(self.clean_up_overlay(&palette, cx))
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::in_test_app;
    use std::path::Path;

    use forge_components::Toasts;
    use forge_storage::settings::core_settings::{
        SAFETY_COPIES_DELETE_AFTER_DAYS, SAFETY_COPIES_KEEP_NEWEST, SAFETY_COPIES_MODE,
    };
    use forge_storage::{Language, Setting, SettingCodec, read_stored_setting, write_setting};
    use forge_transfer::{
        SafetyCopyFailure, ScheduledBackupParts, SystemBackupClock, backup_file_stem, backups_dir,
        spawn_scheduled_backups,
    };
    use gpui::TestAppContext;
    use time::OffsetDateTime;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        TestBackend, install_presentation, pump, runtime, settle_runtime_work, settle_until,
        test_backend,
    };

    const STEM_PREFIX: &str = "forge-backup";
    const PRE_PACK: &str = "forge-pre-pack";
    const ARCHIVE: &str = "tar.gz";
    const COPY_BYTES: usize = 64;

    struct Rig {
        rt: tokio::runtime::Runtime,
        provider: Arc<TestBackend>,
        data_dir: tempfile::TempDir,
        _writes: tokio::sync::mpsc::UnboundedReceiver<crate::test_support::SettingWrite>,
        exclusivity: TransferExclusivity,
        scheduled: ScheduledBackupHandle,
        view: Entity<SafetyCopiesView>,
    }

    enum PolicySeed {
        Mode(&'static str),
        KeepNewest(u32),
        DeleteAfterDays(u32),
    }

    impl PolicySeed {
        async fn apply(&self, provider: &dyn forge_storage::DataProvider) {
            match self {
                Self::Mode(mode) => {
                    write_setting(
                        provider.settings_repo().as_ref(),
                        &SAFETY_COPIES_MODE,
                        &(*mode).to_owned(),
                    )
                    .await
                }
                Self::KeepNewest(count) => {
                    write_setting(
                        provider.settings_repo().as_ref(),
                        &SAFETY_COPIES_KEEP_NEWEST,
                        count,
                    )
                    .await
                }
                Self::DeleteAfterDays(days) => {
                    write_setting(
                        provider.settings_repo().as_ref(),
                        &SAFETY_COPIES_DELETE_AFTER_DAYS,
                        days,
                    )
                    .await
                }
            }
            .unwrap();
        }
    }

    fn rig(cx: &mut TestAppContext, seeds: &[PolicySeed], copies: usize) -> Rig {
        install_language(Language::En);
        install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let (provider, writes) = test_backend();
        let data_dir = tempfile::tempdir().unwrap();
        let exclusivity = TransferExclusivity::new();
        let backups = backups_dir(data_dir.path());
        std::fs::create_dir_all(&backups).unwrap();
        for n in 0..copies {
            let age = time::Duration::hours(i64::try_from(n).unwrap() + 1);
            let stem = backup_file_stem(OffsetDateTime::now_utc() - age, &format!("aaaa{n:02}"));
            let name = format!(
                "{PRE_PACK}{}.{ARCHIVE}",
                stem.strip_prefix(STEM_PREFIX).unwrap()
            );
            std::fs::write(backups.join(name), vec![0_u8; COPY_BYTES]).unwrap();
        }
        let scheduled = rt.block_on(async {
            for seed in seeds {
                seed.apply(provider.as_ref()).await;
            }
            spawn_scheduled_backups(ScheduledBackupParts {
                provider: Arc::clone(&provider) as Arc<dyn DataProvider>,
                data_dir: data_dir.path().to_path_buf(),
                exclusivity: exclusivity.clone(),
                clock: Arc::new(SystemBackupClock),
            })
        });
        let (handle, view_data_dir) = (rt.handle().clone(), data_dir.path().to_path_buf());
        let (view_exclusivity, view_scheduled) = (exclusivity.clone(), scheduled.clone());
        let view = cx.update(|cx| {
            cx.new(|cx| {
                SafetyCopiesView::new(
                    Arc::clone(&provider) as Arc<dyn DataProvider>,
                    handle,
                    view_exclusivity,
                    view_scheduled,
                    view_data_dir,
                    cx,
                )
            })
        });
        let rig = Rig {
            rt,
            provider,
            data_dir,
            _writes: writes,
            exclusivity,
            scheduled,
            view,
        };
        let expected = u32::try_from(copies).unwrap();
        settle_until(cx, &rig.rt, |cx| {
            rig.usage(cx).is_some_and(|u| u.count == expected)
        });
        rig
    }

    impl Rig {
        fn usage(&self, cx: &mut TestAppContext) -> Option<SafetyCopyUsage> {
            self.view.read_with(cx, |view, _| view.usage)
        }

        fn stored<C: SettingCodec>(&self, setting: &Setting<C>) -> Option<C::Value> {
            self.rt
                .block_on(read_stored_setting(
                    self.provider.settings_repo().as_ref(),
                    setting,
                ))
                .unwrap()
        }

        fn copies_on_disk(&self) -> usize {
            std::fs::read_dir(backups_dir(self.data_dir.path()))
                .unwrap()
                .filter(|entry| {
                    entry
                        .as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(PRE_PACK)
                })
                .count()
        }

        fn type_and_commit(&self, cx: &mut TestAppContext, number: SafetyCopyNumber, text: &str) {
            self.view.update(cx, |view, cx| {
                let field = view.numbers.iter().find(|f| f.number == number).unwrap();
                field
                    .input
                    .update(cx, |input, cx| input.set_content(text.to_owned(), cx));
                view.commit_number(number, cx);
            });
        }

        fn shown(&self, cx: &mut TestAppContext, number: SafetyCopyNumber) -> (String, bool) {
            self.view.read_with(cx, |view, cx| {
                let field = view.numbers.iter().find(|f| f.number == number).unwrap();
                (field.input.read(cx).content().to_owned(), field.invalid)
            })
        }

        fn settings(&self, cx: &mut TestAppContext) -> SafetyCopySettings {
            self.view.read_with(cx, |view, _| view.settings)
        }

        fn toasts(&self, cx: &mut TestAppContext) -> usize {
            cx.update(|cx| cx.global::<Toasts>().items().len())
        }

        fn fence_with_a_real_change(&self, cx: &mut TestAppContext) -> usize {
            self.view
                .update(cx, |view, cx| view.pick_mode(SafetyCopyMode::Never, cx));
            settle_until(cx, &self.rt, |cx| {
                self.stored(&SAFETY_COPIES_MODE) == Some("never".to_owned()) && self.toasts(cx) > 0
            });
            self.toasts(cx)
        }

        fn storage_backups_bytes(&self) -> Option<u64> {
            self.scheduled
                .status()
                .current()
                .storage_used
                .map(|used| used.backups)
        }
    }

    fn settings(
        mode: SafetyCopyMode,
        keep_newest: u32,
        delete_after_days: u32,
    ) -> SafetyCopySettings {
        SafetyCopySettings {
            mode,
            keep_newest,
            delete_after_days,
        }
    }

    fn report(removed: u32, failures: &[&str], deferred: bool) -> SafetyCopyReport {
        SafetyCopyReport {
            removed,
            freed_bytes: u64::from(removed),
            failures: failures
                .iter()
                .map(|name| SafetyCopyFailure {
                    path: Path::new("/data/backups").join(name),
                    reason: "denied".to_owned(),
                })
                .collect(),
            deferred_by_transfer: deferred,
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Typed {
        Min,
        Max,
        PaddedMax,
        BelowMin,
        AboveMax,
        Empty,
        Blank,
        Negative,
        Word,
        Exponent,
        Overflow,
    }

    impl Typed {
        fn text(self, number: SafetyCopyNumber) -> String {
            let (min, max) = (*number.range().start(), *number.range().end());
            match self {
                Self::Min => min.to_string(),
                Self::Max => max.to_string(),
                Self::PaddedMax => format!(" {max} "),
                Self::BelowMin => (min - 1).to_string(),
                Self::AboveMax => (max + 1).to_string(),
                Self::Empty => String::new(),
                Self::Blank => "   ".to_owned(),
                Self::Negative => "-1".to_owned(),
                Self::Word => "five".to_owned(),
                Self::Exponent => "1e3".to_owned(),
                Self::Overflow => "99999999999".to_owned(),
            }
        }
    }

    mod safety_copy_number {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::min(Typed::Min, |n: SafetyCopyNumber| *n.range().start())]
        #[case::max(Typed::Max, |n: SafetyCopyNumber| *n.range().end())]
        #[case::padded_max(Typed::PaddedMax, |n: SafetyCopyNumber| *n.range().end())]
        fn parses_in_range(
            #[values(SafetyCopyNumber::KeepNewest, SafetyCopyNumber::DeleteAfterDays)]
            number: SafetyCopyNumber,
            #[case] typed: Typed,
            #[case] expected: fn(SafetyCopyNumber) -> u32,
        ) {
            assert_eq!(number.parse(&typed.text(number)), Some(expected(number)));
        }

        #[rstest]
        fn rejects(
            #[values(SafetyCopyNumber::KeepNewest, SafetyCopyNumber::DeleteAfterDays)]
            number: SafetyCopyNumber,
            #[values(
                Typed::BelowMin,
                Typed::AboveMax,
                Typed::Empty,
                Typed::Blank,
                Typed::Negative,
                Typed::Word,
                Typed::Exponent,
                Typed::Overflow
            )]
            typed: Typed,
        ) {
            assert_eq!(number.parse(&typed.text(number)), None);
        }

        #[rstest]
        #[case::keep_newest(SafetyCopyNumber::KeepNewest, settings(SafetyCopyMode::Never, 9, 40))]
        #[case::delete_after_days(
            SafetyCopyNumber::DeleteAfterDays,
            settings(SafetyCopyMode::Never, 3, 9)
        )]
        fn with_value_changes_only_own_field(
            #[case] number: SafetyCopyNumber,
            #[case] expected: SafetyCopySettings,
        ) {
            let before = settings(SafetyCopyMode::Never, 3, 40);

            assert_eq!(number.with_value(before, 9), expected);
        }

        #[test]
        fn for_mode_gives_field_to_numbered_modes_only() {
            assert_eq!(
                MODES.map(SafetyCopyNumber::for_mode),
                [
                    Some(SafetyCopyNumber::KeepNewest),
                    Some(SafetyCopyNumber::DeleteAfterDays),
                    None
                ]
            );
        }
    }

    fn not_deleted(count: usize) -> SafetyCopyNotice {
        SafetyCopyNotice::NotDeleted {
            count,
            name: "first.tar.gz".to_owned(),
            reason: "denied".to_owned(),
        }
    }

    mod notices {
        use rstest::rstest;

        use super::*;
        use SafetyCopyNotice as N;
        use SweepOrigin::{CleanUp, SettingChange};

        #[rstest]
        #[case::failed(
            CleanUp,
            Err(RepoFailure::operation("disk gone")),
            vec![N::Failed(
                CleanUp,
                crate::test_support::shown_in_english(RepoFailure::operation("disk gone")),
            )]
        )]
        #[case::deferred_setting_change(
            SettingChange,
            Ok(report(0, &[], true)),
            vec![N::Deferred(SettingChange)]
        )]
        #[case::deferred_clean_up(CleanUp, Ok(report(0, &[], true)), vec![N::Deferred(CleanUp)])]
        #[case::freed(
            CleanUp,
            Ok(report(2, &[], false)),
            vec![N::Freed { removed: 2, bytes: 2 }]
        )]
        #[case::not_deleted(
            CleanUp,
            Ok(report(0, &["first.tar.gz", "second.tar.gz"], false)),
            vec![not_deleted(2)]
        )]
        #[case::freed_with_failures(
            SettingChange,
            Ok(report(1, &["first.tar.gz"], false)),
            vec![N::Freed { removed: 1, bytes: 1 }, not_deleted(1)]
        )]
        #[case::saved(SettingChange, Ok(report(0, &[], false)), vec![N::Saved])]
        #[case::nothing_to_remove(CleanUp, Ok(report(0, &[], false)), vec![N::NothingToRemove])]
        fn for_sweep(
            #[case] origin: SweepOrigin,
            #[case] result: Result<SafetyCopyReport, RepoFailure>,
            #[case] expected: Vec<SafetyCopyNotice>,
        ) {
            assert_eq!(super::super::notices(origin, &result), expected);
        }
    }

    mod load {
        use super::*;

        #[gpui::test]
        fn shows_stored_policy(cx: &mut TestAppContext) {
            let r = rig(
                cx,
                &[
                    PolicySeed::Mode("delete_after_days"),
                    PolicySeed::KeepNewest(7),
                    PolicySeed::DeleteAfterDays(45),
                ],
                0,
            );

            settle_until(cx, &r.rt, |cx| {
                r.settings(cx) == settings(SafetyCopyMode::DeleteAfterDays, 7, 45)
            });
            assert_eq!(
                (
                    r.shown(cx, SafetyCopyNumber::KeepNewest).0,
                    r.shown(cx, SafetyCopyNumber::DeleteAfterDays).0
                ),
                ("7".to_owned(), "45".to_owned())
            );
        }

        #[gpui::test]
        fn late_load_keeps_card_change(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 0);
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, "3");
            settle_until(cx, &r.rt, |_| {
                r.stored(&SAFETY_COPIES_KEEP_NEWEST) == Some(3)
            });
            r.rt.block_on(PolicySeed::KeepNewest(7).apply(r.provider.as_ref()));

            let reads_before = r.provider.reads_of(&SAFETY_COPIES_DELETE_AFTER_DAYS);

            r.view.update(cx, |view, cx| view.load(cx));
            settle_until(cx, &r.rt, |_| {
                r.provider.reads_of(&SAFETY_COPIES_DELETE_AFTER_DAYS) > reads_before
            });
            pump(&r.rt);
            cx.run_until_parked();

            assert_eq!(
                (
                    r.settings(cx).keep_newest,
                    r.shown(cx, SafetyCopyNumber::KeepNewest).0
                ),
                (3, "3".to_owned())
            );
        }
    }

    mod pick_mode {
        use super::*;

        fn picked_keep_newest(cx: &mut TestAppContext) -> Rig {
            let r = rig(
                cx,
                &[PolicySeed::Mode("never"), PolicySeed::KeepNewest(1)],
                3,
            );
            settle_until(cx, &r.rt, |cx| r.settings(cx).mode == SafetyCopyMode::Never);
            r.view.update(cx, |view, cx| {
                view.pick_mode(SafetyCopyMode::KeepNewest, cx)
            });
            settle_until(cx, &r.rt, |cx| r.usage(cx).is_some_and(|u| u.count == 1));
            r
        }

        #[gpui::test]
        fn saves_mode(cx: &mut TestAppContext) {
            let r = picked_keep_newest(cx);

            assert_eq!(
                r.stored(&SAFETY_COPIES_MODE),
                Some("keep_newest".to_owned())
            );
        }

        #[gpui::test]
        fn prunes_under_new_mode(cx: &mut TestAppContext) {
            let r = picked_keep_newest(cx);

            assert_eq!(r.copies_on_disk(), 1);
        }

        #[gpui::test]
        fn current_mode_issues_no_change(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 0);

            r.view.update(cx, |view, cx| {
                view.pick_mode(SafetyCopyMode::KeepNewest, cx)
            });

            assert_eq!(r.fence_with_a_real_change(cx), 1);
        }

        #[gpui::test]
        fn keeps_other_number(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 0);
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, "7");
            settle_until(cx, &r.rt, |_| {
                r.stored(&SAFETY_COPIES_KEEP_NEWEST) == Some(7)
            });

            r.view.update(cx, |view, cx| {
                view.pick_mode(SafetyCopyMode::DeleteAfterDays, cx);
            });

            settle_until(cx, &r.rt, |_| {
                r.stored(&SAFETY_COPIES_MODE) == Some("delete_after_days".to_owned())
            });
            assert_eq!(
                (
                    r.stored(&SAFETY_COPIES_KEEP_NEWEST),
                    r.settings(cx).keep_newest
                ),
                (Some(7), 7)
            );
        }
    }

    mod commit_number {
        use rstest::rstest;

        use super::*;
        use crate::test_support::in_test_app;

        fn committed_padded(cx: &mut TestAppContext) -> Rig {
            let r = rig(cx, &[], 3);
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, " 1 ");
            settle_until(cx, &r.rt, |cx| r.usage(cx).is_some_and(|u| u.count == 1));
            r
        }

        #[gpui::test]
        fn normalises_text(cx: &mut TestAppContext) {
            let r = committed_padded(cx);

            assert_eq!(
                r.shown(cx, SafetyCopyNumber::KeepNewest),
                ("1".to_owned(), false)
            );
        }

        #[gpui::test]
        fn saves_value(cx: &mut TestAppContext) {
            let r = committed_padded(cx);

            assert_eq!(r.stored(&SAFETY_COPIES_KEEP_NEWEST), Some(1));
        }

        #[gpui::test]
        fn prunes_under_value(cx: &mut TestAppContext) {
            let r = committed_padded(cx);

            assert_eq!(r.copies_on_disk(), 1);
        }

        fn above_max() -> String {
            (*SafetyCopyNumber::KeepNewest.range().end() + 1).to_string()
        }

        #[rstest]
        #[case::empty(String::new())]
        #[case::zero("0".to_owned())]
        #[case::above_max(above_max())]
        #[case::word("lots".to_owned())]
        fn invalid_is_flagged(#[case] typed: String) {
            in_test_app(move |cx| {
                let r = rig(cx, &[], 3);

                r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, &typed);

                assert!(r.shown(cx, SafetyCopyNumber::KeepNewest).1);
            });
        }

        #[rstest]
        #[case::empty(String::new())]
        #[case::zero("0".to_owned())]
        #[case::above_max(above_max())]
        #[case::word("lots".to_owned())]
        fn invalid_leaves_storage_untouched(#[case] typed: String) {
            in_test_app(move |cx| {
                let r = rig(cx, &[], 3);
                let before = r.settings(cx);

                r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, &typed);
                let toasts = r.fence_with_a_real_change(cx);

                assert_eq!(
                    (
                        toasts,
                        r.stored(&SAFETY_COPIES_KEEP_NEWEST),
                        r.copies_on_disk()
                    ),
                    (1, Some(before.keep_newest), 3)
                );
            });
        }

        fn recommitted_current(cx: &mut TestAppContext) -> Rig {
            let r = rig(cx, &[], 0);
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, "");
            let current = r.settings(cx).keep_newest.to_string();
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, &current);
            r
        }

        #[gpui::test]
        fn current_value_clears_invalid_mark(cx: &mut TestAppContext) {
            let r = recommitted_current(cx);

            assert!(!r.shown(cx, SafetyCopyNumber::KeepNewest).1);
        }

        #[gpui::test]
        fn current_value_issues_no_change(cx: &mut TestAppContext) {
            let r = recommitted_current(cx);

            assert_eq!(r.fence_with_a_real_change(cx), 1);
        }
    }

    mod apply_settings {
        use super::*;

        #[gpui::test]
        fn clears_stale_invalid_mark(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 0);
            r.type_and_commit(cx, SafetyCopyNumber::DeleteAfterDays, "never");

            r.view.update(cx, |view, cx| {
                view.apply_settings(settings(SafetyCopyMode::DeleteAfterDays, 4, 12), cx);
            });

            assert_eq!(
                r.shown(cx, SafetyCopyNumber::DeleteAfterDays),
                ("12".to_owned(), false)
            );
        }
    }

    mod clean_up {
        use super::*;

        fn cleaned_with_bundle(cx: &mut TestAppContext) -> (Rig, std::path::PathBuf) {
            let r = rig(cx, &[], 3);
            let bundle = backups_dir(r.data_dir.path()).join("forge-backup-manual.forgebundle");
            std::fs::write(&bundle, b"keep").unwrap();
            r.view.update(cx, |view, cx| view.clean_up(cx));
            settle_until(cx, &r.rt, |cx| r.usage(cx).is_some_and(|u| u.count == 0));
            (r, bundle)
        }

        #[gpui::test]
        fn deletes_every_safety_copy(cx: &mut TestAppContext) {
            let (r, _bundle) = cleaned_with_bundle(cx);

            assert_eq!(r.copies_on_disk(), 0);
        }

        #[gpui::test]
        fn keeps_bundles(cx: &mut TestAppContext) {
            let (_r, bundle) = cleaned_with_bundle(cx);

            assert!(bundle.is_file());
        }

        #[gpui::test]
        fn deletes_nothing_during_transfer(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 3);
            let _running = r.exclusivity.try_acquire().unwrap();

            r.view.update(cx, |view, cx| view.clean_up(cx));

            settle_until(cx, &r.rt, |cx| {
                r.view.read_with(cx, |view, _| !view.cleaning)
            });
            assert_eq!(r.copies_on_disk(), 3);
        }
    }

    fn clean_up_blocked(cleaning: bool, usage: Option<SafetyCopyUsage>) -> bool {
        let slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let seen = std::rc::Rc::clone(&slot);
        in_test_app(move |cx| {
            let r = rig(cx, &[], 0);
            seen.set(Some(r.view.update(cx, |view, _| {
                view.cleaning = cleaning;
                view.usage = usage;
                view.clean_up_blocked()
            })));
        });
        slot.get().expect("test app ran")
    }

    mod clean_up_availability {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::stored_copies(Some(SafetyCopyUsage { count: 1, bytes: 1 }))]
        #[case::unknown_usage(None)]
        fn allowed_when_idle(#[case] usage: Option<SafetyCopyUsage>) {
            assert!(!clean_up_blocked(false, usage));
        }

        #[test]
        fn blocked_while_cleaning() {
            assert!(clean_up_blocked(
                true,
                Some(SafetyCopyUsage { count: 1, bytes: 1 })
            ));
        }

        #[test]
        fn blocked_when_nothing_stored() {
            assert!(clean_up_blocked(false, Some(SafetyCopyUsage::default())));
        }

        #[gpui::test]
        fn blocked_during_transfer(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 0);
            let _guard = r.exclusivity.try_acquire().unwrap();

            let blocked = r.view.update(cx, |view, _| {
                view.cleaning = false;
                view.usage = Some(SafetyCopyUsage { count: 1, bytes: 1 });
                view.clean_up_blocked()
            });

            assert!(blocked);
        }
    }

    mod apply_usage {
        use super::*;

        #[gpui::test]
        fn failure_shows_unknown(cx: &mut TestAppContext) {
            let r = rig(cx, &[], 1);

            r.view.update(cx, |view, cx| {
                view.apply_usage(Err(RepoFailure::operation("unreadable")), cx)
            });

            assert_eq!(r.usage(cx), None);
        }
    }

    fn measured_then_emptied(cx: &mut TestAppContext) -> Rig {
        let r = rig(cx, &[], 1);
        settle_until(cx, &r.rt, |_| {
            r.storage_backups_bytes() == Some(COPY_BYTES as u64)
        });
        for entry in std::fs::read_dir(backups_dir(r.data_dir.path())).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        r
    }

    mod sweep_finished {
        use super::*;

        #[gpui::test]
        fn remeasures_storage_after_removal(cx: &mut TestAppContext) {
            let r = measured_then_emptied(cx);

            r.view.update(cx, |view, cx| {
                view.sweep_finished(SweepOrigin::CleanUp, Ok(report(1, &[], false)), cx);
            });
            settle_until(cx, &r.rt, |_| r.storage_backups_bytes() == Some(0));

            assert_eq!(r.storage_backups_bytes(), Some(0));
        }

        #[gpui::test]
        fn keeps_storage_when_nothing_removed(cx: &mut TestAppContext) {
            let r = measured_then_emptied(cx);

            r.view.update(cx, |view, cx| {
                view.sweep_finished(SweepOrigin::CleanUp, Ok(report(0, &[], false)), cx);
            });
            settle_until(cx, &r.rt, |cx| r.usage(cx).is_some_and(|u| u.count == 0));
            settle_runtime_work(cx, &r.rt);

            assert_eq!(r.storage_backups_bytes(), Some(COPY_BYTES as u64));
        }
    }

    mod transfer_running {
        use super::*;

        fn deferred_shown(cx: &mut TestAppContext) -> bool {
            let next_start = tr!("safety_copies_change_deferred");
            cx.update(|cx| {
                cx.global::<Toasts>()
                    .items()
                    .iter()
                    .any(|toast| toast.message == next_start)
            })
        }

        fn changed(cx: &mut TestAppContext) -> (Rig, forge_transfer::TransferGuard) {
            let r = rig(cx, &[], 3);
            let running = r.exclusivity.try_acquire().unwrap();
            r.type_and_commit(cx, SafetyCopyNumber::KeepNewest, "1");
            settle_until(cx, &r.rt, deferred_shown);
            (r, running)
        }

        #[gpui::test]
        fn change_is_saved(cx: &mut TestAppContext) {
            let (r, _running) = changed(cx);

            assert_eq!(r.stored(&SAFETY_COPIES_KEEP_NEWEST), Some(1));
        }

        #[gpui::test]
        fn change_deletes_nothing(cx: &mut TestAppContext) {
            let (r, _running) = changed(cx);

            assert_eq!(r.copies_on_disk(), 3);
        }

        #[gpui::test]
        fn change_shows_deferred_notice(cx: &mut TestAppContext) {
            let (_r, _running) = changed(cx);

            assert!(deferred_shown(cx));
        }
    }
}
