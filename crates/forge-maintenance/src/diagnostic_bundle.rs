use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use forge_engine::COMMAND_LINE_TARGET;
use forge_platform_core::HealthValue;
use forge_run_kit::{
    DisclosedOutcome, DisclosedRun, DisclosedStep, DisclosedStepOutcome, DisclosedTrigger,
    DisclosedValue,
};
use forge_storage::{DataProvider, disclose_rows, load_setting_rows};
use forge_types::{INTEGRATION_DISABLED, LogLevel, SCRIPT_LOG_TARGET};
use forge_types::{REDACTION_STAMP, RehearsalKind};
use forge_ui_base::RepoFailure;
use time::OffsetDateTime;

use crate::log_archive_failure;
use forge_host::integrations::BuiltinRegistry;

pub(crate) const RUN_HISTORY_LIMIT: u32 = 25;

pub const BUNDLE_FILE_NAME: &str = "forge-diagnostics.txt";

const TOTAL_BUDGET: usize = 4 * 1024 * 1024;

const SCRIPT_SECTION_BUDGET: usize = 512 * 1024;

const FRAMING_RESERVE: usize = 4096;

const RULE: &str =
    "================================================================================";

#[derive(Debug)]
pub struct IntegrationFacts {
    id: String,
    connection: &'static str,
    limited: bool,
    version: Option<String>,
    uptime_secs: Option<u64>,
    endpoint_present: bool,
    token_expires_in_secs: Option<i64>,
    health: Vec<(String, String)>,
    quick_actions: usize,
}

#[derive(Debug)]
pub struct BundleInput {
    log_dir: PathBuf,
    level: LogLevel,
    env_overridden: bool,
    integrations: Vec<IntegrationFacts>,
    pub(crate) config: BTreeMap<String, String>,
    runs: Vec<DisclosedRun>,
}

#[derive(Debug)]
pub struct Bundle {
    pub text: String,
    pub(crate) script_lines: usize,
    pub(crate) command_lines: usize,
    pub(crate) elided_bytes: u64,
}

pub fn integration_facts(builtins: &BuiltinRegistry) -> Vec<IntegrationFacts> {
    let now = std::time::SystemTime::now();
    let mut facts: Vec<IntegrationFacts> = builtins
        .snapshot()
        .iter()
        .map(|object| IntegrationFacts {
            id: object.status.id().as_str().to_owned(),
            connection: object.status.connection().as_str(),
            limited: object.status.capability_flags().limited,
            version: object.status.version(),
            uptime_secs: object.status.uptime().map(|d| d.as_secs()),
            endpoint_present: object.status.endpoint().is_some(),
            token_expires_in_secs: object.status.token_expiry().map(|at| {
                match at.duration_since(now) {
                    Ok(left) => i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
                    Err(past) => -(past.duration().as_secs() as i64),
                }
            }),
            health: object
                .health
                .metrics()
                .iter()
                .map(|metric| (metric.id.to_string(), health_shape(&metric.value)))
                .collect(),
            quick_actions: object.quick.actions().len(),
        })
        .collect();
    facts.sort_by(|a, b| a.id.cmp(&b.id));
    facts
}

fn health_shape(value: &HealthValue) -> String {
    match value {
        HealthValue::Status { active, .. } => format!("status(active={active})"),
        HealthValue::Text { .. } => "text".to_owned(),
        HealthValue::Pair { .. } => "pair".to_owned(),
        HealthValue::Ratio { used, total, .. } => format!("ratio({used}/{total})"),
        HealthValue::Count { value } => format!("count({value})"),
    }
}

pub fn log_dir() -> PathBuf {
    forge_ui_base::app_paths().logs_dir()
}

pub async fn gather_input(
    backend: Arc<dyn DataProvider>,
    integrations: Vec<IntegrationFacts>,
    level: LogLevel,
    env_overridden: bool,
) -> Result<BundleInput, RepoFailure> {
    let history = backend.history_repo();
    let settings = backend.settings_repo();
    let stored = load_setting_rows(settings.as_ref())
        .await
        .map_err(RepoFailure::from)?;
    let runs = history
        .recent(RUN_HISTORY_LIMIT)
        .await
        .map_err(RepoFailure::from)?;
    Ok(BundleInput {
        log_dir: log_dir(),
        level,
        env_overridden,
        integrations,
        config: disclose_rows(&stored),
        runs: runs.iter().map(DisclosedRun::from).collect(),
    })
}

