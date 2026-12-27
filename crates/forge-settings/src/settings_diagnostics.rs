use forge_components::design_rems;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{
    ActivePresentation, ConfirmTone, Density, FONT_SM, FONT_XS, ForgePalette, Icon, ModalSize,
    Spacing, TextArea, ToastKind, card, confirm_modal, field_hint, ghost_button,
    ghost_button_with_icon, icon, modal, overlay, primary_button, segment, segmented, setting_row,
    spacing, tr,
};
use forge_storage::{
    DEFAULT_DIAGNOSTIC_LOG_LEVEL, DataProvider, diagnostic_log_level, set_diagnostic_log_level,
};
use forge_types::LogLevel;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Pixels, Rems, SharedString, Window, div,
    prelude::*, px,
};

use crate::boot_warnings::boot_warning_message;
use crate::log_tail_text::log_tail_text;
use crate::settings_pane_header::SettingsPaneHeader;
use forge_components::PushToast;
use forge_diagnostics::{LogLine, LogTail};
use forge_host::BootWarnings;
use forge_host::BuiltinRegistry;
use forge_maintenance::log_archive_failure;
use forge_maintenance::{BUNDLE_FILE_NAME, Bundle, export_statement, statement_row};
use forge_transfer::ScheduledBackupHandle;
use forge_ui_base::DesktopError;
use forge_ui_base::Loadable;
use forge_ui_base::PresenceGate;
use forge_ui_base::RepoFailure;
use forge_ui_base::SettingsSection;
use forge_ui_base::{LoadNotice, NoticeWidth, load_notice};

const TAIL_REFRESH: Duration = Duration::from_secs(2);
const TAIL_MAX_HEIGHT: Rems = design_rems(320.0);
const TAIL_LINE_HEIGHT: Rems = design_rems(20.0);
const FOLLOW_SLACK: Pixels = px(24.0);
const NOTE_GLYPH: Rems = design_rems(14.0);
const PREVIEW_WIDTH: Rems = design_rems(600.0);

type LevelApplier = Rc<dyn Fn(&LogLevel) -> bool>;

pub(crate) struct SettingsDiagnosticsView {
    tail: LogTail,
    backend: Arc<dyn DataProvider>,
    builtins: BuiltinRegistry,
    rt_handle: tokio::runtime::Handle,
    lines: Vec<LogLine>,
    shown_tail_revision: Option<u64>,
    tail_text: Entity<TextArea>,
    tail_paused: bool,
    level: LogLevel,
    level_load: Loadable<()>,
    level_picked: bool,
    env_overridden: bool,
    apply_level: LevelApplier,
    active: bool,
    clear_pending: bool,
    clearing: bool,
    preparing_export: bool,
    pending_export: Option<Bundle>,
    storage_changes: Option<ScheduledBackupHandle>,
    boot_warnings: BootWarnings,
}

impl SettingsDiagnosticsView {
    pub(crate) fn new(
        tail: LogTail,
        backend: Arc<dyn DataProvider>,
        builtins: BuiltinRegistry,
        rt_handle: tokio::runtime::Handle,
        initial_active: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::spawn_refresher(cx);
        let tail_text = cx.new(|cx| {
            TextArea::new(SharedString::default(), cx)
                .mono()
                .read_only()
                .plain()
                .with_line_height(TAIL_LINE_HEIGHT)
                .with_height(TAIL_MAX_HEIGHT)
        });
        let mut view = Self {
            tail,
            backend,
            builtins,
            rt_handle,
            lines: Vec::new(),
            shown_tail_revision: None,
            tail_text,
            tail_paused: false,
            level: DEFAULT_DIAGNOSTIC_LOG_LEVEL,
            level_load: Loadable::Loading,
            level_picked: false,
            env_overridden: forge_diagnostics::log_level_env_overridden(),
            apply_level: Rc::new(forge_diagnostics::apply_log_level),
            active: initial_active,
            clear_pending: false,
            clearing: false,
            preparing_export: false,
            pending_export: None,
            storage_changes: None,
            boot_warnings: BootWarnings::default(),
        };
        view.load_level(cx);
        if initial_active {
            view.refresh(cx);
        }
        view
    }

