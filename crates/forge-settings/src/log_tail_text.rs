use forge_components::{DateShape, ForgePalette, PaletteColor, TextTint, fmt_display};
use gpui::{FontWeight, Rgba};
use tracing::Level;

use forge_diagnostics::LogLine;

const COLUMN_GAP: &str = "  ";
const LEVEL_COLUMN_CHARS: usize = 5;

#[derive(Default)]
pub(crate) struct LogTailText {
    pub(crate) text: String,
    pub(crate) tints: Vec<TextTint>,
}

impl LogTailText {
    fn column(&mut self, value: &str, color: PaletteColor, weight: Option<FontWeight>) {
        let start = self.text.len();
        self.text.push_str(value);
        self.tints.push(TextTint {
            range: start..self.text.len(),
            color,
            weight,
        });
    }
}

pub(crate) fn log_tail_text(lines: &[LogLine]) -> LogTailText {
    let mut shown = LogTailText::default();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            shown.text.push('\n');
        }
        shown.column(
            &fmt_display(DateShape::TimeWithMillis, line.at),
            |palette| palette.text_faint,
            None,
        );
        shown.text.push_str(COLUMN_GAP);
        shown.column(
            &format!("{:<LEVEL_COLUMN_CHARS$}", line.level.as_str()),
            level_color(line.level),
            Some(FontWeight::MEDIUM),
        );
        shown.text.push_str(COLUMN_GAP);
        shown.column(&line.target, |palette| palette.brand, None);
        shown.text.push_str(COLUMN_GAP);
        shown.column(&line.message, |palette| palette.text_primary, None);
    }
    shown
}

fn level_color(level: Level) -> PaletteColor {
    if level == Level::ERROR {
        |palette: &ForgePalette| -> Rgba { palette.danger }
    } else if level == Level::WARN {
        |palette: &ForgePalette| -> Rgba { palette.warning }
    } else if level == Level::INFO {
        |palette: &ForgePalette| -> Rgba { palette.success }
    } else {
        |palette: &ForgePalette| -> Rgba { palette.text_muted }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_components::FORGE_DEFAULT;
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::*;

    const COLUMNS: usize = 4;

    fn at() -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::from_millis(1_234)
    }

    fn line(level: Level, target: &'static str, message: &str) -> LogLine {
        LogLine {
            at: at(),
            level,
            target: target.into(),
            message: message.to_owned(),
        }
    }

    fn slices(shown: &LogTailText) -> Vec<&str> {
        shown
            .tints
            .iter()
            .map(|tint| &shown.text[tint.range.clone()])
            .collect()
    }

    fn three_lines() -> LogTailText {
        log_tail_text(&[
            line(Level::INFO, "перший", "повідомлення"),
            line(Level::WARN, "second", "другий рядок"),
            line(Level::ERROR, "third", "третій"),
        ])
    }

    mod log_tail_text {
        use super::*;

        #[test]
        fn empty_without_lines() {
            let shown = log_tail_text(&[]);

            assert_eq!((shown.text.as_str(), shown.tints.len()), ("", 0));
        }

        #[test]
        fn orders_columns() {
            let shown = log_tail_text(&[line(Level::ERROR, "hyper::client", "закрито")]);
            let time = fmt_display(DateShape::TimeWithMillis, at());

            assert_eq!(shown.text, format!("{time}  ERROR  hyper::client  закрито"));
        }

        #[test]
        fn tints_each_column() {
            let shown = log_tail_text(&[line(Level::ERROR, "hyper::client", "закрито")]);
            let time = fmt_display(DateShape::TimeWithMillis, at());

            assert_eq!(
                slices(&shown),
                vec![time.as_str(), "ERROR", "hyper::client", "закрито"],
            );
        }

        #[rstest]
        #[case::error(Level::ERROR, "ERROR")]
        #[case::warn(Level::WARN, "WARN ")]
        #[case::info(Level::INFO, "INFO ")]
        #[case::debug(Level::DEBUG, "DEBUG")]
        #[case::trace(Level::TRACE, "TRACE")]
        fn pads_level_to_column_width(#[case] level: Level, #[case] column: &'static str) {
            let shown = log_tail_text(&[line(level, "probe", "m")]);

            assert_eq!(slices(&shown)[1], column);
        }

        #[rstest]
        #[case::warn(Level::WARN)]
        #[case::info(Level::INFO)]
        #[case::debug(Level::DEBUG)]
        #[case::trace(Level::TRACE)]
        fn aligns_target_column_across_levels(#[case] level: Level) {
            let reference = log_tail_text(&[line(Level::ERROR, "probe", "m")]);

            let shown = log_tail_text(&[line(level, "probe", "m")]);

            assert_eq!(shown.tints[2].range.start, reference.tints[2].range.start);
        }

        #[rstest]
        #[case::error(Level::ERROR, FORGE_DEFAULT.danger)]
        #[case::warn(Level::WARN, FORGE_DEFAULT.warning)]
        #[case::info(Level::INFO, FORGE_DEFAULT.success)]
        #[case::debug(Level::DEBUG, FORGE_DEFAULT.text_muted)]
        #[case::trace(Level::TRACE, FORGE_DEFAULT.text_muted)]
        fn weights_and_colors_only_level_by_severity(
            #[case] level: Level,
            #[case] expected: gpui::Rgba,
        ) {
            let shown = log_tail_text(&[line(level, "probe", "m")]);
            let columns: Vec<_> = shown
                .tints
                .iter()
                .map(|tint| ((tint.color)(&FORGE_DEFAULT), tint.weight))
                .collect();

            assert_eq!(
                columns,
                vec![
                    (FORGE_DEFAULT.text_faint, None),
                    (expected, Some(FontWeight::MEDIUM)),
                    (FORGE_DEFAULT.brand, None),
                    (FORGE_DEFAULT.text_primary, None),
                ],
            );
        }

        #[test]
        fn puts_each_line_on_its_own_row() {
            let shown = three_lines();

            assert_eq!(
                (shown.text.lines().count(), shown.text.ends_with('\n')),
                (3, false)
            );
        }

        #[test]
        fn tints_every_column_of_every_line() {
            let shown = three_lines();

            assert_eq!(shown.tints.len(), 3 * COLUMNS);
            assert_eq!(slices(&shown)[2 * COLUMNS - 1], "другий рядок");
        }

        #[test]
        fn keeps_tints_in_text_order() {
            let shown = three_lines();

            assert!(
                shown
                    .tints
                    .windows(2)
                    .all(|pair| pair[0].range.end <= pair[1].range.start),
                "a tint out of order is skipped when the text is painted",
            );
        }

        #[test]
        fn ends_last_tint_at_text_end() {
            let shown = three_lines();

            assert_eq!(
                shown.tints.last().map(|tint| tint.range.end),
                Some(shown.text.len()),
            );
        }
    }
}
