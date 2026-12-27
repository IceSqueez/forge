use std::ops::Range;

use forge_types::{ArgStack, TemplatePiece, TemplatePieces};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::config_messages::{url_dot_segment, url_host_unsafe};
use crate::config_problem::ConfigReason;

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

const SCHEME_SEPARATOR: &str = "://";
const COMPONENT_DELIMITERS: [char; 3] = ['/', '?', '#'];
const QUERY_OR_FRAGMENT: [char; 2] = ['?', '#'];
const PATH_SEPARATOR: char = '/';
const PORT_SEPARATOR: char = ':';
const DOT: char = '.';
const ENCODED_DOT: &str = "%2e";
const PARENT_SEGMENT_DOTS: usize = 2;

enum Insertion<'a> {
    Verbatim(&'a str),
    Encoded(String),
}

pub(crate) fn interpolate_url(template: &str, args: &ArgStack) -> Result<String, ConfigReason> {
    let mut url = String::with_capacity(template.len());
    let mut encoded_spans = Vec::new();
    for piece in TemplatePieces::new(template) {
        match resolve_piece(piece, args) {
            Insertion::Verbatim(text) => url.push_str(text),
            Insertion::Encoded(value) if url.is_empty() => url.push_str(&value),
            Insertion::Encoded(value) if is_in_scheme_or_authority(&url) => {
                if !is_host_safe(&value) {
                    return Err(url_host_unsafe());
                }
                url.push_str(&value);
            }
            Insertion::Encoded(value) => {
                let start = url.len();
                url.extend(utf8_percent_encode(&value, UNRESERVED));
                encoded_spans.push(start..url.len());
            }
        }
    }
    if forms_dot_segment(&url, &encoded_spans) {
        return Err(url_dot_segment());
    }
    Ok(url)
}

pub(crate) fn interpolate_form_values(template: &str, args: &ArgStack) -> String {
    let mut result = String::with_capacity(template.len());
    for piece in TemplatePieces::new(template) {
        match resolve_piece(piece, args) {
            Insertion::Verbatim(text) => result.push_str(text),
            Insertion::Encoded(value) => result.extend(utf8_percent_encode(&value, UNRESERVED)),
        }
    }
    result
}

fn resolve_piece<'a>(piece: TemplatePiece<'a>, args: &ArgStack) -> Insertion<'a> {
    match piece {
        TemplatePiece::Literal(text) => Insertion::Verbatim(text),
        TemplatePiece::Reference { name, raw, .. } if args.resolve(name).is_none() => {
            Insertion::Verbatim(raw)
        }
        TemplatePiece::Reference { raw, .. } => Insertion::Encoded(args.interpolate(raw)),
    }
}

fn is_in_scheme_or_authority(rendered_so_far: &str) -> bool {
    let after_scheme = rendered_so_far
        .split_once(SCHEME_SEPARATOR)
        .map_or(rendered_so_far, |(_, rest)| rest);
    !after_scheme.contains(COMPONENT_DELIMITERS)
}

fn is_host_safe(value: &str) -> bool {
    let (host, port) = match value.split_once(PORT_SEPARATOR) {
        Some((host, port)) => (host, Some(port)),
        None => (value, None),
    };
    host.chars().all(is_host_char)
        && port.is_none_or(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}

fn is_host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '.')
}

fn forms_dot_segment(url: &str, encoded_spans: &[Range<usize>]) -> bool {
    let path = path_range(url);
    let mut segment_start = path.start;
    url[path].split(PATH_SEPARATOR).any(|segment| {
        let segment_range = segment_start..segment_start + segment.len();
        segment_start = segment_range.end + PATH_SEPARATOR.len_utf8();
        is_dot_segment(segment)
            && encoded_spans
                .iter()
                .any(|span| span.start < segment_range.end && span.end > segment_range.start)
    })
}

fn path_range(url: &str) -> Range<usize> {
    let start = url.find(SCHEME_SEPARATOR).map_or(0, |at| {
        let authority_start = at + SCHEME_SEPARATOR.len();
        url[authority_start..]
            .find(COMPONENT_DELIMITERS)
            .map_or(url.len(), |offset| authority_start + offset)
    });
    let end = url[start..]
        .find(QUERY_OR_FRAGMENT)
        .map_or(url.len(), |offset| start + offset);
    start..end
}

