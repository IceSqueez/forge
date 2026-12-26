use forge_components::design_rems;
use forge_components::{
    ActivePresentation, Density, FONT_XS, ForgePalette, Icon, Spacing, icon, spacing, tr,
};
use forge_types::LogLevel;
use forge_types::REDACTION_STAMP;
use gpui::{App, Rems, SharedString, div, prelude::*, px};

use crate::diagnostic_bundle::{Bundle, RUN_HISTORY_LIMIT};

const PREVIEW_GLYPH: Rems = design_rems(15.0);
const BYTES_PER_KIB: u64 = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatementTone {
    Plain,
    Alert,
}

pub struct Statement {
    pub text: SharedString,
    pub tone: StatementTone,
}

fn plain(text: impl Into<SharedString>) -> Statement {
    Statement {
        text: text.into(),
        tone: StatementTone::Plain,
    }
}

fn alert(text: impl Into<SharedString>) -> Statement {
    Statement {
        text: text.into(),
        tone: StatementTone::Alert,
    }
}

fn kib(bytes: u64) -> i64 {
    i64::try_from(bytes.div_ceil(BYTES_PER_KIB)).unwrap_or(i64::MAX)
}

pub fn export_statement(bundle: &Bundle, level: &LogLevel) -> Vec<Statement> {
    let mut notes = vec![
        plain(tr!(
            "settings_diagnostics_export_preview_includes",
            runs = i64::from(RUN_HISTORY_LIMIT)
        )),
        plain(tr!(
            "settings_diagnostics_export_preview_excludes",
            stamp = REDACTION_STAMP
        )),
        plain(tr!("settings_diagnostics_export_preview_lengths")),
    ];

    notes.push(if bundle.script_lines == 0 {
        plain(tr!("settings_diagnostics_export_preview_script_none"))
    } else {
        alert(tr!(
            "settings_diagnostics_export_preview_script",
            count = i64::try_from(bundle.script_lines).unwrap_or(i64::MAX)
        ))
    });

    if bundle.command_lines > 0 {
        notes.push(alert(tr!(
            "settings_diagnostics_export_preview_trace",
            count = i64::try_from(bundle.command_lines).unwrap_or(i64::MAX)
        )));
    } else if *level == LogLevel::Trace {
        notes.push(alert(tr!("settings_diagnostics_export_preview_trace_none")));
    }

    notes.push(plain(tr!(
        "settings_diagnostics_export_preview_size",
        size = kib(bundle.text.len() as u64)
    )));
    if bundle.elided_bytes > 0 {
        notes.push(plain(tr!(
            "settings_diagnostics_export_preview_elided",
            size = kib(bundle.elided_bytes)
        )));
    }
    notes
}

pub fn statement_row(
    note: Statement,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement + use<> {
    let (glyph, tint, text_color) = match note.tone {
        StatementTone::Plain => (Icon::Check, palette.text_faint, palette.text_secondary),
        StatementTone::Alert => (Icon::AlertTriangle, palette.warning, palette.text_primary),
    };
    div()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Xs, density))
        .child(div().flex_none().child(icon(glyph, PREVIEW_GLYPH, tint)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(text_color)
                .child(note.text),
        )
}

#[cfg(test)]
mod tests {
    use forge_diagnostics::SELECTABLE_LOG_LEVELS;
    use forge_types::LogLevel;

    use super::{StatementTone, export_statement};
    use crate::diagnostic_bundle::Bundle;

    const TRACE_NOTE: &str = "settings_diagnostics_export_preview_trace";
    const TRACE_NONE_NOTE: &str = "settings_diagnostics_export_preview_trace_none";
    const SCRIPT_NOTE: &str = "settings_diagnostics_export_preview_script";
    const SCRIPT_NONE_NOTE: &str = "settings_diagnostics_export_preview_script_none";
    const ELIDED_NOTE: &str = "settings_diagnostics_export_preview_elided";

    fn bundle(script_lines: usize, command_lines: usize, elided_bytes: u64) -> Bundle {
        Bundle {
            text: "x".repeat(2048),
            script_lines,
            command_lines,
            elided_bytes,
        }
    }

    fn notes(bundle: &Bundle, level: &LogLevel) -> Vec<(String, bool)> {
        export_statement(bundle, level)
            .into_iter()
            .map(|note| (note.text.to_string(), note.tone == StatementTone::Alert))
            .collect()
    }

    fn note_keys(bundle: &Bundle, level: &LogLevel) -> Vec<String> {
        notes(bundle, level)
            .into_iter()
            .map(|(key, _)| key)
            .collect()
    }

    #[test]
    fn the_command_line_warning_follows_the_bundle_contents_not_the_active_level() {
        for level in SELECTABLE_LOG_LEVELS {
            assert!(
                note_keys(&bundle(0, 3, 0), &level).contains(&TRACE_NOTE.to_owned()),
                "a bundle carrying command lines must warn at level {level:?}",
            );
            assert!(
                !note_keys(&bundle(0, 0, 0), &level).contains(&TRACE_NOTE.to_owned()),
                "a bundle with no command lines must not claim it carries them at {level:?}",
            );
        }
    }

    #[test]
    fn a_trace_level_bundle_with_no_matched_command_still_explains_what_trace_records() {
        assert!(
            note_keys(&bundle(0, 0, 0), &LogLevel::Trace).contains(&TRACE_NONE_NOTE.to_owned()),
        );

        for level in SELECTABLE_LOG_LEVELS
            .into_iter()
            .filter(|l| *l != LogLevel::Trace)
        {
            assert!(
                !note_keys(&bundle(0, 0, 0), &level).contains(&TRACE_NONE_NOTE.to_owned()),
                "level {level:?} must not explain trace behaviour it is not running at",
            );
        }
        assert!(
            !note_keys(&bundle(0, 2, 0), &LogLevel::Trace).contains(&TRACE_NONE_NOTE.to_owned()),
            "the no-match wording must give way to the real count",
        );
    }

    #[test]
    fn the_command_line_warning_is_an_alert_and_the_no_match_explanation_is_too() {
        for (bundle, key) in [
            (bundle(0, 1, 0), TRACE_NOTE),
            (bundle(0, 0, 0), TRACE_NONE_NOTE),
        ] {
            let alerted = notes(&bundle, &LogLevel::Trace)
                .into_iter()
                .find(|(note, _)| note == key)
                .map(|(_, alert)| alert);
            assert_eq!(alerted, Some(true), "{key} must be styled as an alert");
        }
    }

    #[test]
    fn the_script_note_switches_on_the_script_line_count() {
        for (count, expected, other, alert) in [
            (0usize, SCRIPT_NONE_NOTE, SCRIPT_NOTE, false),
            (1, SCRIPT_NOTE, SCRIPT_NONE_NOTE, true),
            (900, SCRIPT_NOTE, SCRIPT_NONE_NOTE, true),
        ] {
            let notes = notes(&bundle(count, 0, 0), &LogLevel::Info);
            assert!(
                notes.contains(&(expected.to_owned(), alert)),
                "{count} script lines must state {expected} as alert={alert}: {notes:?}",
            );
            assert!(
                !notes.iter().any(|(key, _)| key == other),
                "{count} script lines must not also state {other}",
            );
        }
    }

    #[test]
    fn the_elided_note_appears_only_when_bytes_were_left_out() {
        assert!(!note_keys(&bundle(0, 0, 0), &LogLevel::Info).contains(&ELIDED_NOTE.to_owned()));
        assert!(note_keys(&bundle(0, 0, 1), &LogLevel::Info).contains(&ELIDED_NOTE.to_owned()));
    }
}
