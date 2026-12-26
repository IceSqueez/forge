use forge_components::{DateShape, TrArgs, fmt_display, fmt_uptime, tr, tr_find_warned};
use forge_types::{MessageArg, MessageRef, UPSTREAM_FAILURE, UserText, VariantKind};

use crate::integration_names::integration_name;
use crate::integration_names::platform_display_name;
use crate::step_field_copy::step_field_label;

const LIST_JOINER: &str = ", ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedText {
    pub primary: String,
    pub secondary: Option<String>,
}

impl ResolvedText {
    pub fn inline(self) -> String {
        match self.secondary {
            Some(secondary) => format!("{} ({secondary})", self.primary),
            None => self.primary,
        }
    }
}

pub fn resolve_user_text(text: &UserText) -> ResolvedText {
    match text {
        UserText::Message(message) => resolve_message(message),
        UserText::Verbatim(verbatim) => ResolvedText {
            primary: verbatim.as_str().to_owned(),
            secondary: None,
        },
    }
}

pub fn user_text_string(text: &UserText) -> String {
    resolve_user_text(text).inline()
}

pub fn resolve_message(message: &MessageRef) -> ResolvedText {
    let detail = message.detail().map(|detail| detail.as_str().to_owned());
    let args = message.args().fold(TrArgs::new(), |args, (name, value)| {
        with_message_arg(args, name, value)
    });
    if let Some(primary) = tr_find_warned(&message.code().ftl_key(), Some(&args)) {
        return ResolvedText {
            primary,
            secondary: detail,
        };
    }
    let diagnostic = message.code().to_string();
    match tr_find_warned(&UPSTREAM_FAILURE.ftl_key(), None) {
        Some(primary) => ResolvedText {
            primary,
            secondary: detail.or(Some(diagnostic)),
        },
        None => ResolvedText {
            primary: diagnostic,
            secondary: detail,
        },
    }
}

fn with_message_arg<'a>(args: TrArgs<'a>, name: &'a str, value: &MessageArg) -> TrArgs<'a> {
    match value {
        MessageArg::Int(number) => args.set(name, *number),
        MessageArg::Float(number) => args.set(name, number.get()),
        MessageArg::Datetime(at) => args.set(name, fmt_display(DateShape::DateTime, *at)),
        MessageArg::TimeOfDay(at) => args.set(name, fmt_display(DateShape::TimeWithSeconds, *at)),
        MessageArg::Duration(span) => args.set(name, fmt_uptime(span.as_secs())),
        MessageArg::Verbatim(text) => args.set(name, text.as_str().to_owned()),
        MessageArg::Integration(id) => args.set(name, integration_name(id).to_string()),
        MessageArg::Platform(platform) => args.set(name, platform_display_name(*platform)),
        MessageArg::ValueKind(kind) => args.set(name, value_kind_name(*kind)),
        MessageArg::StepFields { kind, keys } => {
            let labels: Vec<String> = keys.iter().map(|key| step_field_label(kind, key)).collect();
            args.set(name, labels.join(LIST_JOINER))
        }
        MessageArg::Message(nested) => args.set(name, resolve_message(nested).primary),
    }
}

fn value_kind_name(kind: VariantKind) -> String {
    match kind {
        VariantKind::Int => tr!("value_kind_int"),
        VariantKind::Float => tr!("value_kind_float"),
        VariantKind::Bool => tr!("value_kind_bool"),
        VariantKind::String => tr!("value_kind_string"),
        VariantKind::Datetime => tr!("value_kind_datetime"),
        VariantKind::Array => tr!("value_kind_array"),
        VariantKind::Object => tr!("value_kind_object"),
    }
}
