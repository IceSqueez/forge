use forge_registry::{ConfigReason, FieldLiteral, FormField, TypedField, ValueBounds};
use forge_types::{SubActionConfig, Variant};

const LIST_SEPARATOR: char = ',';

pub(super) fn stores_blank(config: &SubActionConfig, key: &str) -> bool {
    match config.get(key) {
        None => true,
        Some(Variant::String(text)) => text.trim().is_empty(),
        Some(_) => false,
    }
}

pub(super) fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

pub(super) struct WholeNumberField {
    pub key: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub bounds: ValueBounds,
}

impl WholeNumberField {
    fn bounded(&self, number: u64) -> Result<u64, ConfigReason> {
        if i64::try_from(number).is_ok_and(|whole| self.bounds.admits_whole(whole)) {
            Ok(number)
        } else {
            Err(ConfigReason::OutOfRange(self.bounds))
        }
    }
}

impl TypedField for WholeNumberField {
    type Value = u64;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        FormField::Text {
            key: self.key,
            label: self.label,
            placeholder: self.placeholder,
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(String::new())
    }

    fn literal<'a>(&self, value: &'a Variant) -> Result<FieldLiteral<'a, u64>, ConfigReason> {
        let Variant::String(text) = value else {
            return Err(ConfigReason::NotText);
        };
        match FieldLiteral::of_text(text) {
            Some(template) => Ok(template),
            None => self.parse_text(text).map(FieldLiteral::Value),
        }
    }

    fn parse_text(&self, text: &str) -> Result<u64, ConfigReason> {
        let typed = text.trim();
        if typed.is_empty() {
            return Err(ConfigReason::Required);
        }
        let number = typed.parse::<u64>().map_err(|_| ConfigReason::NotANumber)?;
        self.bounded(number)
    }
}

pub(super) struct Blankable<F>(pub F);

impl<F: TypedField> TypedField for Blankable<F> {
    type Value = Option<F::Value>;

    fn key(&self) -> &'static str {
        self.0.key()
    }

    fn form_field(&self) -> FormField {
        self.0.form_field()
    }

    fn default_value(&self) -> Variant {
        Variant::String(String::new())
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Self::Value>, ConfigReason> {
        if let Variant::String(text) = value
            && text.trim().is_empty()
        {
            return Ok(FieldLiteral::Value(None));
        }
        Ok(match self.0.literal(value)? {
            FieldLiteral::Value(parsed) => FieldLiteral::Value(Some(parsed)),
            FieldLiteral::Template(text) => FieldLiteral::Template(text),
        })
    }

    fn parse_text(&self, text: &str) -> Result<Self::Value, ConfigReason> {
        if text.trim().is_empty() {
            Ok(None)
        } else {
            self.0.parse_text(text).map(Some)
        }
    }
}

pub(super) struct CommaListField {
    pub key: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub default: &'static str,
    pub(crate) max_items: usize,
    pub required: bool,
}

impl TypedField for CommaListField {
    type Value = Vec<String>;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        FormField::Text {
            key: self.key,
            label: self.label,
            placeholder: self.placeholder,
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(self.default.to_owned())
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Vec<String>>, ConfigReason> {
        match value {
            Variant::String(text) => match FieldLiteral::of_text(text) {
                Some(template) => Ok(template),
                None => self.parse_text(text).map(FieldLiteral::Value),
            },
            _ => Err(ConfigReason::NotText),
        }
    }

    fn parse_text(&self, text: &str) -> Result<Vec<String>, ConfigReason> {
        let items: Vec<String> = text
            .split(LIST_SEPARATOR)
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect();
        if self.required && items.is_empty() {
            Err(ConfigReason::Required)
        } else if items.len() > self.max_items {
            Err(ConfigReason::CountOutOfRange(ValueBounds::at_most(
                self.max_items,
            )))
        } else {
            Ok(items)
        }
    }
}
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_registry::{ConfigProblem, Interpolation};
    use forge_types::ArgStack;
    use rstest::rstest;

    use super::*;

    const KEY: &str = "amount";

    const AMOUNT: WholeNumberField = WholeNumberField {
        key: KEY,
        label: "Amount",
        placeholder: "",
        bounds: ValueBounds {
            min: Some(1),
            max: Some(5),
        },
    };

    const OPTIONAL_AMOUNT: Blankable<WholeNumberField> = Blankable(AMOUNT);

    const fn items(required: bool) -> CommaListField {
        CommaListField {
            key: KEY,
            label: "Items",
            placeholder: "",
            default: "",
            max_items: 3,
            required,
        }
    }

    fn stored(value: Variant) -> SubActionConfig {
        BTreeMap::from([(KEY.to_owned(), value)])
    }

    fn text(value: &str) -> SubActionConfig {
        stored(Variant::String(value.to_owned()))
    }

    fn rejected(reason: ConfigReason) -> ConfigProblem {
        ConfigProblem::field(KEY, reason)
    }

    fn args() -> ArgStack {
        ArgStack::new()
            .set("three".to_owned(), Variant::String(" 3 ".to_owned()))
            .set("word".to_owned(), Variant::String("many".to_owned()))
            .set("blank".to_owned(), Variant::String("  ".to_owned()))
            .set("pair".to_owned(), Variant::String("x, y".to_owned()))
    }

    mod whole_number {
        use super::*;

