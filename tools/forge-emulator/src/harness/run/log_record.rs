use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRecord {
    pub file: PathBuf,
    pub level: String,
    pub target: String,
    pub message: String,
    pub fields: BTreeMap<String, String>,
    pub line: String,
}

impl LogRecord {
    pub fn parse(file: PathBuf, line: &str) -> Option<Self> {
        let mut words = line.split(' ').filter(|word| !word.is_empty());
        let _timestamp = words.next()?;
        let level = words.next()?;
        if !is_level(level) {
            return None;
        }
        let after_level = line.split_once(level)?.1;
        let (target, message_and_fields) = split_target(after_level)?;
        Some(Self {
            file,
            level: level.to_owned(),
            target: target.to_owned(),
            message: message_before_fields(message_and_fields).to_owned(),
            fields: trailing_fields(message_and_fields),
            line: line.to_owned(),
        })
    }

    pub fn has_fields(&self, expected: &BTreeMap<String, String>) -> bool {
        expected
            .iter()
            .all(|(key, value)| self.fields.get(key) == Some(value))
    }
}

fn message_before_fields(text: &str) -> &str {
    let is_field_start = |word: &str| {
        word.find('=').is_some_and(|at| {
            at > 0
                && word[..at]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let cut = text
        .match_indices(' ')
        .map(|(index, _)| index)
        .find(|index| is_field_start(&text[*index + 1..]));
    text[..cut.unwrap_or(text.len())].trim()
}

fn is_level(word: &str) -> bool {
    matches!(word, "TRACE" | "DEBUG" | "INFO" | "WARN" | "ERROR")
}

fn is_target(word: &str) -> bool {
    !word.is_empty()
        && word.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

fn split_target(rest: &str) -> Option<(&str, &str)> {
    let mut offset = 0;
    for word in rest.split(' ') {
        let end = offset + word.len();
        if let Some(target) = word.strip_suffix(':')
            && is_target(target)
        {
            let remainder = rest.get(end..).unwrap_or_default();
            return Some((target, remainder.strip_prefix(' ').unwrap_or(remainder)));
        }
        offset = end + 1;
    }
    None
}

enum Token {
    Field(String, String),
    Prose,
}

fn trailing_fields(text: &str) -> BTreeMap<String, String> {
    let mut run: Vec<(String, String)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (token, remainder) = next_token(rest);
        match token {
            Token::Field(key, value) => run.push((key, value)),
            Token::Prose => run.clear(),
        }
        rest = remainder.trim_start_matches(' ');
    }
    run.into_iter().collect()
}

fn next_token(text: &str) -> (Token, &str) {
    let word_end = text.find(' ').unwrap_or(text.len());
    let Some((key, _)) = text[..word_end].split_once('=') else {
        return (Token::Prose, &text[word_end..]);
    };
    if !is_field_name(key) {
        return (Token::Prose, &text[word_end..]);
    }
    let value_start = key.len() + 1;
    let value = &text[value_start..];
    if let Some(quoted) = value.strip_prefix('"') {
        return match unquote(quoted) {
            Some((unquoted, consumed)) => {
                let after = &quoted[consumed..];
                if after.is_empty() || after.starts_with(' ') {
                    (Token::Field(key.to_owned(), unquoted), after)
                } else {
                    (Token::Prose, skip_word(after))
                }
            }
            None => (Token::Prose, ""),
        };
    }
    (
        Token::Field(key.to_owned(), text[value_start..word_end].to_owned()),
        &text[word_end..],
    )
}

fn skip_word(text: &str) -> &str {
    &text[text.find(' ').unwrap_or(text.len())..]
}

fn is_field_name(key: &str) -> bool {
    key.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn unquote(text: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut chars = text.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '"' => return Some((out, index + 1)),
            '\\' => {
                let (_, escaped) = chars.next()?;
                match escaped {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    'u' => {
                        let (_, open) = chars.next()?;
                        if open != '{' {
                            return None;
                        }
                        let mut hex = String::new();
                        loop {
                            let (_, digit) = chars.next()?;
                            if digit == '}' {
                                break;
                            }
                            hex.push(digit);
                        }
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_platform_twitch::vocabulary::trigger_ids::CHAT_COMMAND;
    use rstest::rstest;

    fn parsed(line: &str) -> Option<LogRecord> {
        LogRecord::parse(PathBuf::from("forge.log.2026-09-13"), line)
    }

    fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    mod parse {
        use super::*;

        #[rstest]
        #[case::quoted_reason(
            r#"2026-09-13T10:00:00.123456Z DEBUG forge::trigger: command trigger did not fire event=01K4Z instance=01K50 kind=twitch.chat.command reason="phrase_mismatch""#,
            "DEBUG",
            "forge::trigger",
            fields(&[
                ("event", "01K4Z"),
                ("instance", "01K50"),
                ("kind", CHAT_COMMAND),
                ("reason", "phrase_mismatch"),
            ])
        )]
        #[case::padded_level(
            "2026-09-13T10:00:00.1Z  INFO forge_desktop: file logging enabled path=~/.local/share/forge/logs",
            "INFO",
            "forge_desktop",
            fields(&[("path", "~/.local/share/forge/logs")])
        )]
        #[case::span_prefix_with_escapes(
            r#"2026-09-13T10:00:00Z  WARN boot{attempt=1 mode="safe run"}: forge::server: bind retry: a=b in prose arg_count=2 note="said \"hi\" to лісоруб\tthen\u{1b}left""#,
            "WARN",
            "forge::server",
            fields(&[
                ("arg_count", "2"),
                ("note", "said \"hi\" to лісоруб\tthen\u{1b}left"),
            ])
        )]
        #[case::pair_in_prose_only(
            "2026-09-13T10:00:00Z ERROR forge::trigger: reason=cooldown mentioned in prose only",
            "ERROR",
            "forge::trigger",
            BTreeMap::new()
        )]
        #[case::quoted_value_with_space(
            "2026-09-13T10:00:00Z TRACE forge::command: viewer=\"a b\"",
            "TRACE",
            "forge::command",
            fields(&[("viewer", "a b")])
        )]
        fn yields_record(
            #[case] line: &str,
            #[case] level: &str,
            #[case] target: &str,
            #[case] expected_fields: BTreeMap<String, String>,
        ) {
            let record = parsed(line).unwrap();
            assert_eq!(
                (
                    record.level.as_str(),
                    record.target.as_str(),
                    &record.fields
                ),
                (level, target, &expected_fields)
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::continuation("   continuation of a multi-line message")]
        #[case::unknown_level("2026-09-13T10:00:00Z NOTICE forge::trigger: x=1")]
        #[case::no_target("2026-09-13T10:00:00Z DEBUG no target here x=1")]
        #[case::panic_line("thread 'main' panicked at src/main.rs:1:1:")]
        fn yields_none(#[case] line: &str) {
            assert!(parsed(line).is_none());
        }
    }

    mod holds_fields {
        use super::*;

        #[rstest]
        #[case::one_equal_pair(fields(&[("phrase", "!ping")]), true)]
        #[case::every_pair_equal(fields(&[("phrase", "!ping"), ("arg_count", "0")]), true)]
        #[case::case_differs(fields(&[("phrase", "!Ping")]), false)]
        #[case::quotes_kept(fields(&[("phrase", "\"!ping\"")]), false)]
        #[case::absent_key(fields(&[("viewer", "alice")]), false)]
        fn verdict(#[case] expected: BTreeMap<String, String>, #[case] held: bool) {
            let record = parsed(
                r#"2026-09-13T10:00:00Z DEBUG forge::trigger: command matched phrase="!ping" arg_count=0"#,
            )
            .unwrap();
            assert_eq!(record.has_fields(&expected), held);
        }
    }
}
