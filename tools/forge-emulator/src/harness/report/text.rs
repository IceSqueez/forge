use serde_json::Value;

pub(crate) const VALUE_CHARS: usize = 120;
pub(crate) const LISTED: usize = 5;
const CLIPPED: &str = "...";

pub(crate) fn code(text: &str) -> String {
    if text.is_empty() {
        return "` `".to_owned();
    }
    let ticks = "`".repeat(longest_backtick_run(text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

pub(crate) fn fence(language: &str, body: &str) -> String {
    let ticks = "`".repeat(longest_backtick_run(body).max(2) + 1);
    let body = body.strip_suffix('\n').unwrap_or(body);
    format!("{ticks}{language}\n{body}\n{ticks}\n")
}

pub(crate) fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

pub(crate) fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}{CLIPPED}", &text[..cut]),
        None => text.to_owned(),
    }
}

pub(crate) fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
}

pub(crate) fn compact(value: &Value, max_chars: usize) -> String {
    clip(&value.to_string(), max_chars)
}

pub(crate) fn snippet_kind(snippet: &Value) -> &str {
    snippet
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("message")
}

pub(crate) fn span_ms(ms: u64) -> String {
    if ms > 0 && ms.is_multiple_of(1000) {
        format!("{}s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

pub(crate) fn elapsed(ms: u64) -> String {
    format!("{}.{}s", ms / 1000, (ms % 1000) / 100)
}

pub(crate) fn plural(count: u64, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

pub(crate) fn code_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| code(item))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:=,@%+-".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod code_span {
        use super::*;

        #[rstest]
        #[case::plain("plain", "`plain`")]
        #[case::inner_backtick("a`b", "``a`b``")]
        #[case::edge_backticks("`edge`", "`` `edge` ``")]
        fn outgrows_inner_backticks(#[case] text: &str, #[case] expected: &str) {
            assert_eq!(code(text), expected);
        }

        #[test]
        fn renders_empty_text() {
            assert_eq!(code(""), "` `");
        }
    }

    mod fence {
        use super::*;

        #[test]
        fn outgrows_inner_fence() {
            assert_eq!(
                fence("text", "before\n````\nafter\n"),
                "`````text\nbefore\n````\nafter\n`````\n"
            );
        }
    }

    mod clip {
        use super::*;

        #[rstest]
        #[case::at_limit_kept("ab\u{e9}", "ab\u{e9}")]
        #[case::one_past_cut_on_char_boundary("ab\u{e9}d", "ab\u{e9}...")]
        fn at_limit(#[case] text: &str, #[case] expected: &str) {
            assert_eq!(clip(text, 3), expected);
        }
    }

    mod span {
        use super::*;

        #[rstest]
        #[case::zero(0, "0 ms")]
        #[case::under_second(999, "999 ms")]
        #[case::whole_second(1000, "1s")]
        #[case::just_over_second(1001, "1001 ms")]
        #[case::whole_seconds(2000, "2s")]
        fn renders(#[case] ms: u64, #[case] expected: &str) {
            assert_eq!(span_ms(ms), expected);
        }
    }

    mod shell_word {
        use super::*;

        #[rstest]
        #[case::space("/tmp/my scenarios/a.json", "'/tmp/my scenarios/a.json'")]
        #[case::single_quote("it's", "'it'\\''s'")]
        #[case::variable("$HOME", "'$HOME'")]
        fn quotes(#[case] word: &str, #[case] expected: &str) {
            assert_eq!(shell_word(word), expected);
        }

        #[rstest]
        #[case::path("/tmp/run-1/scenario.json")]
        #[case::log_directives("info,forge=debug")]
        fn leaves_plain(#[case] word: &str) {
            assert_eq!(shell_word(word), word);
        }
    }
}