    #[must_use]
    pub(crate) fn with_storage_changes(mut self, scheduled: ScheduledBackupHandle) -> Self {
        self.storage_changes = Some(scheduled);
        self
    }

    #[cfg(test)]
    #[must_use]
    fn with_level_applier(mut self, apply_level: LevelApplier) -> Self {
        self.apply_level = apply_level;
        self
    }

    #[must_use]
    pub(crate) fn with_boot_warnings(mut self, warnings: BootWarnings) -> Self {
        self.boot_warnings = warnings;
        self
    }

    fn load_level(&mut self, cx: &mut Context<Self>) {
        self.level_load = Loadable::Loading;
        let repo = self.backend.settings_repo();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                diagnostic_log_level(repo.as_ref())
                    .await
                    .map_err(RepoFailure::from)
            },
            |this, result, cx| {
                match result {
                    Ok(level) => {
                        this.level_load = Loadable::Loaded(());
                        if !this.level_picked {
                            this.level = level;
                        }
                    }
                    Err(message) => {
                        tracing::warn!(error = %message, "could not read the diagnostics log level");
                        this.level_load = Loadable::Failed(message);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn select_level(&mut self, level: LogLevel, cx: &mut Context<Self>) {
        if self.env_overridden || self.level == level {
            return;
        }
        if !(self.apply_level)(&level) {
            cx.push_toast(
                ToastKind::Error,
                tr!("settings_diagnostics_level_apply_failed"),
            );
            return;
        }
        let previous = std::mem::replace(&mut self.level, level.clone());
        self.level_picked = true;
        let repo = self.backend.settings_repo();
        forge_ui_base::optimistic(
            &self.rt_handle,
            "diagnostics log level",
            previous,
            async move { set_diagnostic_log_level(repo.as_ref(), &level).await },
            |this, previous, _, cx| {
                (this.apply_level)(&previous);
                this.level = previous;
                cx.push_toast(ToastKind::Error, tr!("settings_persist_failed"));
            },
            cx,
        );
        cx.notify();
    }

    pub(crate) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.refresh(cx);
        }
    }

    fn spawn_refresher(cx: &mut Context<Self>) {
        let mut presence = PresenceGate::of(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TAIL_REFRESH).await;
                presence.until_visible().await;
                let alive = this.update(cx, |this, cx| {
                    if this.active {
                        this.refresh(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let revision = self.tail.revision();
        if self.shown_tail_revision == Some(revision) {
            return;
        }
        if self.tail_text.read(cx).selection_in_progress() {
            if !self.tail_paused {
                self.tail_paused = true;
                cx.notify();
            }
            return;
        }
        self.shown_tail_revision = Some(revision);
        self.lines = self.tail.snapshot();
        self.show_lines(cx);
    }

    fn show_lines(&mut self, cx: &mut Context<Self>) {
        let shown = log_tail_text(&self.lines);
        let pad = spacing(Spacing::Sm, cx.density());
        let content = TAIL_LINE_HEIGHT * self.lines.len() as f32 + pad + pad;
        let height = if content.0 > TAIL_MAX_HEIGHT.0 {
            TAIL_MAX_HEIGHT
        } else {
            content
        };
        self.tail_paused = false;
        self.tail_text.update(cx, |text, cx| {
            let follow = text.is_near_end(FOLLOW_SLACK);
            text.set_height(height, cx);
            text.set_tinted_content(shown.text, shown.tints, cx);
            if follow {
                text.scroll_to_end(cx);
            }
        });
        cx.notify();
    }

    fn log_dir() -> std::path::PathBuf {
        forge_maintenance::bundle_log_dir()
    }

    fn open_log_dir(&mut self, cx: &mut Context<Self>) {
        cx.reveal_path(&Self::log_dir());
    }

    fn prepare_export(&mut self, cx: &mut Context<Self>) {
        if self.preparing_export || self.pending_export.is_some() {
            return;
        }
        self.preparing_export = true;

        let backend = Arc::clone(&self.backend);
        let integrations = forge_maintenance::integration_facts(&self.builtins);
        let level = self.level.clone();
        let env_overridden = self.env_overridden;

        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let input = forge_maintenance::gather_bundle_input(
                    backend,
                    integrations,
                    level,
                    env_overridden,
                )
                .await?;
                tokio::task::spawn_blocking(move || forge_maintenance::assemble_bundle(&input))
                    .await
                    .map_err(RepoFailure::from)?
            },
            |this, result: Result<Bundle, RepoFailure>, cx| {
                this.preparing_export = false;
                match result {
                    Ok(bundle) => this.pending_export = Some(bundle),
                    Err(e) => cx.push_toast(
                        ToastKind::Error,
                        tr!("settings_diagnostics_export_failed", error = e.text()),
                    ),
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn cancel_export(&mut self, cx: &mut Context<Self>) {
        self.pending_export = None;
        cx.notify();
    }

    fn write_export(&mut self, cx: &mut Context<Self>) {
        let Some(bundle) = self.pending_export.take() else {
            return;
        };
        let text = bundle.text;
        let filter_name = tr!("settings_diagnostics_export_filter_text");
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let filter = forge_ui_base::DialogFilter {
                    name: filter_name,
                    extensions: vec!["txt"],
                };
                let Some(path) =
                    forge_ui_base::save_file(Some(filter), Some(BUNDLE_FILE_NAME.to_owned())).await
                else {
                    return Ok(None);
                };
                tokio::fs::write(&path, text).await?;
                Ok::<_, DesktopError>(Some(path))
            },
            |_this, result, cx| match result {
                Ok(None) => {}
                Ok(Some(path)) => {
                    let path = path.display().to_string();
                    cx.push_toast(
                        ToastKind::Success,
                        tr!("settings_diagnostics_exported", path = path.as_str()),
                    );
                }
                Err(error) => {
                    tracing::warn!(error = %error, "diagnostic export failed");
                    let shown = error.user_message();
                    cx.push_toast(
                        ToastKind::Error,
                        tr!("settings_diagnostics_export_failed", error = shown.as_str()),
                    );
                }
            },
            cx,
        );
        cx.notify();
    }

    fn request_clear(&mut self, cx: &mut Context<Self>) {
        self.clear_pending = true;
        cx.notify();
    }

    fn cancel_clear(&mut self, cx: &mut Context<Self>) {
        self.clear_pending = false;
        cx.notify();
    }

    fn clear_logs(&mut self, cx: &mut Context<Self>) {
        if self.clearing {
            return;
        }
        self.clear_pending = false;
        self.clearing = true;
        let dir = Self::log_dir();
        forge_ui_base::run_blocking(
            &self.rt_handle,
            move || forge_diagnostics::clear_log_archive(&dir).map_err(log_archive_failure),
            |this, result, cx| {
                this.clearing = false;
                match result {
                    Ok(()) => {
                        this.tail.clear();
                        this.lines.clear();
                        this.show_lines(cx);
                        if let Some(scheduled) = &this.storage_changes {
                            scheduled.storage_changed();
                        }
                        cx.push_toast(ToastKind::Success, tr!("settings_diagnostics_cleared"));
                    }
                    Err(e) => cx.push_toast(
                        ToastKind::Error,
                        tr!("settings_diagnostics_clear_failed", error = e.text()),
                    ),
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn actions(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(
                ghost_button_with_icon(
                    Icon::FolderOpen,
                    tr!("settings_diagnostics_open_log_dir"),
                    palette,
                )
                .density(density)
                .on_click(
                    "settings-diagnostics-open",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.open_log_dir(cx)),
                ),
            )
            .child(
                ghost_button_with_icon(
                    Icon::Download,
                    tr!("settings_diagnostics_export_bundle"),
                    palette,
                )
                .density(density)
                .busy(self.preparing_export)
                .on_click(
                    "settings-diagnostics-export",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.prepare_export(cx)),
                ),
            )
            .child(
                ghost_button_with_icon(
                    Icon::Trash,
                    tr!("settings_diagnostics_clear_logs"),
                    palette,
                )
                .density(density)
                .ink(palette.danger)
                .busy(self.clearing)
                .on_click(
                    "settings-diagnostics-clear",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.request_clear(cx)),
                ),
            )
    }

    fn boot_warnings_card(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<impl IntoElement + use<>> {
        if self.boot_warnings.is_empty() {
            return None;
        }
        let rows = self.boot_warnings.iter().map(|warning| {
            div()
                .flex()
                .items_start()
                .gap(spacing(Spacing::Xxs, density))
                .child(div().flex_none().child(icon(
                    Icon::AlertTriangle,
                    NOTE_GLYPH,
                    palette.warning,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(FONT_XS)
                        .text_color(palette.text_primary)
                        .child(boot_warning_message(warning)),
                )
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(field_hint(tr!("boot_warnings_card_intro"), palette, cx))
            .children(rows);
        Some(card(body, palette).full_width())
    }

    fn level_card(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let segments = forge_diagnostics::SELECTABLE_LOG_LEVELS
            .iter()
            .map(|level| {
                let choice = level.clone();
                segment(
                    SharedString::from(format!("settings-diagnostics-level-{}", level_key(level))),
                    tr!(level_label_key(level)),
                    self.level == *level,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_level(choice.clone(), cx)
                    }),
                )
                .disabled(self.env_overridden || !self.level_load.is_loaded())
            })
            .collect();

        let hint = if self.env_overridden {
            tr!("settings_diagnostics_level_env_locked")
        } else {
            tr!("settings_diagnostics_level_hint")
        };

        let level_failure = matches!(self.level_load, Loadable::Failed(_))
            .then(|| {
                load_notice(
                    &self.level_load,
                    LoadNotice {
                        id: "settings-diagnostics-level-load",
                        loading: tr!("settings_diagnostics_level_loading"),
                        width: NoticeWidth::Pane,
                    },
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.load_level(cx);
                        cx.notify();
                    }),
                    palette,
                    density,
                    cx,
                )
            })
            .flatten();

        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .children(level_failure)
            .child(setting_row(
                tr!("settings_diagnostics_level_label"),
                Some(hint.into()),
                segmented(segments, palette),
                palette,
                density,
            ))
            .child(note_row(
                tr!("settings_diagnostics_level_env_hatch"),
                palette,
                density,
                cx,
            ))
            .child(note_row(
                tr!("settings_diagnostics_level_targets"),
                palette,
                density,
                cx,
            ));

        card(body, palette).full_width()
    }

    fn tail_body(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let pad = spacing(Spacing::Sm, density);
        if self.lines.is_empty() {
            return div()
                .p(pad)
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(tr!("settings_diagnostics_tail_empty"))
                .into_any_element();
        }

        let paused = self.tail_paused.then(|| {
            div().px(pad).pb(pad).child(field_hint(
                tr!("settings_diagnostics_tail_paused"),
                palette,
                cx,
            ))
        });
        div()
            .child(self.tail_text.clone())
            .children(paused)
            .into_any_element()
    }

    fn export_overlay(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let bundle = self.pending_export.as_ref()?;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .text_color(palette.text_primary)
                    .child(tr!("settings_diagnostics_export_preview_lead")),
            );
        for note in export_statement(bundle, &self.level) {
            body = body.child(statement_row(note, palette, density, cx));
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(spacing(Spacing::Xs, density))
            .child(
                ghost_button(tr!("common_cancel"), palette)
                    .density(density)
                    .on_click(
                        "settings-diagnostics-export-cancel",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_export(cx)),
                    ),
            )
            .child(
                primary_button(tr!("settings_diagnostics_export_preview_confirm"), palette)
                    .density(density)
                    .on_click(
                        "settings-diagnostics-export-confirm",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.write_export(cx)),
                    ),
            );

        let card = modal(
            tr!("settings_diagnostics_export_preview_title"),
            body,
            palette,
        )
        .header_icon(Icon::Download, palette.brand)
        .size(ModalSize::Lg)
        .width(PREVIEW_WIDTH)
        .footer(footer)
        .on_close(
            "settings-diagnostics-export-close",
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_export(cx)),
        );

        let weak = cx.entity().downgrade();
        Some(
            overlay(card, palette)
                .on_dismiss("settings-diagnostics-export-dismiss", move |_window, cx| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel_export(cx));
                })
                .into_any_element(),
        )
    }

    fn clear_overlay(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.clear_pending {
            return None;
        }

        let modal = confirm_modal(
            tr!("settings_diagnostics_clear_confirm_title"),
            tr!("settings_diagnostics_clear_confirm_body"),
            ConfirmTone::Destructive,
            palette,
        )
        .esc_hint(tr!("widget_confirm_esc_to_cancel"))
        .on_cancel(
            "settings-diagnostics-clear-cancel",
            tr!("common_cancel"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_clear(cx)),
        )
        .on_confirm(
            "settings-diagnostics-clear-confirm",
            tr!("settings_diagnostics_clear_confirm_action"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.clear_logs(cx)),
        );

        let weak = cx.entity().downgrade();
        Some(
            overlay(modal, palette)
                .on_dismiss("settings-diagnostics-clear-dismiss", move |_window, cx| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel_clear(cx));
                })
                .into_any_element(),
        )
    }
}

