use forge_types::{Variant, display_scalar};

const LIST_SEPARATOR: &str = "\n";

pub(crate) fn editable_text(value: &Variant) -> String {
    match value {
        Variant::Array(items) if items.iter().all(is_scalar) => items
            .iter()
            .map(display_scalar)
            .collect::<Vec<_>>()
            .join(LIST_SEPARATOR),
        Variant::Array(_) | Variant::Object(_) => {
            let json = value.to_plain_json();
            serde_json::to_string_pretty(&json).unwrap_or_else(|_| json.to_string())
        }
        scalar => scalar.to_string(),
    }
}

pub fn editable_line(value: &Variant) -> String {
    if is_scalar(value) {
        value.to_string()
    } else {
        value.to_plain_json().to_string()
    }
}

pub fn shown_one_based(stored: &str) -> String {
    stored.trim().parse::<i64>().map_or_else(
        |_| stored.to_owned(),
        |number| number.saturating_add(1).to_string(),
    )
}

fn is_scalar(value: &Variant) -> bool {
    !matches!(value, Variant::Array(_) | Variant::Object(_))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rstest::rstest;

    use super::*;

    fn text(s: &str) -> Variant {
        Variant::String(s.to_owned())
    }

    fn object() -> Variant {
        Variant::Object(BTreeMap::from([
            ("a".to_owned(), Variant::Int(1)),
            (
                "list".to_owned(),
                Variant::Array(vec![text("x"), Variant::Bool(true)]),
            ),
        ]))
    }

    fn nested_array() -> Variant {
        Variant::Array(vec![Variant::Array(vec![Variant::Int(1)]), text("b")])
    }

    mod editable_text {
        use super::*;

        #[rstest]
        #[case::flat_array_one_item_per_line(
            Variant::Array(vec![text("one"), Variant::Int(2), Variant::Float(2.5)]),
            "one\n2\n2.5"
        )]
        #[case::empty_array(Variant::Array(vec![]), "")]
        #[case::nested_array_as_pretty_json(nested_array(), "[\n  [\n    1\n  ],\n  \"b\"\n]")]
        #[case::object_as_pretty_json(
            object(),
            "{\n  \"a\": 1,\n  \"list\": [\n    \"x\",\n    true\n  ]\n}"
        )]
        #[case::empty_object(Variant::Object(BTreeMap::new()), "{}")]
        #[case::multiline_string(text("line one\nline two"), "line one\nline two")]
        #[case::negative_int(Variant::Int(-7), "-7")]
        #[case::bool(Variant::Bool(false), "false")]
        fn renders_shape_as_editable_source(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(editable_text(&value), expected);
        }
    }

    mod editable_line {
        use super::*;

        #[rstest]
        #[case::object(object(), r#"{"a":1,"list":["x",true]}"#)]
        #[case::empty_object(Variant::Object(BTreeMap::new()), "{}")]
        #[case::array(Variant::Array(vec![text("a"), Variant::Int(1)]), r#"["a",1]"#)]
        #[case::string(text("plain"), "plain")]
        #[case::float(Variant::Float(0.25), "0.25")]
        fn renders_containers_as_compact_json(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(editable_line(&value), expected);
        }
    }

    mod container_text {
        use super::*;

        #[rstest]
        #[case::object_text(object(), editable_text)]
        #[case::object_line(object(), editable_line)]
        #[case::nested_array_text(nested_array(), editable_text)]
        #[case::nested_array_line(nested_array(), editable_line)]
        fn parses_back_to_same_value(
            #[case] value: Variant,
            #[case] render: fn(&Variant) -> String,
        ) {
            let json: serde_json::Value = serde_json::from_str(&render(&value)).unwrap();

            assert_eq!(Variant::from_plain_json(json).unwrap(), value);
        }
    }

    mod shown_one_based {
        use super::*;

        #[rstest]
        #[case::zero("0", "1")]
        #[case::positive("15", "16")]
        #[case::padded(" 3 ", "4")]
        #[case::negative("-1", "0")]
        fn adds_one_to_stored_number(#[case] stored: &str, #[case] shown: &str) {
            assert_eq!(shown_one_based(stored), shown);
        }

        #[rstest]
        #[case::empty("")]
        #[case::placeholder("%channel%")]
        #[case::fraction("1.5")]
        fn leaves_non_integer_text_unchanged(#[case] stored: &str) {
            assert_eq!(shown_one_based(stored), stored);
        }
    }
}
