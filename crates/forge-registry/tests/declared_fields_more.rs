#![expect(clippy::unwrap_used, reason = "helpers outside #[test] functions")]

use forge_registry::{
    BoundedTextField, ConfigProblem, ConfigReason, FormField, Interpolation, SeparatedListField,
    TextEditor, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, Variant};
use rstest::rstest;

const NICK: BoundedTextField = BoundedTextField {
    key: "nick",
    label: "Nick",
    editor: TextEditor::Line { placeholder: "" },
    default: "anon",
    required: true,
    length: ValueBounds {
        min: Some(2),
        max: Some(5),
    },
};

const NOTE: BoundedTextField = BoundedTextField {
    key: "note",
    label: "Note",
    editor: TextEditor::Area,
    default: "",
    required: false,
    length: ValueBounds {
        min: None,
        max: Some(3),
    },
};

const TAGS: SeparatedListField = SeparatedListField {
    key: "tags",
    label: "Tags",
    default: "",
    count: ValueBounds {
        min: None,
        max: Some(3),
    },
    item_length: ValueBounds {
        min: None,
        max: Some(4),
    },
};

const PAIR: SeparatedListField = SeparatedListField {
    key: "pair",
    label: "Pair",
    default: "a,b",
    count: ValueBounds {
        min: Some(2),
        max: Some(2),
    },
    item_length: ValueBounds::UNBOUNDED,
};

