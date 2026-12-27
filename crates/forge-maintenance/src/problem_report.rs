use forge_components::STICKY_TOAST;
use forge_components::design_rems;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_audio::stored_output_device;
use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, Density, FONT_SM, FONT_XS, ForgePalette, Icon, ModalSize, PushToast,
    Spacing, ToastAction, ToastKind, card, ghost_button, modal, overlay, primary_button, spacing,
    tr,
};
use forge_storage::settings::core_settings::AUDIO_OUTPUT_DEVICE_ID;
use forge_storage::{
    DEFAULT_DIAGNOSTIC_LOG_LEVEL, DataProvider, diagnostic_log_level, read_setting,
};
use forge_types::LogLevel;
use gpui::{
    AbsoluteLength, AnyElement, App, AsyncApp, ClickEvent, Context, Entity, Rems, Window, div,
    prelude::*,
};
use time::OffsetDateTime;
use tokio::runtime::Handle;

use crate::REPO_URL;
use crate::bundle_preview::{export_statement, statement_row};
use crate::diagnostic_bundle::{self, BUNDLE_FILE_NAME, Bundle};
use crate::read_window_facts;
use forge_diagnostics::CrashRecord;
use forge_diagnostics::{
    CRASH_REPORT_FILE_NAME, ISSUE_URL_MAX_BYTES, IssueForm, SYSTEM_INFO_FILE_NAME,
};
use forge_diagnostics::{HostFacts, InfoField, SystemInfo, WindowFacts};
use forge_host::BuiltinRegistry;
use forge_ui_base::RepoFailure;
use forge_ui_base::{detached, open_path};

const REPORT_FOLDER_PREFIX: &str = "report-";
const FIRST_COLLISION_SUFFIX: u32 = 2;
const LAST_COLLISION_SUFFIX: u32 = 99;
const PREVIEW_WIDTH: Rems = design_rems(600.0);
const ISSUE_TEXT_MAX_HEIGHT: Rems = design_rems(220.0);

#[derive(Debug)]
pub enum ReportSubject {
    Crash(Box<CrashRecord>),
    Problem,
}

impl ReportSubject {
    fn crash(&self) -> Option<&CrashRecord> {
        match self {
            ReportSubject::Crash(record) => Some(record),
            ReportSubject::Problem => None,
        }
    }
}

struct ReportDraft {
    subject: ReportSubject,
    bundle: Bundle,
    level: LogLevel,
    system_info: String,
    form: IssueForm,
}

impl ReportDraft {
    fn new(subject: ReportSubject, bundle: Bundle, level: LogLevel, info: &SystemInfo) -> Self {
        let system_info = info.to_report_text();
        let form = match &subject {
            ReportSubject::Crash(record) => IssueForm::crash(record, &system_info),
            ReportSubject::Problem => IssueForm::problem(
                info.value(InfoField::Forge).unwrap_or_default(),
                &system_info,
            ),
        }
        .fitted(REPO_URL, ISSUE_URL_MAX_BYTES);
        Self {
            subject,
            bundle,
            level,
            system_info,
            form,
        }
    }
}

enum ReportStage {
    Idle,
    Preparing,
    Previewing {
        draft: Box<ReportDraft>,
        saving: bool,
    },
}

pub struct ProblemReport {
    backend: Arc<dyn DataProvider>,
    builtins: BuiltinRegistry,
    rt_handle: Handle,
    stage: ReportStage,
}

impl ProblemReport {
    pub fn new(
        backend: Arc<dyn DataProvider>,
        builtins: BuiltinRegistry,
        rt_handle: Handle,
    ) -> Self {
        Self {
            backend,
            builtins,
            rt_handle,
            stage: ReportStage::Idle,
        }
    }

    pub fn is_busy(&self) -> bool {
        !matches!(self.stage, ReportStage::Idle)
    }

    pub fn start(&mut self, subject: ReportSubject, window: &Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.stage = ReportStage::Preparing;
        let window_facts = read_window_facts(window, cx);
        let backend = Arc::clone(&self.backend);
        let integrations = diagnostic_bundle::integration_facts(&self.builtins);
        let env_overridden = forge_diagnostics::log_level_env_overridden();
        forge_ui_base::run_async(
            &self.rt_handle,
            gather(backend, integrations, env_overridden),
            move |this, gathered, cx| this.finish_preparing(subject, window_facts, gathered, cx),
            cx,
        );
        cx.notify();
    }

