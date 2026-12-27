use std::mem;
use std::sync::Arc;

use crate::highlight::{HighlightSpan, Language, LineState, highlight_line};

pub(crate) struct CodeLine<P> {
    text: Arc<str>,
    start: usize,
    chars: usize,
    start_state: LineState,
    end_state: LineState,
    spans: Vec<HighlightSpan>,
    pub(crate) payload: P,
}

impl<P> CodeLine<P> {
    pub(crate) fn text(&self) -> &Arc<str> {
        &self.text
    }

    pub(crate) fn start(&self) -> usize {
        self.start
    }

    pub(crate) fn end(&self) -> usize {
        self.start + self.text.len()
    }

    pub(crate) fn chars(&self) -> usize {
        self.chars
    }

    pub(crate) fn spans(&self) -> &[HighlightSpan] {
        &self.spans
    }
}

pub(crate) struct CodeLines<P> {
    language: Language,
    source: Arc<str>,
    lines: Vec<CodeLine<P>>,
}

impl<P: Default> CodeLines<P> {
    pub(crate) fn new(language: Language) -> Self {
        let mut lines = Self {
            language,
            source: Arc::from(""),
            lines: Vec::new(),
        };
        lines.relex_all();
        lines
    }

    pub(crate) fn language(&self) -> Language {
        self.language
    }

    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }

    pub(crate) fn lines(&self) -> &[CodeLine<P>] {
        &self.lines
    }

    pub(crate) fn line(&self, index: usize) -> Option<&CodeLine<P>> {
        self.lines.get(index)
    }

    pub(crate) fn line_mut(&mut self, index: usize) -> Option<&mut CodeLine<P>> {
        self.lines.get_mut(index)
    }

    pub(crate) fn line_index_at(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|line| line.start <= offset)
            .saturating_sub(1)
    }

    pub(crate) fn reset_payloads(&mut self) {
        for line in &mut self.lines {
            line.payload = P::default();
        }
    }

    pub(crate) fn set_language(&mut self, language: Language) -> bool {
        if self.language == language {
            return false;
        }
        self.language = language;
        self.relex_all();
        true
    }

    pub(crate) fn sync(&mut self, text: &Arc<str>) -> bool {
        if Arc::ptr_eq(&self.source, text) {
            return false;
        }
        self.rebuild(text);
        true
    }

    fn rebuild(&mut self, text: &Arc<str>) {
        let new_texts: Vec<&str> = text.split('\n').collect();
        let old = mem::take(&mut self.lines);
        let old_len = old.len();
        let new_len = new_texts.len();
        let shared = old_len.min(new_len);
        let prefix = old
            .iter()
            .zip(&new_texts)
            .take_while(|(line, new)| &*line.text == **new)
            .count();
        let suffix = old
            .iter()
            .rev()
            .zip(new_texts.iter().rev())
            .take(shared - prefix)
            .take_while(|(line, new)| &*line.text == **new)
            .count();
        let relex_from = if self.language == Language::Json {
            0
        } else {
            prefix.min(old_len.saturating_sub(1))
        };
        let suffix_from = new_len - suffix;
        let old_suffix_from = old_len - suffix;

        let mut slots: Vec<Option<CodeLine<P>>> = old.into_iter().map(Some).collect();
        let mut lines: Vec<CodeLine<P>> = Vec::with_capacity(new_len);
        lines.extend(slots[..relex_from].iter_mut().filter_map(Option::take));
        let mut state = lines.last().map_or_else(
            || LineState::new(self.language),
            |line| line.end_state.clone(),
        );
        let mut start = lines.last().map_or(0, |line| line.end() + 1);

        for (index, new_text) in new_texts.iter().enumerate().skip(relex_from) {
            let counterpart = if index >= suffix_from {
                Some(index - suffix_from + old_suffix_from)
            } else if index < prefix {
                Some(index)
            } else {
                None
            };
            if index >= suffix_from
                && let Some(old_index) = counterpart
                && slots[old_index]
                    .as_ref()
                    .is_some_and(|line| line.start_state == state)
            {
                for mut line in slots[old_index..].iter_mut().filter_map(Option::take) {
                    line.start = start;
                    start = line.end() + 1;
                    lines.push(line);
                }
                break;
            }

            let has_newline = index + 1 < new_len;
            let range = start..start + new_text.len() + usize::from(has_newline);
            let (spans, next_state) = highlight_line(text, range, &state);
            let spans = trimmed(spans, new_text.len());
            let (line_text, chars, payload) = match counterpart.and_then(|ix| slots[ix].take()) {
                Some(old_line) if old_line.spans == spans => {
                    (old_line.text, old_line.chars, old_line.payload)
                }
                Some(old_line) => (old_line.text, old_line.chars, P::default()),
                None => (Arc::from(*new_text), new_text.chars().count(), P::default()),
            };
            lines.push(CodeLine {
                text: line_text,
                start,
                chars,
                start_state: state,
                end_state: next_state.clone(),
                spans,
                payload,
            });
            state = next_state;
            start += new_text.len() + 1;
        }

        self.lines = lines;
        self.source = Arc::clone(text);
    }

    fn relex_all(&mut self) {
        let source = Arc::clone(&self.source);
        self.lines.clear();
        self.rebuild(&source);
    }
}