fn is_dot_segment(segment: &str) -> bool {
    let mut rest = segment;
    let mut dots = 0;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(DOT) {
            rest = after;
        } else if rest
            .get(..ENCODED_DOT.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(ENCODED_DOT))
        {
            rest = &rest[ENCODED_DOT.len()..];
        } else {
            return false;
        }
        dots += 1;
    }
    (1..=PARENT_SEGMENT_DOTS).contains(&dots)
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, Variant};
    use rstest::rstest;

    use super::{interpolate_form_values, interpolate_url};
    use crate::config_messages::{url_dot_segment, url_host_unsafe};

    fn args(pairs: &[(&str, &str)]) -> ArgStack {
        pairs.iter().fold(ArgStack::new(), |stack, (name, value)| {
            stack.set((*name).to_owned(), Variant::String((*value).to_owned()))
        })
    }

    mod url {
        use super::*;

        #[rstest]
        #[case::query_delimiters(
            "https://h.example/search?q=%x%",
            "a&admin=1",
            "https://h.example/search?q=a%26admin%3D1"
        )]
        #[case::space("https://h.example?q=%x%", "a b", "https://h.example?q=a%20b")]
        #[case::slash("https://h.example/p/%x%", "a/b", "https://h.example/p/a%2Fb")]
        #[case::parent_path("https://h.example/p/%x%", "../a", "https://h.example/p/..%2Fa")]
        #[case::encoded_dots("https://h.example/p/%x%", "%2E%2e", "https://h.example/p/%252E%252e")]
        #[case::fragment("https://h.example/#%x%", "#top", "https://h.example/#%23top")]
        #[case::unreserved("https://h.example/%x%", "AZaz09-._~", "https://h.example/AZaz09-._~")]
        #[case::cyrillic("https://h.example/%x%", "мир", "https://h.example/%D0%BC%D0%B8%D1%80")]
        fn percent_encodes_values_after_authority_with_unreserved_set(
            #[case] template: &str,
            #[case] value: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(
                interpolate_url(template, &args(&[("x", value)])),
                Ok(expected.to_owned())
            );
        }

        #[rstest]
        #[case::whole_url("%base%", "https://h.example/a?b=c")]
        #[case::with_path("%base%/p", "https://h.example/a?b=c/p")]
        #[case::with_encoded_value("%base%/p/%x%", "https://h.example/a?b=c/p/a%2Fb")]
        fn keeps_value_opening_url_verbatim(#[case] template: &str, #[case] expected: &str) {
            let stack = args(&[("base", "https://h.example/a?b=c"), ("x", "a/b")]);

            assert_eq!(interpolate_url(template, &stack), Ok(expected.to_owned()));
        }

        #[rstest]
        #[case::hyphen_and_dot("api-1.x")]
        #[case::port_only(":8080")]
        #[case::host_and_port("host:443")]
        fn keeps_host_value_raw_when_it_holds_only_host_and_port_characters(#[case] value: &str) {
            assert_eq!(
                interpolate_url("https://%s%.x.com/", &args(&[("s", value)])),
                Ok(format!("https://{value}.x.com/"))
            );
        }

        #[rstest]
        #[case::path_and_query("evil.com/?")]
        #[case::userinfo("a@b")]
        #[case::space("a b")]
        #[case::percent_escape("%41")]
        #[case::non_ascii("ü")]
        #[case::empty_port("a:")]
        #[case::non_numeric_port("a:x")]
        fn refuses_host_value_with_characters_host_cannot_hold(#[case] value: &str) {
            assert_eq!(
                interpolate_url("https://%s%.x.com/", &args(&[("s", value)])),
                Err(url_host_unsafe())
            );
        }

        #[test]
        fn checks_value_appended_to_leading_base_as_host() {
            let stack = args(&[("base", "https://h.example"), ("x", "evil.com/?")]);

            assert_eq!(interpolate_url("%base%%x%", &stack), Err(url_host_unsafe()));
        }

        #[rstest]
        #[case::parent_segment("https://h.example/p/%x%/q", "..")]
        #[case::current_segment("https://h.example/p/%x%/q", ".")]
        #[case::trailing_parent("https://h.example/p/%x%", "..")]
        #[case::completes_literal_dot("https://h.example/p/.%x%/q", ".")]
        #[case::completes_encoded_lower_dot("https://h.example/p/%x%%2e/q", ".")]
        #[case::completes_encoded_upper_dot("https://h.example/p/%x%%2E/q", ".")]
        fn refuses_value_forming_dot_segment_in_path(#[case] template: &str, #[case] value: &str) {
            assert_eq!(
                interpolate_url(template, &args(&[("x", value)])),
                Err(url_dot_segment())
            );
        }

        #[rstest]
        #[case::three_dots("https://h.example/p/%x%/q", "...")]
        #[case::in_query("https://h.example/p?q=%x%", "..")]
        #[case::in_fragment("https://h.example/p#%x%", "..")]
        #[case::literal_dot_segment("https://h.example/a/../%x%", "b")]
        fn allows_dots_not_forming_value_made_dot_segment(
            #[case] template: &str,
            #[case] value: &str,
        ) {
            assert!(interpolate_url(template, &args(&[("x", value)])).is_ok());
        }

        #[test]
        fn leaves_reference_to_unknown_variable_as_written() {
            assert_eq!(
                interpolate_url("https://h.example/%ghost%", &ArgStack::new()),
                Ok("https://h.example/%ghost%".to_owned())
            );
        }
    }

    mod form_values {
        use super::*;

        #[rstest]
        #[case::inside_pairs("text=%x%&lang=en", "a&b=c d", "text=a%26b%3Dc%20d&lang=en")]
        #[case::whole_body("%x%", "https://h.example/", "https%3A%2F%2Fh.example%2F")]
        fn percent_encodes_values_wherever_they_appear(
            #[case] template: &str,
            #[case] value: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(
                interpolate_form_values(template, &args(&[("x", value)])),
                expected
            );
        }

        #[test]
        fn leaves_reference_to_unknown_variable_as_written() {
            assert_eq!(
                interpolate_form_values("a=%ghost%", &ArgStack::new()),
                "a=%ghost%"
            );
        }
    }
}
