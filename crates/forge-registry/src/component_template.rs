use forge_types::{ArgStack, TemplatePiece, TemplatePieces};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

const SCHEME_SEPARATOR: &str = "://";
const COMPONENT_DELIMITERS: [char; 3] = ['/', '?', '#'];

pub(crate) fn interpolate_url(template: &str, args: &ArgStack) -> String {
    encode_references(template, args, |rendered_so_far| {
        !is_in_scheme_or_authority(rendered_so_far)
    })
}

pub(crate) fn interpolate_form_values(template: &str, args: &ArgStack) -> String {
    encode_references(template, args, |_| true)
}

fn is_in_scheme_or_authority(rendered_so_far: &str) -> bool {
    rendered_so_far
        .split_once(SCHEME_SEPARATOR)
        .is_none_or(|(_, after_scheme)| !after_scheme.contains(COMPONENT_DELIMITERS))
}

fn encode_references(template: &str, args: &ArgStack, encodes_at: impl Fn(&str) -> bool) -> String {
    let mut result = String::with_capacity(template.len());
    for piece in TemplatePieces::new(template) {
        match piece {
            TemplatePiece::Literal(text) => result.push_str(text),
            TemplatePiece::Reference { name, raw, .. } if args.resolve(name).is_none() => {
                result.push_str(raw);
            }
            TemplatePiece::Reference { raw, .. } => {
                let value = args.interpolate(raw);
                if encodes_at(&result) {
                    result.extend(utf8_percent_encode(&value, UNRESERVED));
                } else {
                    result.push_str(&value);
                }
            }
        }
    }
    result
}
