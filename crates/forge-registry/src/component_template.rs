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
