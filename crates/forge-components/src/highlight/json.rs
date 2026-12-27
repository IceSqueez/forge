use std::ops::Range;

use super::TokenClass;
use super::cursor::{Cursor, SpanSink};

const LITERALS: [&str; 3] = ["true", "false", "null"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum JsonState {
    #[default]
    Value,
    InString {
        key: bool,
    },
}

fn string_class(key: bool) -> TokenClass {
    if key {
        TokenClass::Variable
    } else {
        TokenClass::String
    }
}

fn string_end_or_text_end(src: &str, from: usize) -> usize {
    let body = src.get(from..).unwrap_or("");
    let mut chars = body.char_indices();
    while let Some((offset, c)) = chars.next() {
        match c {
            '\\' => {
                if chars.next().is_none() {
                    break;
                }
            }
            '"' => return from + offset + c.len_utf8(),
            _ => {}
        }
    }
    src.len()
}

fn is_key(src: &str, string_end: usize) -> bool {
    src.get(string_end..)
        .unwrap_or("")
        .chars()
        .find(|c| !c.is_whitespace())
        == Some(':')
}

fn finish_string(cur: &mut Cursor) -> bool {
    while let Some(c) = cur.bump() {
        match c {
            '\\' => {
                cur.bump();
            }
            '"' => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn lex(src: &str, range: Range<usize>, state: &mut JsonState, out: &mut SpanSink) {
    let mut cur = Cursor::new(src, range);
    if let JsonState::InString { key } = *state {
        let start = cur.pos();
        if finish_string(&mut cur) {
            *state = JsonState::Value;
        }
        out.push(cur.pos() - start, string_class(key));
    }
    while let Some(c) = cur.peek() {
        let start = cur.pos();
        let class = if c.is_whitespace() {
            cur.eat_while(char::is_whitespace);
            TokenClass::Plain
        } else if c == '"' {
            cur.bump();
            let closed = finish_string(&mut cur);
            let key = if closed {
                is_key(src, cur.pos())
            } else {
                is_key(src, string_end_or_text_end(src, cur.pos()))
            };
            if !closed && cur.pos() < src.len() {
                *state = JsonState::InString { key };
            }
            string_class(key)
        } else if c == '-' || c.is_ascii_digit() {
            cur.bump();
            cur.eat_while(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
            TokenClass::Number
        } else if let Some(literal) = LITERALS.iter().find(|word| cur.starts_with(word)) {
            cur.advance(literal.len());
            TokenClass::Keyword
        } else {
            cur.bump();
            if matches!(c, '{' | '}' | '[' | ']' | ',' | ':') {
                TokenClass::Punctuation
            } else {
                TokenClass::Plain
            }
        };
        out.push(cur.pos() - start, class);
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use crate::highlight::Language::Json;
    use crate::highlight::TokenClass::{
        self, Keyword, Number, Plain, Punctuation, String, Variable,
    };
    use crate::highlight::tests::{assert_pieces, pieces};

    #[rstest]
    #[case::key("\"a\"", Variable)]
    #[case::value("\"b\"", String)]
    #[case::key_before_spaced_colon("\"c\"", Variable)]
    #[case::array_value("\"d\"", String)]
    fn string_class_depends_on_following_colon(#[case] string: &str, #[case] class: TokenClass) {
        assert_pieces(Json, "{\"a\": \"b\", \"c\" :[\"d\"]}", &[(string, class)]);
    }

    #[test]
    fn key_with_colon_on_next_line_is_key() {
        assert_pieces(Json, "{\"a\"\n  : 1}", &[("\"a\"", Variable)]);
    }

    #[test]
    fn escaped_quote_keeps_string_open() {
        assert_pieces(
            Json,
            "[\"a\\\"b\", 1]",
            &[("\"a\\\"b\"", String), ("1", Number)],
        );
    }

    #[test]
    fn unterminated_string_colors_to_document_end() {
        assert_eq!(
            pieces(Json, "[1, \"ab\n2]\n"),
            vec![
                ("[", Punctuation),
                ("1", Number),
                (",", Punctuation),
                (" ", Plain),
                ("\"ab\n2]\n", String)
            ]
        );
    }

    #[test]
    fn unterminated_key_closed_on_later_line_keeps_key_class() {
        assert_pieces(Json, "{\"a\nb\": 1}", &[("\"a\nb\"", Variable)]);
    }

    #[test]
    fn literal_prefix_glued_to_word_splits_into_keyword_then_plain() {
        assert_eq!(pieces(Json, "nullx"), vec![("null", Keyword), ("x", Plain)]);
    }

    #[test]
    fn signed_exponent_number_is_one_token() {
        assert_eq!(pieces(Json, "-1e+5"), vec![("-1e+5", Number)]);
    }

    #[rstest]
    #[case::true_literal("true")]
    #[case::false_literal("false")]
    #[case::null_literal("null")]
    fn literal_is_keyword(#[case] literal: &str) {
        assert_pieces(Json, "[true,false,null]", &[(literal, Keyword)]);
    }
}