pub fn assemble(input: &BundleInput) -> Result<Bundle, RepoFailure> {
    let mut out = String::new();
    write_header(&mut out, input);
    write_integrations(&mut out, &input.integrations);
    write_config(&mut out, &input.config);
    write_runs(&mut out, &input.runs);

    let room = TOTAL_BUDGET
        .saturating_sub(out.len())
        .saturating_sub(FRAMING_RESERVE);
    let corpus =
        forge_diagnostics::log_corpus(&input.log_dir, room).map_err(log_archive_failure)?;
    let command_lines = corpus
        .text
        .lines()
        .filter(|line| forge_diagnostics::log_line_target(line) == Some(COMMAND_LINE_TARGET))
        .count();
    let (script, rest) = split_script_lines(&corpus.text);
    let script_lines = script.lines().count();
    let (script, script_elided) = keep_newest_lines(script, SCRIPT_SECTION_BUDGET);

    write_script_section(&mut out, &script, script_lines, script_elided);
    write_corpus_section(&mut out, &rest, &corpus);

    Ok(Bundle {
        text: out,
        script_lines,
        command_lines,
        elided_bytes: corpus.elided_bytes + script_elided,
    })
}

fn split_script_lines(corpus: &str) -> (String, String) {
    let mut script = String::new();
    let mut rest = String::new();
    for line in corpus.lines() {
        let sink = if forge_diagnostics::log_line_target(line) == Some(SCRIPT_LOG_TARGET) {
            &mut script
        } else {
            &mut rest
        };
        sink.push_str(line);
        sink.push('\n');
    }
    (script, rest)
}

