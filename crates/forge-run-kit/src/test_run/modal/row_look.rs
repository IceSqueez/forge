use super::{RowStatus, TestRunRow};
use forge_components::{ForgePalette, ROW_OFF_OPACITY, tr};
use gpui::Rgba;

pub(super) const FAIL_TINT_ALPHA: f32 = 0.09;

pub(super) struct TestRowLook {
    pub(super) mark_glyph: String,
    pub(super) mark_bg: Rgba,
    pub(super) mark_fg: Rgba,
    pub(super) label: String,
    pub(super) label_color: Rgba,
    pub(super) border: Rgba,
    pub(super) row_bg: Rgba,
    pub(super) opacity: f32,
}

impl TestRowLook {
    pub(super) fn of(row: &TestRunRow, palette: &ForgePalette) -> Self {
        let number = (row.index + 1).to_string();
        match &row.status {
            RowStatus::Queued => Self {
                mark_glyph: number,
                mark_bg: palette.surface_overlay,
                mark_fg: palette.text_faint,
                label: tr!("action_editor_test_run_status_queued"),
                label_color: palette.text_faint,
                border: palette.border_regular,
                row_bg: palette.shell,
                opacity: ROW_OFF_OPACITY,
            },
            RowStatus::Running => Self {
                mark_glyph: number,
                mark_bg: palette.brand,
                mark_fg: palette.shell,
                label: tr!("action_editor_test_run_status_running"),
                label_color: palette.brand,
                border: palette.brand,
                row_bg: palette.shell,
                opacity: 1.0,
            },
            RowStatus::Ok { ms } => Self {
                mark_glyph: "\u{2713}".to_owned(),
                mark_bg: palette.success,
                mark_fg: palette.shell,
                label: tr!(
                    "action_editor_test_run_status_ms",
                    ms = i64::try_from(*ms).unwrap_or(i64::MAX)
                ),
                label_color: palette.success,
                border: palette.border_regular,
                row_bg: palette.shell,
                opacity: 1.0,
            },
            RowStatus::Failed { .. } => Self {
                mark_glyph: "\u{00d7}".to_owned(),
                mark_bg: palette.danger,
                mark_fg: palette.shell,
                label: tr!("action_editor_test_run_status_failed"),
                label_color: palette.danger,
                border: palette.danger,
                row_bg: Rgba {
                    a: FAIL_TINT_ALPHA,
                    ..palette.danger
                },
                opacity: 1.0,
            },
            RowStatus::Skipped => Self {
                mark_glyph: number,
                mark_bg: palette.surface_overlay,
                mark_fg: palette.text_faint,
                label: tr!("action_editor_test_run_status_skipped"),
                label_color: palette.text_muted,
                border: palette.border_regular,
                row_bg: palette.shell,
                opacity: ROW_OFF_OPACITY,
            },
        }
    }
}
