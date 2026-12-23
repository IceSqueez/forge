use forge_components::design_rems;
use forge_components::{
    ActivePresentation, Density, FONT_XS, ForgePalette, Icon, Spacing, icon, spacing, tr,
};
use forge_types::LogLevel;
use forge_types::REDACTION_STAMP;
use gpui::{App, Rems, SharedString, div, prelude::*, px};

use crate::data_flows::diagnostic_bundle::{Bundle, RUN_HISTORY_LIMIT};

const PREVIEW_GLYPH: Rems = design_rems(15.0);
const BYTES_PER_KIB: u64 = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatementTone {
    Plain,
    Alert,
}

pub(crate) struct Statement {
    pub(crate) text: SharedString,
    pub(crate) tone: StatementTone,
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

pub(crate) fn export_statement(bundle: &Bundle, level: &LogLevel) -> Vec<Statement> {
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

pub(crate) fn statement_row(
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