    fn finish_preparing(
        &mut self,
        subject: ReportSubject,
        window_facts: WindowFacts,
        gathered: Result<Gathered, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        match gathered {
            Ok(Gathered {
                bundle,
                host,
                level,
            }) => {
                let info = SystemInfo::assemble(window_facts, host);
                forge_diagnostics::remember_system_info(info.to_report_text());
                let draft = ReportDraft::new(subject, bundle, level, &info);
                self.stage = ReportStage::Previewing {
                    draft: Box::new(draft),
                    saving: false,
                };
            }
            Err(error) => {
                self.stage = ReportStage::Idle;
                cx.push_toast(
                    ToastKind::Error,
                    tr!("problem_report_prepare_failed", error = error.text()),
                );
                self.reoffer_crash(subject, cx);
            }
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let stage = std::mem::replace(&mut self.stage, ReportStage::Idle);
        match stage {
            ReportStage::Previewing {
                saving: true,
                draft,
            } => {
                self.stage = ReportStage::Previewing {
                    draft,
                    saving: true,
                };
                return;
            }
            ReportStage::Previewing { draft, .. } => self.reoffer_crash(draft.subject, cx),
            ReportStage::Idle | ReportStage::Preparing => {}
        }
        cx.notify();
    }

    fn reoffer_crash(&self, subject: ReportSubject, cx: &mut Context<Self>) {
        if let ReportSubject::Crash(pending) = subject {
            raise_crash_toast(*pending, cx.entity(), self.rt_handle.clone(), cx);
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let ReportStage::Previewing { draft, saving } = &mut self.stage else {
            return;
        };
        if *saving {
            return;
        }
        *saving = true;
        let contents = ReportFolderContents {
            bundle_text: draft.bundle.text.clone(),
            system_info: draft.system_info.clone(),
            crash_text: draft.subject.crash().map(CrashRecord::to_text),
        };
        let reports_dir = forge_ui_base::app_paths().problem_reports_dir();
        let folder_name = report_folder_name(OffsetDateTime::now_utc());
        forge_ui_base::run_blocking(
            &self.rt_handle,
            move || write_report_folder(&reports_dir.join(folder_name), &contents),
            |this, written, cx| this.finish_saving(written, cx),
            cx,
        );
        cx.notify();
    }

    fn finish_saving(&mut self, written: io::Result<PathBuf>, cx: &mut Context<Self>) {
        let stage = std::mem::replace(&mut self.stage, ReportStage::Idle);
        let ReportStage::Previewing { draft, .. } = stage else {
            return;
        };
        match written {
            Ok(folder) => {
                let url = draft.form.url(REPO_URL);
                tracing::info!(bytes = url.len(), "opening the prefilled issue page");
                cx.reveal_path(&folder);
                detached(&self.rt_handle, "open the issue page", open_path(url));
                if draft.subject.crash().is_some() {
                    mark_crashes_handled(&self.rt_handle);
                }
                cx.push_toast_full(
                    ToastKind::Success,
                    tr!("problem_report_saved"),
                    None,
                    None,
                    STICKY_TOAST,
                );
            }
            Err(error) => {
                tracing::warn!(error = %error, "problem report files could not be written");
                cx.push_toast(
                    ToastKind::Error,
                    tr!(
                        "problem_report_save_failed",
                        error = RepoFailure::from(error).text()
                    ),
                );
                self.reoffer_crash(draft.subject, cx);
            }
        }
        cx.notify();
    }

    fn preview(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ReportStage::Previewing { draft, saving } = &self.stage else {
            return None;
        };
        let crash = draft.subject.crash().is_some();
        let (title, lead) = if crash {
            (
                tr!("problem_report_crash_title"),
                tr!("problem_report_crash_lead"),
            )
        } else {
            (tr!("problem_report_title"), tr!("problem_report_lead"))
        };

        let body = Self::preview_body(draft, lead, palette, density, cx);
        let footer = Self::preview_footer(*saving, palette, density, cx);

        let card = modal(title, body, palette)
            .header_icon(
                Icon::Bug,
                if crash { palette.danger } else { palette.brand },
            )
            .size(ModalSize::Lg)
            .width(PREVIEW_WIDTH)
            .footer(footer)
            .on_close(
                "problem-report-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let weak = cx.entity().downgrade();
        Some(
            overlay(card, palette)
                .on_dismiss("problem-report-dismiss", move |_window, cx| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel(cx));
                })
                .into_any_element(),
        )
    }

    fn preview_body(
        draft: &ReportDraft,
        lead: String,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> gpui::Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .child(paragraph(lead, palette.text_primary, FONT_SM, cx))
            .child(paragraph(
                tr!("problem_report_files_note"),
                palette.text_secondary,
                FONT_XS,
                cx,
            ));
        for note in export_statement(&draft.bundle, &draft.level) {
            body = body.child(statement_row(note, palette, density, cx));
        }
        body = body
            .child(paragraph(
                tr!("problem_report_issue_note"),
                palette.text_secondary,
                FONT_XS,
                cx,
            ))
            .child(
                card(
                    div()
                        .id("problem-report-issue-text")
                        .max_h(ISSUE_TEXT_MAX_HEIGHT)
                        .overflow_y_revealing_focus()
                        .font_family(cx.mono_family())
                        .text_size(FONT_XS)
                        .text_color(palette.text_secondary)
                        .child(draft.form.preview_text()),
                    palette,
                )
                .full_width(),
            );
        body
    }

    fn preview_footer(
        saving: bool,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(spacing(Spacing::Xs, density))
            .child(
                ghost_button(tr!("common_cancel"), palette)
                    .density(density)
                    .disabled(saving)
                    .on_click(
                        "problem-report-cancel",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
                    ),
            )
            .child(
                primary_button(tr!("problem_report_confirm"), palette)
                    .density(density)
                    .busy(saving)
                    .on_click(
                        "problem-report-confirm",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
                    ),
            )
    }
}

impl Render for ProblemReport {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        match self.preview(&palette, density, cx) {
            Some(preview) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(preview)
                .into_any_element(),
            None => div().into_any_element(),
        }
    }
}