fn keep_newest_lines(text: String, budget: usize) -> (String, u64) {
    if text.len() <= budget {
        return (text, 0);
    }
    let start = forge_diagnostics::line_start_at_or_after(&text, text.len() - budget);
    (text[start..].to_owned(), start as u64)
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_header(out: &mut String, input: &BundleInput) {
    let level_source = if input.env_overridden {
        "RUST_LOG"
    } else {
        "settings"
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let _ = write!(
        out,
        "{RULE}\nforge diagnostic bundle\n{RULE}\n\
         version    : {}\n\
         os / arch  : {} / {}\n\
         build      : {profile}\n\
         log level  : {} (from {level_source})\n\
         generated  : {}\n\
         redaction  : a value shown as `{REDACTION_STAMP} len=N>` or `{REDACTION_STAMP}>` was withheld on purpose - \
         it is a redaction, not a truncated or failed read.\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        forge_storage::log_level_as_str(&input.level),
        stamp_time(OffsetDateTime::now_utc()),
    );
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_integrations(out: &mut String, facts: &[IntegrationFacts]) {
    section(out, "integrations");
    out.push_str(
        "(state only - no account name, channel name, endpoint or host value appears here)\n",
    );
    if facts.is_empty() {
        out.push_str("none installed\n");
        return;
    }
    for fact in facts {
        let _ = writeln!(
            out,
            "{:<12} state={:<13} capability={:<8} version={:<10} uptime={:<10} endpoint={:<6} token={:<16} quick_actions={}",
            fact.id,
            fact.connection,
            if fact.limited { "limited" } else { "full" },
            fact.version.as_deref().unwrap_or("-"),
            fact.uptime_secs
                .map_or_else(|| "-".to_owned(), |s| format!("{s}s")),
            if fact.endpoint_present {
                "set"
            } else {
                "unset"
            },
            fact.token_expires_in_secs
                .map_or_else(|| "none".to_owned(), |s| format!("expires_in={s}s")),
            fact.quick_actions,
        );
        if !fact.health.is_empty() {
            let metrics: Vec<String> = fact
                .health
                .iter()
                .map(|(label, shape)| format!("{label}={shape}"))
                .collect();
            let _ = writeln!(out, "  health: {}", metrics.join(" | "));
        }
    }
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_config(out: &mut String, config: &BTreeMap<String, String>) {
    section(out, "configuration");
    out.push_str(
        "(default-deny: a key with no disclosure class is absent entirely; `set` / `unset` means \
         the value exists but cannot be shown)\n",
    );
    if config.is_empty() {
        out.push_str("nothing disclosable\n");
        return;
    }
    for (key, value) in config {
        let _ = writeln!(out, "{key:<40} = {value}");
    }
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_runs(out: &mut String, runs: &[DisclosedRun]) {
    section(out, "run history");
    out.push_str(
        "(newest first; every string is its length only - no interpolated value appears here)\n",
    );
    if runs.is_empty() {
        out.push_str("no runs recorded\n");
        return;
    }
    for run in runs {
        let duration = run
            .completed_at
            .map(|at| (at - run.started_at).whole_milliseconds());
        let _ = writeln!(
            out,
            "\nrun action={} trigger={} started={} duration={} outcome={}",
            run.action_id,
            trigger_shape(&run.trigger),
            stamp_time(run.started_at),
            duration.map_or_else(|| "-".to_owned(), |ms| format!("{ms}ms")),
            outcome_shape(&run.outcome),
        );
        if !run.arguments.is_empty() {
            let _ = writeln!(out, "  args: {}", values_shape(&run.arguments));
        }
        for step in &run.steps {
            write_step(out, step);
        }
    }
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_step(out: &mut String, step: &DisclosedStep) {
    let _ = writeln!(
        out,
        "  step {:<4} {:<28} {:>7}ms {}",
        step.index
            .map_or_else(|| "-".to_owned(), |index| index.to_string()),
        step.kind,
        step.duration_ms,
        step_outcome_shape(&step.outcome),
    );
    if !step.args_in.is_empty() {
        let _ = writeln!(out, "    in  {{ {} }}", values_shape(&step.args_in));
    }
    if !step.produced.is_empty() {
        let _ = writeln!(out, "    out {{ {} }}", values_shape(&step.produced));
    }
}

fn values_shape(values: &BTreeMap<String, DisclosedValue>) -> String {
    values
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("  ")
}

fn trigger_shape(trigger: &DisclosedTrigger) -> String {
    match trigger {
        DisclosedTrigger::Event {
            event_id,
            trigger_kind,
        } => format!(
            "event({event_id}, kind={})",
            trigger_kind.as_deref().unwrap_or("-")
        ),
        DisclosedTrigger::QuickAction {
            builtin_id,
            label_chars,
        } => format!("quick_action({builtin_id}, label {REDACTION_STAMP} len={label_chars}>)"),
        DisclosedTrigger::Scheduled {
            event_id,
            scheduled_run_id,
        } => format!("scheduled({event_id}, run={scheduled_run_id})"),
        DisclosedTrigger::Rehearsal {
            event_id,
            trigger_kind,
            rehearsal,
        } => format!(
            "{}({event_id}, kind={})",
            rehearsal_shape(*rehearsal),
            trigger_kind.as_deref().unwrap_or("-")
        ),
    }
}

fn rehearsal_shape(rehearsal: RehearsalKind) -> &'static str {
    match rehearsal {
        RehearsalKind::TestRun => "test_run",
        RehearsalKind::Replay => "replay",
    }
}

fn outcome_shape(outcome: &DisclosedOutcome) -> String {
    match outcome {
        DisclosedOutcome::Success => "success".to_owned(),
        DisclosedOutcome::Cancelled => "cancelled".to_owned(),
        DisclosedOutcome::Failed { reason_chars } => {
            format!("failed(reason {REDACTION_STAMP} len={reason_chars}>)")
        }
    }
}

fn step_outcome_shape(outcome: &DisclosedStepOutcome) -> String {
    match outcome {
        DisclosedStepOutcome::Success => "success".to_owned(),
        DisclosedStepOutcome::Failed { reason_chars } => {
            format!("failed(reason {REDACTION_STAMP} len={reason_chars}>)")
        }
        DisclosedStepOutcome::Skipped { reason_chars } => {
            format!("skipped(reason {REDACTION_STAMP} len={reason_chars}>)")
        }
        DisclosedStepOutcome::IntegrationDisabled(integration) => {
            format!("failed({INTEGRATION_DISABLED}: {integration})")
        }
    }
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn write_script_section(out: &mut String, script: &str, total_lines: usize, elided: u64) {
    section(out, &format!("user script log ({total_lines} lines)"));
    out.push_str(
        "(written by the log step in your own actions and scripts - forge did not choose this \
         text; it is grouped here so you can read it before publishing)\n",
    );
    if elided > 0 {
        let _ = writeln!(
            out,
            "({elided} older bytes of this section did not fit and were left out)"
        );
    }
    if script.is_empty() {
        out.push_str("no script log lines\n");
        return;
    }
    out.push_str(script);
}

fn write_corpus_section(out: &mut String, rest: &str, corpus: &forge_diagnostics::LogCorpus) {
    section(
        out,
        &format!(
            "log ({} files, {} older bytes left out)",
            corpus.files_kept, corpus.elided_bytes
        ),
    );
    out.push_str("(script log lines were lifted into the section above)\n");
    if rest.is_empty() {
        out.push_str("no log lines\n");
        return;
    }
    out.push_str(rest);
}

#[expect(
    clippy::let_underscore_must_use,
    reason = "writing to a String cannot fail"
)]
fn section(out: &mut String, title: &str) {
    let _ = write!(out, "\n{RULE}\n-- {title}\n{RULE}\n");
}

fn stamp_time(at: OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
    )
}