impl Render for SettingsDiagnosticsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .children(self.boot_warnings_card(&palette, density, cx))
            .child(self.level_card(&palette, density, cx))
            .child(self.actions(&palette, density, cx))
            .child(
                card(self.tail_body(&palette, density, cx), &palette)
                    .padding(px(0.0))
                    .full_width(),
            );

        div()
            .flex()
            .flex_col()
            .child(
                SettingsPaneHeader::new(SettingsSection::Diagnostics)
                    .subtitle(tr!("settings_diagnostics_subtitle")),
            )
            .child(body)
            .children(self.clear_overlay(&palette, cx))
            .children(self.export_overlay(&palette, density, cx))
    }
}

fn level_key(level: &LogLevel) -> &'static str {
    forge_storage::log_level_as_str(level)
}

fn level_label_key(level: &LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "settings_diagnostics_level_trace",
        LogLevel::Debug => "settings_diagnostics_level_debug",
        LogLevel::Info => "settings_diagnostics_level_info",
        LogLevel::Warn => "settings_diagnostics_level_warn",
        LogLevel::Error => "settings_diagnostics_level_error",
    }
}

fn note_row(
    text: impl Into<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Xxs, density))
        .child(
            div()
                .flex_none()
                .child(icon(Icon::InfoCircle, NOTE_GLYPH, palette.info)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(field_hint(text.into(), palette, cx)),
        )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{LogLevel, level_label_key};
    use crate::test_support::in_test_app;
    use forge_diagnostics::SELECTABLE_LOG_LEVELS;

    mod level_label_key {
        use super::*;

        #[rstest]
        #[case::en("en")]
        #[case::uk("uk")]
        fn defined_for_every_level(#[case] locale: &'static str) {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("locales")
                .join(locale)
                .join("settings.ftl");
            let catalog = std::fs::read_to_string(&path).unwrap();
            let missing: Vec<String> = SELECTABLE_LOG_LEVELS
                .into_iter()
                .map(|level| level_label_key(&level).to_owned())
                .filter(|key| {
                    let definition = format!("{key} = ");
                    !catalog.lines().any(|line| line.starts_with(&definition))
                })
                .collect();

            assert_eq!(missing, Vec::<String>::new());
        }
    }

    struct LevelRig {
        rt: tokio::runtime::Runtime,
        backend: std::sync::Arc<forge_host::test_support::TestBackend>,
        writes: tokio::sync::mpsc::UnboundedReceiver<crate::test_support::SettingWrite>,
        view: gpui::Entity<super::SettingsDiagnosticsView>,
    }

    fn mount_with_stored(stored: LogLevel, cx: &mut gpui::TestAppContext) -> LevelRig {
        mount_applying(stored, std::rc::Rc::new(|_| true), cx)
    }

    fn mount_applying(
        stored: LogLevel,
        apply_level: super::LevelApplier,
        cx: &mut gpui::TestAppContext,
    ) -> LevelRig {
        use gpui::AppContext as _;

        crate::test_support::install_presentation(cx);
        cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
        let rt = crate::test_support::runtime();
        let (backend, mut writes) = crate::test_support::test_backend();
        rt.block_on(forge_storage::set_diagnostic_log_level(
            backend.settings_repo().as_ref(),
            &stored,
        ))
        .unwrap();
        while writes.try_recv().is_ok() {}
        let view = cx.update(|cx| {
            cx.new(|cx| {
                super::SettingsDiagnosticsView::new(
                    forge_diagnostics::LogTail::default(),
                    backend.clone() as std::sync::Arc<dyn forge_storage::DataProvider>,
                    forge_host::BuiltinRegistry::default(),
                    rt.handle().clone(),
                    false,
                    cx,
                )
                .with_level_applier(apply_level)
            })
        });
        LevelRig {
            rt,
            backend,
            writes,
            view,
        }
    }

    impl LevelRig {
        fn settle(&self, cx: &mut gpui::TestAppContext) {
            crate::test_support::settle_runtime_work(cx, &self.rt);
        }

        fn level(&self, cx: &mut gpui::TestAppContext) -> LogLevel {
            self.view.read_with(cx, |view, _| view.level.clone())
        }
    }

    fn recording_applier() -> (
        std::rc::Rc<std::cell::RefCell<Vec<LogLevel>>>,
        super::LevelApplier,
    ) {
        let applied = std::rc::Rc::<std::cell::RefCell<Vec<LogLevel>>>::default();
        let recorded = std::rc::Rc::clone(&applied);
        let apply: super::LevelApplier = std::rc::Rc::new(move |level: &LogLevel| {
            recorded.borrow_mut().push(level.clone());
            true
        });
        (applied, apply)
    }

    fn selected_trace(rig: &LevelRig, cx: &mut gpui::TestAppContext) {
        rig.settle(cx);
        rig.view
            .update(cx, |view, cx| view.select_level(LogLevel::Trace, cx));
        rig.settle(cx);
    }

    fn unapplied_trace(cx: &mut gpui::TestAppContext) -> LevelRig {
        let rig = mount_applying(LogLevel::Debug, std::rc::Rc::new(|_| false), cx);
        selected_trace(&rig, cx);
        rig
    }

    type Applied = std::rc::Rc<std::cell::RefCell<Vec<LogLevel>>>;

    fn applied_trace(cx: &mut gpui::TestAppContext) -> (LevelRig, Applied) {
        let (applied, apply) = recording_applier();
        let rig = mount_applying(LogLevel::Debug, apply, cx);
        selected_trace(&rig, cx);
        (rig, applied)
    }

    fn unpersisted_trace(cx: &mut gpui::TestAppContext) -> (LevelRig, Applied) {
        let (applied, apply) = recording_applier();
        let rig = mount_applying(LogLevel::Debug, apply, cx);
        rig.settle(cx);
        rig.backend
            .fail_writes(forge_storage::settings::core_settings::DIAGNOSTICS_LOG_LEVEL.name());
        selected_trace(&rig, cx);
        (rig, applied)
    }

    fn error_toasts(cx: &mut gpui::TestAppContext) -> usize {
        cx.update(|cx| crate::test_support::error_toasts(cx))
    }

    mod select_level {
        use super::*;

        #[gpui::test]
        fn unapplied_level_is_not_shown(cx: &mut gpui::TestAppContext) {
            let rig = unapplied_trace(cx);

            assert_eq!(rig.level(cx), LogLevel::Debug);
        }

        #[gpui::test]
        fn unapplied_level_is_not_persisted(cx: &mut gpui::TestAppContext) {
            let mut rig = unapplied_trace(cx);

            assert!(rig.writes.try_recv().is_err());
        }

        #[gpui::test]
        fn unapplied_level_shows_error_toast(cx: &mut gpui::TestAppContext) {
            let _rig = unapplied_trace(cx);

            assert_eq!(error_toasts(cx), 1);
        }

        #[gpui::test]
        fn applied_level_is_shown(cx: &mut gpui::TestAppContext) {
            let (rig, _applied) = applied_trace(cx);

            assert_eq!(rig.level(cx), LogLevel::Trace);
        }

        #[gpui::test]
        fn applied_level_is_persisted(cx: &mut gpui::TestAppContext) {
            let (mut rig, _applied) = applied_trace(cx);

            assert!(rig.writes.try_recv().is_ok());
        }

        #[gpui::test]
        fn applied_level_reaches_filter_once(cx: &mut gpui::TestAppContext) {
            let (_rig, applied) = applied_trace(cx);

            assert_eq!(applied.borrow().clone(), vec![LogLevel::Trace]);
        }

        #[gpui::test]
        fn persist_failure_rolls_back_screen(cx: &mut gpui::TestAppContext) {
            let (rig, _applied) = unpersisted_trace(cx);

            assert_eq!(rig.level(cx), LogLevel::Debug);
        }

        #[gpui::test]
        fn persist_failure_rolls_back_filter(cx: &mut gpui::TestAppContext) {
            let (_rig, applied) = unpersisted_trace(cx);

            assert_eq!(
                applied.borrow().clone(),
                vec![LogLevel::Trace, LogLevel::Debug]
            );
        }

        #[gpui::test]
        fn persist_failure_shows_error_toast(cx: &mut gpui::TestAppContext) {
            let _rig = unpersisted_trace(cx);

            assert_eq!(error_toasts(cx), 1);
        }
    }

    mod load_level {
        use super::*;

        #[gpui::test]
        fn keeps_user_pick(cx: &mut gpui::TestAppContext) {
            let rig = mount_with_stored(LogLevel::Debug, cx);
            rig.view.update(cx, |view, _| {
                view.level = LogLevel::Error;
                view.level_picked = true;
            });

            rig.settle(cx);

            assert_eq!(rig.level(cx), LogLevel::Error);
        }

        #[gpui::test]
        fn shows_stored_level(cx: &mut gpui::TestAppContext) {
            let rig = mount_with_stored(LogLevel::Warn, cx);

            rig.settle(cx);

            assert_eq!(rig.level(cx), LogLevel::Warn);
        }
    }

    mod boot_warnings_card {
        use forge_host::{BootWarning, BootWarnings};

        use super::*;

        fn degraded() -> BootWarnings {
            let mut warnings = BootWarnings::default();
            warnings.record(BootWarning::Queues);
            warnings
        }

        #[rstest]
        #[case::clean_boot(BootWarnings::default(), false)]
        #[case::degraded_boot(degraded(), true)]
        fn shown_only_after_recorded_problem(
            #[case] warnings: BootWarnings,
            #[case] expected: bool,
        ) {
            in_test_app(move |cx| {
                let rig = mount_with_stored(LogLevel::Warn, cx);
                rig.view.update(cx, |view, _| view.boot_warnings = warnings);

                let shown = rig.view.read_with(cx, |view, cx| {
                    view.boot_warnings_card(
                        &forge_components::FORGE_DEFAULT,
                        forge_components::Density::Cozy,
                        cx,
                    )
                    .is_some()
                });

                assert_eq!(shown, expected);
            });
        }
    }
}
