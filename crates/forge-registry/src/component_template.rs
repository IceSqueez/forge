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

    use super::{interpolate_form_values, interpolate_url};
    use crate::config_messages::{url_dot_segment, url_host_unsafe};

    fn args(pairs: &[(&str, &str)]) -> ArgStack {
        pairs.iter().fold(ArgStack::new(), |stack, (name, value)| {
            stack.set((*name).to_owned(), Variant::String((*value).to_owned()))
        })
    }

    #[test]
    fn url_values_after_the_authority_are_percent_encoded_with_the_unreserved_set() {
        for (template, value, expected) in [
            (
                "https://h.example/search?q=%x%",
                "a&admin=1",
                "https://h.example/search?q=a%26admin%3D1",
            ),
            (
                "https://h.example?q=%x%",
                "a b",
                "https://h.example?q=a%20b",
            ),
            (
                "https://h.example/p/%x%",
                "a/b",
                "https://h.example/p/a%2Fb",
            ),
            (
                "https://h.example/p/%x%",
                "../a",
                "https://h.example/p/..%2Fa",
            ),
            (
                "https://h.example/p/%x%",
                "%2E%2e",
                "https://h.example/p/%252E%252e",
            ),
            (
                "https://h.example/#%x%",
                "#top",
                "https://h.example/#%23top",
            ),
            (
                "https://h.example/%x%",
                "AZaz09-._~",
                "https://h.example/AZaz09-._~",
            ),
            (
                "https://h.example/%x%",
                "мир",
                "https://h.example/%D0%BC%D0%B8%D1%80",
            ),
        ] {
            assert_eq!(
                interpolate_url(template, &args(&[("x", value)])),
                Ok(expected.to_owned()),
                "{template} {value}"
            );
        }
    }

    #[test]
    fn url_values_opening_the_url_are_kept_verbatim() {
        for (template, expected) in [
            ("%base%", "https://h.example/a?b=c"),
            ("%base%/p", "https://h.example/a?b=c/p"),
            ("%base%/p/%x%", "https://h.example/a?b=c/p/a%2Fb"),
        ] {
            let stack = args(&[("base", "https://h.example/a?b=c"), ("x", "a/b")]);

            assert_eq!(
                interpolate_url(template, &stack),
                Ok(expected.to_owned()),
                "{template}"
            );
        }
    }

    #[test]
    fn url_host_values_with_host_and_port_characters_only_are_kept_raw() {
        for value in ["api-1.x", ":8080", "host:443"] {
            assert_eq!(
                interpolate_url("https://%s%.x.com/", &args(&[("s", value)])),
                Ok(format!("https://{value}.x.com/")),
                "{value}"
            );
        }
    }

    #[test]
    fn url_host_values_with_characters_a_host_cannot_hold_are_refused() {
        for value in ["evil.com/?", "a@b", "a b", "%41", "ü", "a:", "a:x"] {
            assert_eq!(
                interpolate_url("https://%s%.x.com/", &args(&[("s", value)])),
                Err(url_host_unsafe()),
                "{value}"
            );
        }
    }

    #[test]
    fn url_value_appended_to_a_leading_base_is_checked_as_a_host() {
        let stack = args(&[("base", "https://h.example"), ("x", "evil.com/?")]);

        assert_eq!(interpolate_url("%base%%x%", &stack), Err(url_host_unsafe()));
    }

    #[test]
    fn url_values_forming_a_dot_segment_in_the_path_are_refused() {
        for (template, value) in [
            ("https://h.example/p/%x%/q", ".."),
            ("https://h.example/p/%x%/q", "."),
            ("https://h.example/p/%x%", ".."),
            ("https://h.example/p/.%x%/q", "."),
            ("https://h.example/p/%x%%2e/q", "."),
            ("https://h.example/p/%x%%2E/q", "."),
        ] {
            assert_eq!(
                interpolate_url(template, &args(&[("x", value)])),
                Err(url_dot_segment()),
                "{template} {value}"
            );
        }
    }

    #[test]
    fn url_dots_that_do_not_form_a_value_made_dot_segment_are_allowed() {
        for (template, value) in [
            ("https://h.example/p/%x%/q", "..."),
            ("https://h.example/p?q=%x%", ".."),
            ("https://h.example/p#%x%", ".."),
            ("https://h.example/a/../%x%", "b"),
        ] {
            assert!(
                interpolate_url(template, &args(&[("x", value)])).is_ok(),
                "{template} {value}"
            );
        }
    }

    #[test]
    fn url_reference_to_an_unknown_variable_is_left_as_written() {
        assert_eq!(
            interpolate_url("https://h.example/%ghost%", &ArgStack::new()),
            Ok("https://h.example/%ghost%".to_owned())
        );
    }

    #[test]
    fn form_values_are_percent_encoded_wherever_they_appear() {
        for (template, value, expected) in [
            ("text=%x%&lang=en", "a&b=c d", "text=a%26b%3Dc%20d&lang=en"),
            ("%x%", "https://h.example/", "https%3A%2F%2Fh.example%2F"),
        ] {
            assert_eq!(
                interpolate_form_values(template, &args(&[("x", value)])),
                expected,
                "{template}"
            );
        }
    }

    #[test]
    fn form_reference_to_an_unknown_variable_is_left_as_written() {
        assert_eq!(
            interpolate_form_values("a=%ghost%", &ArgStack::new()),
            "a=%ghost%"
        );
    }
}
