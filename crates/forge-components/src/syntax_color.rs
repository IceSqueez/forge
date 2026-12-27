use std::ops::Range;

use gpui::{HighlightStyle, Hsla, SharedString, StyledText};

use crate::highlight::{Language, TokenClass, highlight};
use crate::palette::ForgePalette;

pub(crate) fn token_color(language: Language, class: TokenClass, palette: &ForgePalette) -> Hsla {
    let color = match (language, class) {
        (Language::Json, TokenClass::Variable) => palette.info,
        (Language::Json, TokenClass::String) => palette.success,
        (Language::Json, TokenClass::Number) => palette.accent_peach,
        (Language::Json, TokenClass::Keyword) => palette.theme_brand,
        (_, TokenClass::Keyword) => palette.code_keyword,
        (_, TokenClass::Function) => palette.code_fn,
        (_, TokenClass::String) => palette.code_str,
        (_, TokenClass::Number) => palette.code_num,
        (_, TokenClass::Comment) => palette.code_comment,
        (_, TokenClass::Variable) => palette.code_var,
        (_, TokenClass::Plain) => palette.text_primary,
        (_, TokenClass::Punctuation) => palette.text_secondary,
    };
    color.into()
}

pub(crate) fn syntax_runs(
    language: Language,
    text: &str,
    palette: &ForgePalette,
) -> Vec<(usize, Hsla)> {
    highlight(language, text)
        .into_iter()
        .map(|span| (span.len, token_color(language, span.class, palette)))
        .collect()
}

pub type SyntaxHighlights = Vec<(Range<usize>, HighlightStyle)>;

pub fn syntax_highlights(
    language: Language,
    text: &str,
    palette: &ForgePalette,
) -> SyntaxHighlights {
    let mut offset = 0usize;
    syntax_runs(language, text, palette)
        .into_iter()
        .map(|(len, color)| {
            let start = offset;
            offset += len;
            (start..offset, HighlightStyle::from(color))
        })
        .collect()
}

pub fn highlighted_text(
    language: Language,
    text: impl Into<SharedString>,
    palette: &ForgePalette,
) -> StyledText {
    let text = text.into();
    let highlights = syntax_highlights(language, &text, palette);
    StyledText::new(text).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use gpui::Rgba;

    use crate::palette::{AccentColor, FORGE_DEFAULT, ThemeId};

    #[rstest]
    #[case::html(Language::Html)]
    #[case::css(Language::Css)]
    #[case::javascript(Language::JavaScript)]
    #[case::rhai(Language::Rhai)]
    fn code_language_paints_default_theme_design_colors(#[case] language: Language) {
        let expected = [
            (TokenClass::Keyword, 0x00c9_a6f0),
            (TokenClass::Function, 0x008b_e9fd),
            (TokenClass::String, 0x0050_fa7b),
            (TokenClass::Number, 0x00ff_66d9),
            (TokenClass::Comment, 0x006b_6884),
            (TokenClass::Variable, 0x00ff_b86c),
            (TokenClass::Plain, 0x00f0_eef8),
            (TokenClass::Punctuation, 0x00c9_c4dd),
        ]
        .map(|(class, color)| (class, Hsla::from(gpui::rgb(color))));

        let painted =
            expected.map(|(class, _)| (class, token_color(language, class, &FORGE_DEFAULT)));

        assert_eq!(painted, expected);
    }

    #[rstest]
    #[case::variable(TokenClass::Variable, |base: &ForgePalette| base.info)]
    #[case::string(TokenClass::String, |base: &ForgePalette| base.success)]
    #[case::number(TokenClass::Number, |base: &ForgePalette| base.accent_peach)]
    #[case::keyword(TokenClass::Keyword, |base: &ForgePalette| base.theme_brand)]
    #[case::plain(TokenClass::Plain, |base: &ForgePalette| base.text_primary)]
    #[case::punctuation(TokenClass::Punctuation, |base: &ForgePalette| base.text_secondary)]
    fn json_class_uses_data_viewer_color_in_every_theme_ignoring_accent(
        #[case] class: TokenClass,
        #[case] expected: fn(&ForgePalette) -> Rgba,
    ) {
        for theme in ThemeId::ALL {
            let base = theme.palette();
            for accent in AccentColor::ALL {
                assert_eq!(
                    token_color(Language::Json, class, &theme.accented_palette(accent)),
                    Hsla::from(expected(&base)),
                    "{theme:?} {accent:?}"
                );
            }
        }
    }
}
