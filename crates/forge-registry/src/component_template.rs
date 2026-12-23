use forge_types::{ArgStack, TemplatePiece, TemplatePieces};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) fn interpolate_form_values(template: &str, args: &ArgStack) -> String {
    let mut result = String::with_capacity(template.len());
    for piece in TemplatePieces::new(template) {
        match piece {
            TemplatePiece::Literal(text) => result.push_str(text),
            TemplatePiece::Reference { name, raw, .. } if args.resolve(name).is_none() => {
                result.push_str(raw);
            }
            TemplatePiece::Reference { raw, .. } => {
                result.extend(utf8_percent_encode(&args.interpolate(raw), UNRESERVED));
            }
        }
    }
    result
}