fn paragraph(
    text: String,
    color: gpui::Rgba,
    size: impl Into<AbsoluteLength>,
    cx: &App,
) -> impl IntoElement {
    div()
        .font_family(cx.body_family())
        .text_size(size)
        .text_color(color)
        .child(text)
}

struct Gathered {
    bundle: Bundle,
    host: HostFacts,
    level: LogLevel,
}

async fn gather(
    backend: Arc<dyn DataProvider>,
    integrations: Vec<diagnostic_bundle::IntegrationFacts>,
    env_overridden: bool,
) -> Result<Gathered, RepoFailure> {
    let settings = backend.settings_repo();
    let level = diagnostic_log_level(settings.as_ref())
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "diagnostic log level unreadable for the report");
            DEFAULT_DIAGNOSTIC_LOG_LEVEL
        });
    let speech_preference = read_setting(settings.as_ref(), &AUDIO_OUTPUT_DEVICE_ID)
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "speech output device unreadable for the report");
        })
        .ok()
        .map(stored_output_device);
    let input =
        diagnostic_bundle::gather_input(backend, integrations, level.clone(), env_overridden)
            .await?;
    let data_dir = forge_ui_base::app_paths().data_dir();
    tokio::task::spawn_blocking(move || {
        let host = HostFacts::collect(&data_dir, speech_preference);
        let mut bundle = diagnostic_bundle::assemble(&input)?;
        bundle.text = host.identity.scrub(&bundle.text);
        Ok(Gathered {
            bundle,
            host,
            level,
        })
    })
    .await
    .map_err(RepoFailure::from)?
}

struct ReportFolderContents {
    bundle_text: String,
    system_info: String,
    crash_text: Option<String>,
}

