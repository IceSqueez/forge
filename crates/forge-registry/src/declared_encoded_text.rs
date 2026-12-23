use forge_types::{ArgStack, Variant};

use crate::component_template::{interpolate_form_values, interpolate_url};
use crate::config_problem::ConfigReason;
use crate::declared_config::{FieldLiteral, TypedField};
use crate::declared_fields::{TextEditor, TextField};
use crate::form::FormField;
use crate::json_template::interpolate_json;

#[derive(Clone, Copy)]
pub enum TemplateEncoding {
    Verbatim,
    Json,
    FormValues,
    Url,
}

#[derive(Clone, Copy)]
pub struct EncodedTextField {
    pub key: &'static str,
    pub label: &'static str,
    pub editor: TextEditor,
    pub default: &'static str,
    pub required: bool,
    pub encoding: TemplateEncoding,
}

impl EncodedTextField {
    pub const fn encoded_as(&self, encoding: TemplateEncoding) -> Self {
        Self { encoding, ..*self }
    }

    const fn as_text(&self) -> TextField {
        TextField {
            key: self.key,
            label: self.label,
            editor: self.editor,
            default: self.default,
            required: self.required,
        }
    }
}

impl TypedField for EncodedTextField {
    type Value = String;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        self.as_text().form_field()
    }

    fn default_value(&self) -> Variant {
        Variant::String(self.default.to_owned())
    }

    fn literal<'a>(&self, value: &'a Variant) -> Result<FieldLiteral<'a, String>, ConfigReason> {
        self.as_text().literal(value)
    }

    fn parse_text(&self, text: &str) -> Result<String, ConfigReason> {
        self.as_text().parse_text(text)
    }

    fn render_template(&self, template: &str, args: &ArgStack) -> Result<String, ConfigReason> {
        match self.encoding {
            TemplateEncoding::Verbatim => Ok(args.interpolate(template)),
            TemplateEncoding::Json => Ok(interpolate_json(template, args)),
            TemplateEncoding::FormValues => Ok(interpolate_form_values(template, args)),
            TemplateEncoding::Url => interpolate_url(template, args),
        }
    }
}
