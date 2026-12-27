use forge_types::{ArgStack, SubActionConfig, Variant};

use crate::config_problem::{ConfigProblem, ConfigReason};
use crate::declared_config::{FieldLiteral, Interpolation, TypedField, peek_stored, read_stored};
use crate::declared_fields::{TextEditor, TextField, ToggleField};
use crate::form::FormField;

#[derive(Clone, Copy)]
pub enum TextPicker {
    Options { options_key: &'static str },
    File,
}

pub struct PickedTextField {
    pub key: &'static str,
    pub label: &'static str,
    pub picker: TextPicker,
    pub default: &'static str,
    pub required: bool,
}

impl PickedTextField {
    const fn as_text(&self) -> TextField {
        TextField {
            key: self.key,
            label: self.label,
            editor: TextEditor::Area,
            default: self.default,
            required: self.required,
        }
    }
}

impl TypedField for PickedTextField {
    type Value = String;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        match self.picker {
            TextPicker::Options { options_key } => FormField::DynamicSelect {
                key: self.key,
                label: self.label,
                options_key,
            },
            TextPicker::File => FormField::FilePicker {
                key: self.key,
                label: self.label,
            },
        }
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
}

#[derive(Clone, Copy)]
pub enum OptionalSwitch {
    SharedKey {
        label: Option<&'static str>,
    },
    Toggle {
        key: &'static str,
        label: &'static str,
        default_on: bool,
    },
}

pub struct OptionalField<F> {
    pub field: F,
    pub switch: OptionalSwitch,
}

impl<F> OptionalField<F> {
    pub const fn shared(field: F) -> Self {
        Self {
            field,
            switch: OptionalSwitch::SharedKey { label: None },
        }
    }
}

impl<F: TypedField> OptionalField<F> {
    fn toggle(key: &'static str, label: &'static str, default_on: bool) -> ToggleField {
        ToggleField {
            key,
            label,
            default: default_on,
        }
    }
}

impl<F: TypedField> TypedField for OptionalField<F> {
    type Value = Option<F::Value>;

    fn key(&self) -> &'static str {
        match self.switch {
            OptionalSwitch::SharedKey { .. } => self.field.key(),
            OptionalSwitch::Toggle { key, .. } => key,
        }
    }

    fn form_field(&self) -> FormField {
        let inner = self.field.form_field();
        let label = match self.switch {
            OptionalSwitch::SharedKey { label } => label.unwrap_or_else(|| inner.label()),
            OptionalSwitch::Toggle { label, .. } => label,
        };
        FormField::Optional {
            key: self.key(),
            label,
            inner: Box::new(inner),
        }
    }

    fn default_value(&self) -> Variant {
        match self.switch {
            OptionalSwitch::SharedKey { .. } => Variant::String(String::new()),
            OptionalSwitch::Toggle { default_on, .. } => Variant::Bool(default_on),
        }
    }