        #[rstest]
        #[case::min("1", 1)]
        #[case::padded_max(" 5 ", 5)]
        #[case::template("%three%", 3)]
        fn reads_trimmed_digits(#[case] raw: &str, #[case] expected: u64) {
            assert_eq!(AMOUNT.read(&text(raw), &args()), Ok(expected));
        }

        #[rstest]
        #[case::empty(text(""))]
        #[case::whitespace(text(" \t "))]
        #[case::missing_key(BTreeMap::new())]
        #[case::template_to_blank(text("%blank%"))]
        fn rejects_blank_as_required(#[case] config: SubActionConfig) {
            assert_eq!(
                AMOUNT.read(&config, &args()),
                Err(rejected(ConfigReason::Required))
            );
        }

        #[rstest]
        #[case::word("lots")]
        #[case::negative("-1")]
        #[case::fraction("2.5")]
        #[case::template_to_word("%word%")]
        fn rejects_non_digits_as_not_number(#[case] raw: &str) {
            assert_eq!(
                AMOUNT.read(&text(raw), &args()),
                Err(rejected(ConfigReason::NotANumber))
            );
        }

        #[rstest]
        #[case::below_min("0")]
        #[case::above_max("6")]
        fn rejects_out_of_bounds(#[case] raw: &str) {
            assert_eq!(
                AMOUNT.read(&text(raw), &args()),
                Err(rejected(ConfigReason::OutOfRange(AMOUNT.bounds)))
            );
        }

        #[test]
        fn rejects_integer_variant_as_not_text() {
            assert_eq!(
                AMOUNT.read(&stored(Variant::Int(3)), &args()),
                Err(rejected(ConfigReason::NotText))
            );
        }

        #[test]
        fn defers_template_at_edit_time() {
            assert_eq!(
                AMOUNT.peek(&text("%word%"), Interpolation::Deferred),
                Ok(None)
            );
        }
    }

    mod blankable {
        use super::*;

        #[rstest]
        #[case::missing_key(BTreeMap::new())]
        #[case::empty(text(""))]
        #[case::whitespace(text("   "))]
        #[case::template_to_blank(text("%blank%"))]
        fn keeps_current_when_blank(#[case] config: SubActionConfig) {
            assert_eq!(OPTIONAL_AMOUNT.read(&config, &args()), Ok(None));
        }

        #[rstest]
        #[case::literal("4", 4)]
        #[case::template("%three%", 3)]
        fn reads_present_value_through_wrapped_field(#[case] raw: &str, #[case] expected: u64) {
            assert_eq!(
                OPTIONAL_AMOUNT.read(&text(raw), &args()),
                Ok(Some(expected))
            );
        }

        #[test]
        fn passes_wrapped_field_refusal_through() {
            assert_eq!(
                OPTIONAL_AMOUNT.read(&text("lots"), &args()),
                Err(rejected(ConfigReason::NotANumber))
            );
        }
    }

    mod comma_list {
        use super::*;

        #[rstest]
        #[case::single("a", &["a"])]
        #[case::padded(" a , b ,c ", &["a", "b", "c"])]
        #[case::empty_items("a,,b,", &["a", "b"])]
        #[case::unicode("ґанок, ї", &["ґанок", "ї"])]
        #[case::template("%pair%", &["x", "y"])]
        fn splits_trimmed_items(#[case] raw: &str, #[case] expected: &[&str]) {
            assert_eq!(
                items(true).read(&text(raw), &args()),
                Ok(expected.iter().map(|item| (*item).to_owned()).collect())
            );
        }

        #[rstest]
        #[case::empty(text(""))]
        #[case::separators_only(text(" , ,"))]
        #[case::missing_key(BTreeMap::new())]
        #[case::template_to_blank(text("%blank%"))]
        fn rejects_empty_required_list(#[case] config: SubActionConfig) {
            assert_eq!(
                items(true).read(&config, &args()),
                Err(rejected(ConfigReason::Required))
            );
        }

        #[test]
        fn rejects_one_over_capacity() {
            assert_eq!(
                items(false).read(&text("a,b,c,d"), &args()),
                Err(rejected(ConfigReason::CountOutOfRange(
                    ValueBounds::at_most(3)
                )))
            );
        }

        #[test]
        fn accepts_exactly_capacity() {
            assert_eq!(
                items(false).read(&text("a,b,c"), &args()).map(|l| l.len()),
                Ok(3)
            );
        }

        #[test]
        fn rejects_integer_variant_as_not_text() {
            assert_eq!(
                items(false).read(&stored(Variant::Int(1)), &args()),
                Err(rejected(ConfigReason::NotText))
            );
        }

        #[test]
        fn reads_empty_optional_list_as_no_items() {
            assert_eq!(items(false).read(&text(" , "), &args()), Ok(Vec::new()));
        }
    }

    mod stores_blank {
        use super::*;

        #[rstest]
        #[case::missing_key(BTreeMap::new(), true)]
        #[case::empty(text(""), true)]
        #[case::whitespace(text(" \t"), true)]
        #[case::text(text("x"), false)]
        #[case::template(text("%x%"), false)]
        #[case::zero_integer(stored(Variant::Int(0)), false)]
        #[case::false_bool(stored(Variant::Bool(false)), false)]
        fn is_true_only_for_missing_or_whitespace_string(
            #[case] config: SubActionConfig,
            #[case] expected: bool,
        ) {
            assert_eq!(stores_blank(&config, KEY), expected);
        }
    }
}