fn trimmed(spans: Vec<HighlightSpan>, len: usize) -> Vec<HighlightSpan> {
    let mut left = len;
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if left == 0 {
            break;
        }
        let take = span.len.min(left);
        out.push(HighlightSpan {
            len: take,
            class: span.class,
        });
        left -= take;
    }
    out
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::highlight::{TokenClass, highlight};

    const HTML: Language = Language::Html;
    const CSS: Language = Language::Css;
    const JAVASCRIPT: Language = Language::JavaScript;
    const JSON: Language = Language::Json;
    const RHAI: Language = Language::Rhai;

    fn synced(language: Language, text: &str) -> CodeLines<u32> {
        let mut lines = CodeLines::new(language);
        lines.sync(&Arc::from(text));
        lines
    }

    fn mark_all(lines: &mut CodeLines<u32>) {
        for index in 0..lines.len() {
            if let Some(line) = lines.line_mut(index) {
                line.payload = u32::try_from(index).unwrap_or(u32::MAX) + 1;
            }
        }
    }

    fn payloads(lines: &CodeLines<u32>) -> Vec<u32> {
        lines.lines().iter().map(|line| line.payload).collect()
    }

    fn expand(spans: &[HighlightSpan]) -> Vec<TokenClass> {
        spans
            .iter()
            .flat_map(|span| std::iter::repeat_n(span.class, span.len))
            .collect()
    }

    fn mismatch(lines: &CodeLines<u32>, text: &str) -> Option<String> {
        let fresh = expand(&highlight(lines.language(), text));
        let mut start = 0;
        let texts: Vec<&str> = text.split('\n').collect();
        if lines.len() != texts.len() {
            return Some(format!("{} lines, expected {}", lines.len(), texts.len()));
        }
        for (index, (line, expected)) in lines.lines().iter().zip(&texts).enumerate() {
            if &**line.text() != *expected || line.start() != start {
                return Some(format!("line {index} text or start differs"));
            }
            if line.chars() != expected.chars().count() {
                return Some(format!("line {index} char count differs"));
            }
            let classes = expand(line.spans());
            if classes.as_slice() != &fresh[start..start + expected.len()] {
                return Some(format!("line {index} {expected:?} classes differ"));
            }
            start += expected.len() + 1;
        }
        None
    }

    fn assert_edit_matches_fresh(language: Language, before: &str, after: &str) {
        let mut lines = synced(language, before);
        lines.sync(&Arc::from(after));
        assert_eq!(mismatch(&lines, after), None);
    }

    #[rstest]
    #[case::js_comment_opened(
        Language::JavaScript,
        "let a = 1;\nlet b = 2;\nlet c = 3;",
        "/* let a = 1;\nlet b = 2;\nlet c = 3;"
    )]
    #[case::js_comment_removed(
        Language::JavaScript,
        "/* let a = 1;\nlet b = 2;\nlet c = 3;",
        "let a = 1;\nlet b = 2;\nlet c = 3;"
    )]
    #[case::js_comment_closed_early(
        Language::JavaScript,
        "/* a\nb\n*/ let c = 3;\nlet d = 4;",
        "/* a\nb */\n*/ let c = 3;\nlet d = 4;"
    )]
    #[case::js_template_opened(
        Language::JavaScript,
        "let a = x;\nlet b = y;\nlet c = z;",
        "let a = `x;\nlet b = y;\nlet c = z;"
    )]
    #[case::js_line_appended_after_comment(
        Language::JavaScript,
        "f(1);\n// note\ng(2);",
        "f(1);\n// note\ng(2);\nh(3);"
    )]
    #[case::css_comment_opened(
        Language::Css,
        "a { color: red; }\nb { margin: 0; }\nc { top: 1px; }",
        "a { color: red; }\n/* b { margin: 0; }\nc { top: 1px; }"
    )]
    #[case::css_block_opened(Language::Css, "a\nb\nc { top: 1px; }", "a {\nb\nc { top: 1px; }")]
    #[case::html_comment_opened(
        Language::Html,
        "<p>one</p>\n<p>two</p>\n<p>three</p>",
        "<!-- <p>one</p>\n<p>two</p>\n<p>three</p>"
    )]
    #[case::html_div_turned_script(
        Language::Html,
        "<div>\nlet a = 1;\n</div>\n<p class=\"x\">t</p>",
        "<script>\nlet a = 1;\n</script>\n<p class=\"x\">t</p>"
    )]
    #[case::html_p_turned_style(
        Language::Html,
        "<p>\na { color: red; }\n</p>",
        "<style>\na { color: red; }\n</p>"
    )]
    #[case::html_attribute_quote_opened(
        Language::Html,
        "<p a=x>t</p>\n<b c=y>u</b>",
        "<p a=\"x>t</p>\n<b c=y>u</b>"
    )]
    #[case::rhai_string_opened(
        Language::Rhai,
        "let a = 1;\nlet b = 2;",
        "let a = \"1;\nlet b = 2;"
    )]
    #[case::js_open_template_continued(Language::JavaScript, "let a = `x", "let a = `x\nb")]
    #[case::js_open_comment_continued(Language::JavaScript, "/* x", "/* x\nb")]
    #[case::css_open_string_continued(Language::Css, "a { b: \"x", "a { b: \"x\nc")]
    #[case::css_open_comment_continued(Language::Css, "/* x", "/* x\nc")]
    #[case::html_open_attribute_continued(Language::Html, "<p a=\"x", "<p a=\"x\nb")]
    #[case::html_script_open_template_continued(
        Language::Html,
        "<script>\nlet a = `x",
        "<script>\nlet a = `x\nb"
    )]
    #[case::json_colon_on_next_line(Language::Json, "{\"a\"\n1}", "{\"a\"\n: 1}")]
    #[case::json_string_opened(Language::Json, "{\"a\": 1, \n\"b\": 2}", "{\"a\": \"1,\n\"b\": 2}")]
    #[case::json_array_continued(Language::Json, "[\"a\"", "[\"a\"\n, 1]")]
    #[case::json_open_string_continued_at_end(Language::Json, "[\n\"x", "[\n\"x\n1, 2")]
    #[case::rhai_open_string_continued_at_end(
        Language::Rhai,
        "let a = \"x",
        "let a = \"x\nlet b = 2;"
    )]
    #[case::json_colon_two_lines_later(Language::Json, "{\"a\"\n\n1}", "{\"a\"\n\n: 1}")]
    fn edit_flipping_lexer_state_matches_fresh_highlight(
        #[case] language: Language,
        #[case] before: &str,
        #[case] after: &str,
    ) {
        assert_edit_matches_fresh(language, before, after);
    }

    #[rstest]
    #[case::fill_empty("", "a\nb")]
    #[case::clear("a\nb", "")]
    #[case::insert_line("a\nb\nc", "a\nx\nb\nc")]
    #[case::remove_line("a\nx\nb\nc", "a\nb\nc")]
    #[case::add_trailing_newline("a\nb\nc", "a\nb\nc\n")]
    #[case::remove_trailing_newline("a\nb\nc\n", "a\nb\nc")]
    #[case::repeat_identical_line("a\na\na", "a\na\na\na")]
    #[case::crlf_line_edit("a\r\nb\r\nc", "a\r\nb2\r\nc")]
    #[case::multibyte_line_edit(
        "\u{439}\u{43a}\n\u{1f600} x\nz",
        "\u{439}\u{43a}\n\u{1f600}\u{1f600} x\nz"
    )]
    #[case::move_blank_lines("x\n\n\n", "\n\n\nx")]
    fn structural_edit_matches_fresh_highlight(
        #[case] before: &str,
        #[case] after: &str,
        #[values(HTML, CSS, JAVASCRIPT, JSON, RHAI)] language: Language,
    ) {
        assert_edit_matches_fresh(language, before, after);
    }

    #[rstest]
    fn random_edit_sequences_stay_equal_to_fresh_highlight(
        #[values(HTML, CSS, JAVASCRIPT, JSON, RHAI)] language: Language,
    ) {
        let fragments = [
            "\n",
            "/*",
            "*/",
            "\"",
            "'",
            "`",
            "<",
            ">",
            "</script>",
            "<script>",
            "<style>",
            "</style>",
            "<!--",
            "-->",
            "{",
            "}",
            ":",
            ";",
            "//",
            "a",
            " ",
            "1",
            "\\",
            "=",
            "\u{439}",
            "\u{1f600}",
            "\t",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |bound: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(seed >> 33).unwrap_or(0) % bound.max(1)
        };
        let mut text = String::from("a\nb\nc\nd\ne\nf");
        let mut lines = synced(language, &text);
        for step in 0..600 {
            let boundaries: Vec<usize> = (0..=text.len())
                .filter(|offset| text.is_char_boundary(*offset))
                .collect();
            let from = boundaries[next(boundaries.len())];
            let to = if next(3) == 0 {
                let later: Vec<usize> = boundaries
                    .iter()
                    .copied()
                    .filter(|offset| *offset >= from && *offset <= from + 12)
                    .collect();
                later[next(later.len())]
            } else {
                from
            };
            let insert = if from != to && next(2) == 0 {
                ""
            } else {
                fragments[next(fragments.len())]
            };
            text.replace_range(from..to, insert);
            lines.sync(&Arc::from(text.as_str()));
            assert_eq!(mismatch(&lines, &text), None, "step {step} {text:?}");
        }
    }

    #[test]
    fn sync_with_same_source_reports_no_change() {
        let source: Arc<str> = Arc::from("a\nb");
        let mut lines: CodeLines<u32> = CodeLines::new(Language::JavaScript);

        let first = lines.sync(&source);
        let second = lines.sync(&source);

        assert_eq!((first, second), (true, false));
    }

    mod layout_cache {
        use super::*;

        fn payloads_after(language: Language, before: &str, after: &str) -> Vec<u32> {
            let mut lines = synced(language, before);
            mark_all(&mut lines);
            lines.sync(&Arc::from(after));
            payloads(&lines)
        }

        #[rstest]
        #[case::edit_one_line(
            Language::JavaScript,
            "let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;",
            "let a = 1;\nlet b = 22;\nlet c = 3;\nlet d = 4;",
            vec![1, 0, 3, 4]
        )]
        #[case::json_lookback_line_not_recolored(
            Language::Json,
            "{\n\"a\": 1,\n\"b\": 2\n}",
            "{\n\"a\": 1,\n\"b\": 3\n}",
            vec![1, 2, 0, 4]
        )]
        #[case::identical_new_source(Language::Html, "<p>\nx\n</p>", "<p>\nx\n</p>", vec![1, 2, 3])]
        #[case::lines_inserted_before_tail(
            Language::Css,
            "a {\ncolor: red;\n}\nb {}",
            "a {\ncolor: red;\ntop: 0;\nleft: 0;\n}\nb {}",
            vec![1, 2, 0, 0, 3, 4]
        )]
        fn keeps_unchanged_lines(
            #[case] language: Language,
            #[case] before: &str,
            #[case] after: &str,
            #[case] expected: Vec<u32>,
        ) {
            assert_eq!(payloads_after(language, before, after), expected);
        }

        #[rstest]
        #[case::json_lookback_line(Language::Json, "[\n\"a\"\n1]", "[\n\"a\"\n: 1]", vec![1, 0, 0])]
        #[case::js_tail_under_new_comment(
            Language::JavaScript,
            "let a = 1;\nlet b = 2;\n*/\nlet c = 3;",
            "/* let a = 1;\nlet b = 2;\n*/\nlet c = 3;",
            vec![0, 0, 0, 4]
        )]
        fn drops_recolored_lines(
            #[case] language: Language,
            #[case] before: &str,
            #[case] after: &str,
            #[case] expected: Vec<u32>,
        ) {
            assert_eq!(payloads_after(language, before, after), expected);
        }
    }

    mod set_language {
        use super::*;

        const TEXT: &str = "a { color: red; }\n/* x */";

        #[test]
        fn new_language_drops_every_layout() {
            let mut lines = synced(Language::JavaScript, TEXT);
            mark_all(&mut lines);

            let changed = lines.set_language(Language::Css);

            assert_eq!((changed, payloads(&lines)), (true, vec![0, 0]));
        }

        #[test]
        fn new_language_relexes() {
            let mut lines = synced(Language::JavaScript, TEXT);

            lines.set_language(Language::Css);

            assert_eq!(mismatch(&lines, TEXT), None);
        }

        #[test]
        fn current_language_keeps_layouts() {
            let mut lines = synced(Language::Css, "a {}\nb {}");
            mark_all(&mut lines);

            let changed = lines.set_language(Language::Css);

            assert_eq!((changed, payloads(&lines)), (false, vec![1, 2]));
        }
    }

    #[rstest]
    #[case::document_start(0, 0)]
    #[case::first_line_end(2, 0)]
    #[case::empty_line(3, 1)]
    #[case::last_line_start(4, 2)]
    #[case::document_end(6, 2)]
    #[case::past_end(99, 2)]
    fn line_index_at_maps_offset_to_line(#[case] offset: usize, #[case] expected: usize) {
        let lines = synced(Language::JavaScript, "ab\n\ncd");

        assert_eq!(lines.line_index_at(offset), expected);
    }

    #[test]
    fn empty_document_has_one_empty_line() {
        let lines: CodeLines<u32> = CodeLines::new(Language::Html);

        assert_eq!((lines.len(), lines.line_index_at(0)), (1, 0));
    }
}
