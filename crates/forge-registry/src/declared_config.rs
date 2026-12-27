use std::borrow::Cow;

use forge_types::{ArgStack, SubActionConfig, Variant, variable_references};

use crate::config_problem::{ConfigProblem, ConfigReason};
use crate::form::FormField;

#[derive(Clone, Copy)]
pub enum Interpolation<'a> {
    Deferred,
    Against(&'a ArgStack),
}

pub enum FieldLiteral<'a, T> {
    Value(T),
    Template(&'a str),
}

impl<'a, T> FieldLiteral<'a, T> {
    pub fn of_text(text: &'a str) -> Option<Self> {
        variable_references(text)
            .next()
            .map(|_| Self::Template(text))
    }
}

pub trait TypedField: Sync {
    type Value;

    fn key(&self) -> &'static str;
    fn form_field(&self) -> FormField;
    fn default_value(&self) -> Variant;
    fn write_default(&self, config: &mut SubActionConfig) {
        config.insert(self.key().to_owned(), self.default_value());
    }
    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Self::Value>, ConfigReason>;
    fn parse_text(&self, text: &str) -> Result<Self::Value, ConfigReason>;
    fn render_template(&self, template: &str, args: &ArgStack) -> Result<String, ConfigReason> {
        Ok(args.interpolate(template))
    }

    fn read(
        &self,
        config: &SubActionConfig,
        args: &ArgStack,
    ) -> Result<Self::Value, ConfigProblem> {
        read_stored(self, config, args)
    }

    fn peek(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<Option<Self::Value>, ConfigProblem> {
        peek_stored(self, config, interpolation)
    }
}

pub(crate) fn read_stored<F: TypedField + ?Sized>(
    field: &F,
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<F::Value, ConfigProblem> {
    let value = stored_or_default(field, config);
    match field
        .literal(&value)
        .map_err(|reason| problem(field, reason))?
    {
        FieldLiteral::Value(parsed) => Ok(parsed),
        FieldLiteral::Template(text) => field
            .render_template(text, args)
            .and_then(|rendered| field.parse_text(&rendered))
            .map_err(|reason| problem(field, reason)),
    }
}

pub(crate) fn peek_stored<F: TypedField + ?Sized>(
    field: &F,
    config: &SubActionConfig,
    interpolation: Interpolation<'_>,
) -> Result<Option<F::Value>, ConfigProblem> {
    let Interpolation::Against(args) = interpolation else {
        let value = stored_or_default(field, config);
        return match field
            .literal(&value)
            .map_err(|reason| problem(field, reason))?
        {
            FieldLiteral::Value(parsed) => Ok(Some(parsed)),
            FieldLiteral::Template(_) => Ok(None),
        };
    };
    read_stored(field, config, args).map(Some)
}

fn stored_or_default<'c, F: TypedField + ?Sized>(
    field: &F,
    config: &'c SubActionConfig,
) -> Cow<'c, Variant> {
    config
        .get(field.key())
        .map_or_else(|| Cow::Owned(field.default_value()), Cow::Borrowed)
}

fn problem<F: TypedField + ?Sized>(field: &F, reason: ConfigReason) -> ConfigProblem {
    ConfigProblem::field(field.key(), reason)
}

pub trait DeclaredField: Sync {
    fn form_field(&self) -> FormField;
    fn write_default(&self, config: &mut SubActionConfig);
    fn check(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem>;
}

impl<F: TypedField> DeclaredField for F {
    fn form_field(&self) -> FormField {
        TypedField::form_field(self)
    }

    fn write_default(&self, config: &mut SubActionConfig) {
        TypedField::write_default(self, config);
    }

    fn check(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        self.peek(config, interpolation).map(|_| ())
    }
}

#[derive(Clone, Copy)]
pub struct ConfigSpec {
    fields: &'static [&'static dyn DeclaredField],
}