fn stored(key: &str, value: Variant) -> SubActionConfig {
    SubActionConfig::from([(key.to_owned(), value)])
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn args(name: &str, value: &str) -> ArgStack {
    ArgStack::new().set(name.to_owned(), text(value))
}

fn read_literal<F: TypedField>(field: &F, value: Variant) -> Result<F::Value, ConfigProblem> {
    field.read(&stored(field.key(), value), &ArgStack::new())
}

fn reason<T: std::fmt::Debug>(result: Result<T, ConfigProblem>, key: &str) -> ConfigReason {
    let problem = result.unwrap_err();
    assert_eq!(problem.field.as_deref(), Some(key));
    problem.reason
}

mod bounded_text {
    use super::*;

    #[rstest]
    #[case::at_minimum("ab")]
    #[case::at_maximum("abcde")]
    fn admits_literal_inside_length_bounds(#[case] literal: &str) {
        assert_eq!(read_literal(&NICK, text(literal)).unwrap(), literal);
    }

    #[rstest]
    #[case::one_below_minimum("a")]
    #[case::one_above_maximum("abcdef")]
    #[case::multibyte_one_above_maximum("їїїїїї")]
    fn refuses_literal_one_outside_length_bounds(#[case] literal: &str) {
        assert_eq!(
            reason(read_literal(&NICK, text(literal)), "nick"),
            ConfigReason::LengthOutOfRange(NICK.length)
        );
    }

    #[test]
    fn counts_characters_not_bytes() {
        assert_eq!(read_literal(&NOTE, text("їїї")).unwrap(), "їїї");
    }

    #[rstest]
    #[case::empty("")]
    #[case::spaces("   ")]
    #[case::tab_newline("\t\n")]
    fn required_refuses_blank_value(#[case] blank: &str) {
        assert_eq!(
            reason(read_literal(&NICK, text(blank)), "nick"),
            ConfigReason::Required
        );
    }

    #[test]
    fn optional_admits_empty_value() {
        assert_eq!(read_literal(&NOTE, text("")).unwrap(), "");
    }

    #[test]
    fn refuses_non_text_value() {
        assert_eq!(
            reason(read_literal(&NICK, Variant::Int(7)), "nick"),
            ConfigReason::NotText
        );
    }

    #[test]
    fn reads_missing_key_as_its_default() {
        assert_eq!(
            NICK.read(&SubActionConfig::new(), &ArgStack::new())
                .unwrap(),
            "anon"
        );
    }

    #[test]
    fn deferred_peek_skips_length_check_of_template() {
        let config = stored("nick", text("x%who%"));

        assert_eq!(NICK.peek(&config, Interpolation::Deferred), Ok(None));
    }

    #[test]
    fn read_admits_template_interpolating_inside_length_bounds() {
        let config = stored("nick", text("x%who%"));

        assert_eq!(NICK.read(&config, &args("who", "yz")).unwrap(), "xyz");
    }

    #[test]
    fn read_refuses_template_interpolating_past_length_bounds() {
        let config = stored("nick", text("x%who%"));

        assert_eq!(
            reason(NICK.read(&config, &args("who", "yzabc")), "nick"),
            ConfigReason::LengthOutOfRange(NICK.length)
        );
    }

    #[test]
    fn peek_against_arguments_checks_interpolated_length() {
        let config = stored("note", text("%who%"));

        assert_eq!(
            NOTE.peek(&config, Interpolation::Against(&args("who", "four"))),
            Err(ConfigProblem::field(
                "note",
                ConfigReason::LengthOutOfRange(NOTE.length)
            ))
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::spaces("   ")]
    fn required_refuses_argument_that_interpolates_to_blank(#[case] blank: &str) {
        let config = stored("nick", text("%who%"));

        assert_eq!(
            NICK.peek(&config, Interpolation::Against(&args("who", blank))),
            Err(ConfigProblem::field("nick", ConfigReason::Required))
        );
    }

    #[test]
    fn optional_admits_argument_that_interpolates_to_empty() {
        let config = stored("note", text("%who%"));

        assert_eq!(
            NOTE.peek(&config, Interpolation::Against(&args("who", ""))),
            Ok(Some(String::new()))
        );
    }

    #[test]
    fn line_editor_offers_text_form_field() {
        assert!(matches!(
            NICK.form_field(),
            FormField::Text { key: "nick", .. }
        ));
    }

    #[test]
    fn area_editor_offers_text_area_form_field() {
        assert!(matches!(
            NOTE.form_field(),
            FormField::TextArea { key: "note", .. }
        ));
    }
}

mod separated_list {
    use super::*;

    #[rstest]
    #[case::commas_newlines_and_padding(" ab ,\n cd\n\n, ,ef ", vec!["ab", "cd", "ef"])]
    #[case::crlf("ab\r\ncd", vec!["ab", "cd"])]
    #[case::unicode("їж,ак", vec!["їж", "ак"])]
    #[case::empty("", vec![])]
    #[case::only_separators(" ,\n , ", vec![])]
    fn splits_on_separators_dropping_blank_items(#[case] raw: &str, #[case] expected: Vec<&str>) {
        assert_eq!(read_literal(&TAGS, text(raw)).unwrap(), expected);
    }

    #[test]
    fn admits_item_at_maximum_length() {
        assert_eq!(read_literal(&TAGS, text("abcd")).unwrap(), vec!["abcd"]);
    }

    #[test]
    fn refuses_item_one_past_maximum_length() {
        assert_eq!(
            reason(read_literal(&TAGS, text("ok,abcde")), "tags"),
            ConfigReason::LengthOutOfRange(TAGS.item_length)
        );
    }

    #[test]
    fn admits_item_count_at_maximum() {
        assert_eq!(read_literal(&TAGS, text("a,b,c")).unwrap().len(), 3);
    }

    #[rstest]
    #[case::one_past_maximum(&TAGS, "a,b,c,d")]
    #[case::one_below_minimum(&PAIR, "solo")]
    fn refuses_item_count_outside_bounds(#[case] field: &SeparatedListField, #[case] raw: &str) {
        assert_eq!(
            reason(read_literal(field, text(raw)), field.key),
            ConfigReason::CountOutOfRange(field.count)
        );
    }

    #[test]
    fn refuses_non_text_value() {
        assert_eq!(
            reason(read_literal(&TAGS, Variant::Int(1)), "tags"),
            ConfigReason::NotText
        );
    }

    #[test]
    fn reads_missing_key_as_its_default() {
        assert_eq!(
            PAIR.read(&SubActionConfig::new(), &ArgStack::new())
                .unwrap(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn deferred_peek_skips_template() {
        let config = stored("tags", text("x,%more%"));

        assert_eq!(TAGS.peek(&config, Interpolation::Deferred), Ok(None));
    }

    #[test]
    fn read_splits_template_after_interpolation() {
        let config = stored("tags", text("x,%more%"));

        assert_eq!(
            TAGS.read(&config, &args("more", "y\nz")).unwrap(),
            vec!["x", "y", "z"]
        );
    }

    #[test]
    fn read_bounds_item_count_after_interpolation() {
        let config = stored("tags", text("x,%more%"));

        assert_eq!(
            reason(TAGS.read(&config, &args("more", "y,z,w")), "tags"),
            ConfigReason::CountOutOfRange(TAGS.count)
        );
    }

    #[test]
    fn edits_in_text_area() {
        assert!(matches!(
            TAGS.form_field(),
            FormField::TextArea { key: "tags", .. }
        ));
    }
}