fn report_folder_name(now: OffsetDateTime) -> String {
    format!(
        "{REPORT_FOLDER_PREFIX}{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn claim_report_folder(folder: &Path) -> io::Result<PathBuf> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut claimed = folder.to_path_buf();
    let mut attempt = FIRST_COLLISION_SUFFIX;
    loop {
        match fs::create_dir(&claimed) {
            Ok(()) => return Ok(claimed),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && claimed.is_dir() => {
                if attempt > LAST_COLLISION_SUFFIX {
                    return Err(error);
                }
                let mut name = folder.as_os_str().to_owned();
                name.push(format!("-{attempt}"));
                claimed = PathBuf::from(name);
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

fn write_report_folder(folder: &Path, contents: &ReportFolderContents) -> io::Result<PathBuf> {
    let folder = claim_report_folder(folder)?;
    let folder = folder.as_path();
    fs::write(folder.join(BUNDLE_FILE_NAME), &contents.bundle_text)?;
    fs::write(folder.join(SYSTEM_INFO_FILE_NAME), &contents.system_info)?;
    if let Some(crash_text) = &contents.crash_text {
        fs::write(folder.join(CRASH_REPORT_FILE_NAME), crash_text)?;
    }
    Ok(folder.to_path_buf())
}

fn mark_crashes_handled(rt_handle: &Handle) {
    let crashes_dir = forge_ui_base::app_paths().crashes_dir();
    let process_id = std::process::id();
    rt_handle.spawn_blocking(move || {
        if let Err(error) = forge_diagnostics::mark_crashes_handled(&crashes_dir, process_id) {
            tracing::warn!(error = %error, "crash files could not be marked handled");
        }
    });
}

pub fn start_crash_notice(cx: &mut AsyncApp, report: Entity<ProblemReport>, rt_handle: Handle) {
    let crashes_dir = forge_ui_base::app_paths().crashes_dir();
    let process_id = std::process::id();
    let pending = rt_handle
        .spawn_blocking(move || forge_diagnostics::latest_pending_crash(&crashes_dir, process_id));
    cx.spawn(async move |cx| {
        let pending = match pending.await {
            Ok(Some(pending)) => pending,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "pending crash lookup stopped");
                return;
            }
        };
        tracing::info!(crashed_at = %pending.occurred_at_utc, "unreported crash found");
        cx.update(|cx| raise_crash_toast(pending, report, rt_handle, cx));
    })
    .detach();
}

fn raise_crash_toast(
    pending: CrashRecord,
    report: Entity<ProblemReport>,
    rt_handle: Handle,
    cx: &mut App,
) {
    let report_action =
        ToastAction::new(tr!("crash_notice_report"), move |window, cx: &mut App| {
            let subject = ReportSubject::Crash(Box::new(pending.clone()));
            report.update(cx, |report, cx| report.start(subject, window, cx));
        });
    let dismiss_action = ToastAction::new(
        tr!("crash_notice_dismiss"),
        move |_window, _cx: &mut App| {
            mark_crashes_handled(&rt_handle);
        },
    );
    cx.push_toast_with_secondary(
        ToastKind::Error,
        tr!("crash_notice"),
        Some(Icon::Bug),
        report_action,
        dismiss_action,
        STICKY_TOAST,
    );
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use forge_types::LogLevel;
    use time::{Date, Month, OffsetDateTime, Time};

    use super::{
        ReportDraft, ReportFolderContents, ReportSubject, SYSTEM_INFO_FILE_NAME,
        report_folder_name, write_report_folder,
    };
    use crate::REPO_URL;
    use crate::diagnostic_bundle::{BUNDLE_FILE_NAME, Bundle};
    use forge_diagnostics::CrashRecord;
    use forge_diagnostics::test_support::issue_version;
    use forge_diagnostics::{CRASH_REPORT_FILE_NAME, ISSUE_URL_MAX_BYTES};
    use forge_diagnostics::{HostFacts, IdentityScrubber, SystemInfo, WindowFacts};

    fn contents(crash_text: Option<&str>) -> ReportFolderContents {
        ReportFolderContents {
            bundle_text: "bundle".to_owned(),
            system_info: "OS: Arch Linux".to_owned(),
            crash_text: crash_text.map(str::to_owned),
        }
    }

    fn system_info() -> SystemInfo {
        SystemInfo {
            forge_version: "0.6.2".to_owned(),
            build_commit: "abc1234".to_owned(),
            release_build: true,
            window: WindowFacts {
                gpu: None,
                displays: Vec::new(),
                scale_factor: None,
            },
            host: HostFacts {
                install: None,
                os_name: None,
                os_version: None,
                kernel: None,
                cpu_model: None,
                logical_cores: None,
                total_memory_bytes: None,
                audio_outputs: None,
                data_dir_bytes: None,
                identity: IdentityScrubber::default(),
            },
        }
    }

    fn bundle() -> Bundle {
        Bundle {
            text: "bundle".to_owned(),
            script_lines: 0,
            command_lines: 0,
            elided_bytes: 0,
        }
    }

    fn sorted_names(folder: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    mod report_folder_name {
        use super::*;

        #[test]
        fn zero_padded_utc_timestamp() {
            let now = OffsetDateTime::new_utc(
                Date::from_calendar_date(2026, Month::January, 2).unwrap(),
                Time::from_hms(3, 4, 5).unwrap(),
            );

            assert_eq!(report_folder_name(now), "report-20260102-030405");
        }
    }

    mod write_report_folder {
        use super::*;

        fn expected_names(names: &[&str]) -> Vec<String> {
            let mut expected: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            expected.sort();
            expected
        }

        #[test]
        fn returns_requested_folder_when_free() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("reports").join("report-1");

            let written = write_report_folder(&folder, &contents(None)).unwrap();

            assert_eq!(written, folder);
        }

        #[test]
        fn crash_writes_crash_text() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("report-1");

            write_report_folder(&folder, &contents(Some("crash text"))).unwrap();

            assert_eq!(
                fs::read_to_string(folder.join(CRASH_REPORT_FILE_NAME)).unwrap(),
                "crash text"
            );
        }

        #[test]
        fn crash_holds_three_files() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("report-1");

            write_report_folder(&folder, &contents(Some("crash text"))).unwrap();

            assert_eq!(
                sorted_names(&folder),
                expected_names(&[
                    BUNDLE_FILE_NAME,
                    CRASH_REPORT_FILE_NAME,
                    SYSTEM_INFO_FILE_NAME
                ])
            );
        }

        #[test]
        fn problem_omits_crash_text() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("report-1");

            write_report_folder(&folder, &contents(None)).unwrap();

            assert_eq!(
                sorted_names(&folder),
                expected_names(&[BUNDLE_FILE_NAME, SYSTEM_INFO_FILE_NAME])
            );
        }

        #[test]
        fn suffixes_same_second_reports() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("report-1");

            let written: Vec<PathBuf> = ["first", "second", "third"]
                .into_iter()
                .map(|text| write_report_folder(&folder, &contents(Some(text))).unwrap())
                .collect();

            assert_eq!(
                written,
                vec![
                    folder.clone(),
                    temp.path().join("report-1-2"),
                    temp.path().join("report-1-3")
                ]
            );
        }

        #[test]
        fn keeps_first_report_when_same_second_follows() {
            let temp = tempfile::tempdir().unwrap();
            let folder = temp.path().join("report-1");
            write_report_folder(&folder, &contents(Some("first"))).unwrap();

            write_report_folder(&folder, &contents(Some("second"))).unwrap();

            assert_eq!(
                fs::read_to_string(folder.join(CRASH_REPORT_FILE_NAME)).unwrap(),
                "first"
            );
        }

        #[test]
        fn fails_when_path_is_file() {
            let temp = tempfile::tempdir().unwrap();
            let blocked: PathBuf = temp.path().join("report-1");
            fs::write(&blocked, "not a folder").unwrap();

            assert!(write_report_folder(&blocked, &contents(None)).is_err());
        }
    }

    mod report_draft {
        use super::*;

        #[test]
        fn fits_oversized_crash_backtrace_into_issue_url() {
            let backtrace = (0..2000)
                .map(|frame| format!("{frame:>4}: forge::module_{frame}::function_{frame}"))
                .collect::<Vec<_>>()
                .join("\n");
            let pending = CrashRecord {
                message: "boom".to_owned(),
                location: None,
                thread: None,
                backtrace,
                forge_version: "0.6.2".to_owned(),
                build_commit: "abc1234".to_owned(),
                occurred_at_utc: "2026-10-16T10:00:00Z".to_owned(),
                process_id: 7,
                system_info: None,
            };
            let draft = ReportDraft::new(
                ReportSubject::Crash(Box::new(pending)),
                bundle(),
                LogLevel::Info,
                &system_info(),
            );
            assert!(draft.form.url(REPO_URL).len() <= ISSUE_URL_MAX_BYTES);
        }

        #[test]
        fn prefills_running_version_for_problem() {
            let draft = ReportDraft::new(
                ReportSubject::Problem,
                bundle(),
                LogLevel::Info,
                &system_info(),
            );
            assert_eq!(issue_version(&draft.form), Some("v0.6.2 (abc1234)"));
        }
    }
}