impl ConfigSpec {
    pub const fn new(fields: &'static [&'static dyn DeclaredField]) -> Self {
        Self { fields }
    }

    pub fn fields(&self) -> impl Iterator<Item = &'static dyn DeclaredField> {
        self.fields.iter().copied()
    }

    pub fn default_config(&self) -> SubActionConfig {
        let mut config = SubActionConfig::new();
        for field in self.fields() {
            field.write_default(&mut config);
        }
        config
    }

    pub fn form_fields(&self) -> Vec<FormField> {
        self.fields().map(DeclaredField::form_field).collect()
    }

    pub fn validate(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        self.fields()
            .try_for_each(|field| field.check(config, interpolation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_problem::ValueBounds;
    use crate::declared_fields::{IntegerEditor, IntegerField, TextEditor, TextField};

    const TITLE: TextField = TextField {
        key: "title",
        label: "Title",
        editor: TextEditor::Line { placeholder: "" },
        default: "untitled",
        required: true,
    };
    const LIMIT: IntegerField = IntegerField {
        key: "limit",
        label: "Limit",
        editor: IntegerEditor::Number,
        default: 3,
        bounds: ValueBounds {
            min: Some(1),
            max: Some(5),
        },
    };
    const SPEC: ConfigSpec = ConfigSpec::new(&[&TITLE, &LIMIT]);

    fn config(entries: &[(&str, Variant)]) -> SubActionConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod default_config {
        use super::*;

        #[test]
        fn holds_every_declared_field_default() {
            assert_eq!(
                SPEC.default_config(),
                config(&[("title", text("untitled")), ("limit", Variant::Int(3))])
            );
        }

        #[test]
        fn passes_its_own_validation() {
            assert_eq!(
                SPEC.validate(&SPEC.default_config(), Interpolation::Deferred),
                Ok(())
            );
        }
    }

    mod form_fields {
        use super::*;

        #[test]
        fn follow_declaration_order() {
            let keys: Vec<&str> = SPEC
                .form_fields()
                .into_iter()
                .map(|field| match field {
                    FormField::Text { key, .. } | FormField::Integer { key, .. } => key,
                    other => panic!("unexpected form field {other:?}"),
                })
                .collect();

            assert_eq!(keys, ["title", "limit"]);
        }
    }

    mod validate {
        use super::*;

        #[test]
        fn reports_first_invalid_field_in_declaration_order() {
            let both_invalid = config(&[("title", text(" ")), ("limit", Variant::Int(9))]);

            assert_eq!(
                SPEC.validate(&both_invalid, Interpolation::Deferred),
                Err(ConfigProblem::field("title", ConfigReason::Required))
            );
        }

        #[test]
        fn checks_absent_keys_against_their_defaults() {
            assert_eq!(
                SPEC.validate(
                    &config(&[("limit", Variant::Int(5))]),
                    Interpolation::Deferred
                ),
                Ok(())
            );
        }

        #[test]
        fn deferred_skips_template_that_resolves_out_of_range() {
            let templated = config(&[("limit", text("%size%"))]);

            assert_eq!(SPEC.validate(&templated, Interpolation::Deferred), Ok(()));
        }

        #[test]
        fn against_args_refuses_template_that_resolves_out_of_range() {
            let templated = config(&[("limit", text("%size%"))]);
            let args = ArgStack::new().set("size".to_owned(), Variant::Int(6));

            assert_eq!(
                SPEC.validate(&templated, Interpolation::Against(&args)),
                Err(ConfigProblem::field(
                    "limit",
                    ConfigReason::OutOfRange(LIMIT.bounds)
                ))
            );
        }
    }

    mod field_literal {
        use super::*;

        #[test]
        fn of_text_is_template_when_text_references_variable() {
            assert!(matches!(
                FieldLiteral::<()>::of_text("hi %name%!"),
                Some(FieldLiteral::Template("hi %name%!"))
            ));
        }

        #[test]
        fn of_text_is_none_for_text_without_variable_reference() {
            assert!(FieldLiteral::<()>::of_text("plain").is_none());
        }
    }
}