    fn write_default(&self, config: &mut SubActionConfig) {
        if let OptionalSwitch::Toggle {
            key, default_on, ..
        } = self.switch
        {
            config.insert(key.to_owned(), Variant::Bool(default_on));
            self.field.write_default(config);
        }
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Self::Value>, ConfigReason> {
        match value {
            Variant::String(text) if text.trim().is_empty() => {
                return Ok(FieldLiteral::Value(None));
            }
            Variant::Bool(_) if self.field.literal(value).is_err() => {
                return Ok(FieldLiteral::Value(None));
            }
            _ => {}
        }
        Ok(match self.field.literal(value)? {
            FieldLiteral::Value(parsed) => FieldLiteral::Value(Some(parsed)),
            FieldLiteral::Template(text) => FieldLiteral::Template(text),
        })
    }

    fn parse_text(&self, text: &str) -> Result<Self::Value, ConfigReason> {
        if text.trim().is_empty() {
            Ok(None)
        } else {
            self.field.parse_text(text).map(Some)
        }
    }

    fn render_template(&self, template: &str, args: &ArgStack) -> Result<String, ConfigReason> {
        self.field.render_template(template, args)
    }

    fn read(
        &self,
        config: &SubActionConfig,
        args: &ArgStack,
    ) -> Result<Self::Value, ConfigProblem> {
        match self.switch {
            OptionalSwitch::SharedKey { .. } => read_stored(self, config, args),
            OptionalSwitch::Toggle {
                key,
                label,
                default_on,
            } => match Self::toggle(key, label, default_on).read(config, args)? {
                true => self.field.read(config, args).map(Some),
                false => Ok(None),
            },
        }
    }

    fn peek(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<Option<Self::Value>, ConfigProblem> {
        match self.switch {
            OptionalSwitch::SharedKey { .. } => peek_stored(self, config, interpolation),
            OptionalSwitch::Toggle {
                key,
                label,
                default_on,
            } => match Self::toggle(key, label, default_on).peek(config, interpolation)? {
                Some(true) => Ok(self.field.peek(config, interpolation)?.map(Some)),
                Some(false) => Ok(Some(None)),
                None => Ok(None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, SubActionConfig};
    use rstest::rstest;

    use super::*;
    use crate::config_problem::ConfigProblem;
    use crate::config_problem::ValueBounds;
    use crate::declared_config::{ConfigSpec, Interpolation};
    use crate::declared_fields::{NumberField, StoredNumber};

    const SCENE: PickedTextField = PickedTextField {
        key: "scene",
        label: "Scene",
        picker: TextPicker::Options {
            options_key: "scene_names",
        },
        default: "",
        required: true,
    };
    const SNAPSHOT: PickedTextField = PickedTextField {
        key: "snapshot",
        label: "Save To",
        picker: TextPicker::File,
        default: "shot.png",
        required: false,
    };
    const HOLD: NumberField = NumberField {
        key: "hold",
        label: "Hold",
        placeholder: "0",
        default: StoredNumber::Float(0.0),
        bounds: ValueBounds {
            min: Some(0),
            max: Some(600),
        },
    };
    const GAIN: NumberField = NumberField {
        key: "gain",
        label: "Gain",
        placeholder: "0.0",
        default: StoredNumber::Text("0.0"),
        bounds: ValueBounds::UNBOUNDED,
    };
    const MAYBE_HOLD: OptionalField<NumberField> = OptionalField::shared(HOLD);
    const MAYBE_NOTE: OptionalField<TextField> = OptionalField::shared(TextField {
        key: "note",
        label: "Note",
        editor: TextEditor::Line { placeholder: "" },
        default: "",
        required: true,
    });
    const MAYBE_FLAG: OptionalField<ToggleField> = OptionalField::shared(ToggleField {
        key: "flag",
        label: "Flag",
        default: false,
    });
    const REQUIRED_NOTE: TextField = TextField {
        key: "required_note",
        label: "Note",
        editor: TextEditor::Line { placeholder: "" },
        default: "",
        required: true,
    };
    const SPEC: ConfigSpec = ConfigSpec::new(&[&SCENE, &HOLD, &GAIN, &MAYBE_NOTE]);

    fn args() -> ArgStack {
        ArgStack::new()
            .set("who".to_owned(), Variant::String("ann".to_owned()))
            .set("n".to_owned(), Variant::Int(7))
            .set("big".to_owned(), Variant::Int(700))
            .set("nothing".to_owned(), Variant::String(String::new()))
            .set("blank".to_owned(), Variant::String("   ".to_owned()))
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn read<F: TypedField>(field: &F, value: Variant) -> Result<F::Value, ConfigProblem> {
        field.read(
            &SubActionConfig::from([(field.key().to_owned(), value)]),
            &args(),
        )
    }

    fn rejected<T>(field: &impl TypedField, reason: ConfigReason) -> Result<T, ConfigProblem> {
        Err(ConfigProblem::field(field.key(), reason))
    }

    mod picked_text_field {
        use super::*;

        #[test]
        fn offers_options_picker_as_dynamic_select() {
            assert!(matches!(
                SCENE.form_field(),
                FormField::DynamicSelect {
                    key: "scene",
                    label: "Scene",
                    options_key: "scene_names",
                }
            ));
        }

        #[test]
        fn offers_file_picker_as_file_picker() {
            assert!(matches!(
                SNAPSHOT.form_field(),
                FormField::FilePicker {
                    key: "snapshot",
                    label: "Save To",
                }
            ));
        }

        #[rstest]
        #[case::required_template(&SCENE, text("%who% cam"), Ok("ann cam".to_owned()))]
        #[case::required_blank(&SCENE, text(" "), rejected(&SCENE, ConfigReason::Required))]
        #[case::non_text(&SCENE, Variant::Int(1), rejected(&SCENE, ConfigReason::NotText))]
        #[case::optional_empty(&SNAPSHOT, text(""), Ok(String::new()))]
        fn reads_like_text_field_of_same_requirement(
            #[case] field: &PickedTextField,
            #[case] value: Variant,
            #[case] expected: Result<String, ConfigProblem>,
        ) {
            assert_eq!(read(field, value), expected);
        }
    }

    mod number_field {
        use super::*;

        #[test]
        fn stores_float_default_as_float() {
            assert_eq!(HOLD.default_value(), Variant::Float(0.0));
        }

        #[rstest]
        #[case::float_default(HOLD)]
        #[case::text_default(GAIN)]
        fn reads_default_when_value_is_absent(#[case] field: NumberField) {
            assert_eq!(field.read(&SubActionConfig::new(), &args()), Ok(0.0));
        }

        #[test]
        fn reads_template_resolving_to_blank_as_required() {
            assert_eq!(
                read(&HOLD, text("%nothing%")),
                rejected(&HOLD, ConfigReason::Required)
            );
        }

        #[test]
        fn defers_template_until_run_time() {
            assert_eq!(
                HOLD.peek(
                    &SubActionConfig::from([("hold".to_owned(), text("%big%"))]),
                    Interpolation::Deferred,
                ),
                Ok(None),
            );
        }
    }

    mod optional_field {
        use super::*;

        #[test]
        fn reads_absent_value_as_none() {
            assert_eq!(MAYBE_HOLD.read(&SubActionConfig::new(), &args()), Ok(None));
        }

        #[rstest]
        #[case::empty(text(""))]
        #[case::whitespace(text("  "))]
        #[case::blank_after_interpolation(text("%nothing%"))]
        fn reads_blank_number_as_none(#[case] value: Variant) {
            assert_eq!(read(&MAYBE_HOLD, value), Ok(None));
        }

        #[rstest]
        #[case::empty(text(""))]
        #[case::whitespace(text("  "))]
        #[case::blank_after_interpolation(text("%nothing%"))]
        fn reads_blank_text_as_none(#[case] value: Variant) {
            assert_eq!(read(&MAYBE_NOTE, value), Ok(None));
        }

        #[rstest]
        #[case::numeric_text(text("2.5"), 2.5)]
        #[case::integer(Variant::Int(3), 3.0)]
        #[case::template(text("%n%"), 7.0)]
        fn reads_present_value_through_inner_field(#[case] value: Variant, #[case] expected: f64) {
            assert_eq!(read(&MAYBE_HOLD, value), Ok(Some(expected)));
        }

        #[rstest]
        #[case::literal(text("601"))]
        #[case::template(text("%big%"))]
        fn passes_inner_field_refusal_through(#[case] value: Variant) {
            assert_eq!(
                read(&MAYBE_HOLD, value),
                rejected(&HOLD, ConfigReason::OutOfRange(HOLD.bounds))
            );
        }

        #[rstest]
        #[case::off(false)]
        #[case::on(true)]
        fn reads_bool_as_none_when_inner_field_takes_no_bool(#[case] flag: bool) {
            assert_eq!(read(&MAYBE_HOLD, Variant::Bool(flag)), Ok(None));
        }

        #[rstest]
        #[case::off(false)]
        #[case::on(true)]
        fn passes_bool_through_when_inner_field_takes_bool(#[case] flag: bool) {
            assert_eq!(read(&MAYBE_FLAG, Variant::Bool(flag)), Ok(Some(flag)));
        }

        #[test]
        fn is_left_out_of_default_config() {
            assert_eq!(
                SPEC.default_config().into_keys().collect::<Vec<_>>(),
                vec!["gain".to_owned(), "hold".to_owned(), "scene".to_owned()],
            );
        }

        #[test]
        fn wraps_its_inner_form_field_under_inner_label() {
            let FormField::Optional { key, label, inner } = MAYBE_HOLD.form_field() else {
                panic!("expected an optional form field");
            };
            assert_eq!((key, label), ("hold", "Hold"));
            assert!(matches!(*inner, FormField::Text { key: "hold", .. }));
        }
    }

    mod required_text_field {
        use super::*;

        #[rstest]
        #[case::whitespace(text("%blank%"))]
        #[case::empty(text("%nothing%"))]
        fn rejects_template_resolving_to_blank(#[case] value: Variant) {
            assert_eq!(
                read(&REQUIRED_NOTE, value),
                rejected(&REQUIRED_NOTE, ConfigReason::Required)
            );
        }
    }
}
