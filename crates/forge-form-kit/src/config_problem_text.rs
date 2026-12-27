use forge_registry::{ConfigProblem, ConfigReason, FormField};
use forge_types::{MessageArg, VerbatimText};

use crate::config_field_label::form_field_label;
use forge_ui_base::resolve_message;

const FIELD_NAME_JOINER: &str = ", ";

pub fn config_problem_text(problem: &ConfigProblem, kind_id: &str, fields: &[FormField]) -> String {
    resolve_message(&problem.message(|keys| field_names(keys, kind_id, fields))).inline()
}

pub fn config_reason_text(reason: &ConfigReason, kind_id: &str, fields: &[FormField]) -> String {
    resolve_message(&reason.message(|keys| field_names(keys, kind_id, fields))).inline()
}

fn field_names(keys: &[String], kind_id: &str, fields: &[FormField]) -> MessageArg {
    let names: Vec<String> = keys
        .iter()
        .map(|key| form_field_label(kind_id, fields, key).unwrap_or_else(|| key.clone()))
        .collect();
    VerbatimText::new(names.join(FIELD_NAME_JOINER)).into()
}

#[cfg(test)]
mod tests {
    use forge_registry::ValueBounds;
    use forge_storage::Language;
    use forge_types::{MessageCode, MessageRef, UpstreamDetail};
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;

    fn plain(rendered: String) -> String {
        rendered.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn reason_in(language: Language, reason: ConfigReason) -> String {
        install_language(language);
        plain(config_reason_text(&reason, "test.step", &[]))
    }

    fn coded(name: &'static str) -> ConfigReason {
        ConfigReason::Coded(MessageRef::new(MessageCode::from_static("config", name)))
    }

    fn not_json_with_cause() -> MessageRef {
        MessageRef::new(MessageCode::from_static("config", "not_json"))
            .with_detail(UpstreamDetail::from_redacted("expected value"))
    }

    fn count(bounds: ValueBounds) -> ConfigReason {
        ConfigReason::CountOutOfRange(bounds)
    }

    fn form() -> Vec<FormField> {
        vec![
            FormField::Text {
                key: "title",
                label: "Stream title",
                placeholder: "",
            },
            FormField::Text {
                key: "category_id",
                label: "Category ID (numeric)",
                placeholder: "",
            },
            FormField::Text {
                key: "scene",
                label: "Scene",
                placeholder: "",
            },
        ]
    }

    fn range(bounds: ValueBounds) -> ConfigReason {
        ConfigReason::OutOfRange(bounds)
    }

    fn length(bounds: ValueBounds) -> ConfigReason {
        ConfigReason::LengthOutOfRange(bounds)
    }

    const UNBOUNDED: ValueBounds = ValueBounds {
        min: None,
        max: None,
    };

    mod config_reason_text {
        use super::*;

        #[rstest]
        #[case::required(ConfigReason::Required, "Required")]
        #[case::not_a_number(ConfigReason::NotANumber, "Must be a number")]
        #[case::range_between(range(ValueBounds::between(1, 10080)), "Must be between 1 and 10080")]
        #[case::range_at_least(range(ValueBounds::at_least(-1)), "Must be at least -1")]
        #[case::range_at_most(range(ValueBounds::at_most(100)), "Must be at most 100")]
        #[case::range_unbounded(range(UNBOUNDED), "Out of the allowed range")]
        #[case::length_between(
            length(ValueBounds::between(1, 140)),
            "Must be 1 to 140 characters long"
        )]
        #[case::length_at_least_one(
            length(ValueBounds::at_least(1)),
            "Must be at least 1 character long"
        )]
        #[case::length_at_most_one(
            length(ValueBounds::at_most(1)),
            "Must be at most 1 character long"
        )]
        #[case::length_at_most_two(
            length(ValueBounds::at_most(2)),
            "Must be at most 2 characters long"
        )]
        #[case::length_at_most_many(
            length(ValueBounds::at_most(500)),
            "Must be at most 500 characters long"
        )]
        #[case::length_unbounded(length(UNBOUNDED), "Out of the allowed range")]
        #[case::choices(
            ConfigReason::choices(["public", "unlisted", "private"]),
            "Must be one of: public, unlisted, private"
        )]
        #[case::coded(coded("not_a_datetime"), "Must be a date and time or a unix timestamp")]
        #[case::coded_with_detail(
            ConfigReason::Coded(not_json_with_cause()),
            "Must be valid JSON (expected value)"
        )]
        #[case::not_text(ConfigReason::NotText, "Must be text")]
        #[case::count_between(count(ValueBounds::between(2, 10)), "Must list 2 to 10 items")]
        #[case::count_at_least_one(count(ValueBounds::at_least(1)), "Must list at least 1 item")]
        #[case::count_at_least_many(count(ValueBounds::at_least(2)), "Must list at least 2 items")]
        #[case::count_at_most_one(count(ValueBounds::at_most(1)), "Must list at most 1 item")]
        #[case::count_at_most_many(count(ValueBounds::at_most(25)), "Must list at most 25 items")]
        #[case::count_unbounded(count(UNBOUNDED), "Out of the allowed range")]
        fn renders_english_sentence(#[case] reason: ConfigReason, #[case] expected: &str) {
            assert_eq!(reason_in(Language::En, reason), expected);
        }

        #[rstest]
        #[case::required(ConfigReason::Required, "Обов'язкове поле")]
        #[case::not_a_number(ConfigReason::NotANumber, "Має бути числом")]
        #[case::range_between(range(ValueBounds::between(1, 10)), "Має бути від 1 до 10")]
        #[case::range_at_least(range(ValueBounds::at_least(-1)), "Має бути не менше ніж -1")]
        #[case::range_at_most(range(ValueBounds::at_most(100)), "Має бути не більше ніж 100")]
        #[case::range_unbounded(range(UNBOUNDED), "Значення поза допустимими межами")]
        #[case::length_between(
            length(ValueBounds::between(1, 140)),
            "Довжина має бути від 1 до 140 символів"
        )]
        #[case::length_at_least_one(length(ValueBounds::at_least(1)), "Щонайменше 1 символ")]
        #[case::length_at_least_few(length(ValueBounds::at_least(2)), "Щонайменше 2 символи")]
        #[case::length_at_least_many(length(ValueBounds::at_least(5)), "Щонайменше 5 символів")]
        #[case::length_at_most_one(length(ValueBounds::at_most(1)), "Щонайбільше 1 символ")]
        #[case::length_at_most_few(length(ValueBounds::at_most(2)), "Щонайбільше 2 символи")]
        #[case::length_at_most_many(length(ValueBounds::at_most(5)), "Щонайбільше 5 символів")]
        #[case::choices(
            ConfigReason::choices(["public", "private"]),
            "Допустимі значення: public, private"
        )]
        #[case::coded(coded("not_json"), "Має бути коректним JSON")]
        #[case::not_text(ConfigReason::NotText, "Має бути текстом")]
        #[case::count_between(
            count(ValueBounds::between(1, 5)),
            "Має містити від 1 до 5 елементів"
        )]
        #[case::count_at_least_one(count(ValueBounds::at_least(1)), "Щонайменше 1 елемент")]
        #[case::count_at_least_few(count(ValueBounds::at_least(2)), "Щонайменше 2 елементи")]
        #[case::count_at_least_many(count(ValueBounds::at_least(5)), "Щонайменше 5 елементів")]
        #[case::count_at_most_one(count(ValueBounds::at_most(1)), "Щонайбільше 1 елемент")]
        #[case::count_at_most_few(count(ValueBounds::at_most(2)), "Щонайбільше 2 елементи")]
        #[case::count_at_most_many(count(ValueBounds::at_most(5)), "Щонайбільше 5 елементів")]
        fn renders_ukrainian_sentence(#[case] reason: ConfigReason, #[case] expected: &str) {
            assert_eq!(reason_in(Language::Uk, reason), expected);
        }

        #[rstest]
        #[case::en(
            Language::En,
            "Fill in at least one of: Stream title, Category ID, tags"
        )]
        #[case::uk(
            Language::Uk,
            "Заповніть хоча б одне з полів: Stream title, Category ID, tags"
        )]
        fn any_of_names_fields_by_form_label_or_key(
            #[case] language: Language,
            #[case] expected: &str,
        ) {
            let reason = ConfigReason::any_of(["title", "category_id", "tags"]);
            install_language(language);

            assert_eq!(
                plain(config_reason_text(&reason, "test.step", &form())),
                expected
            );
        }
    }

    mod config_problem_text {
        use super::*;

        #[rstest]
        #[case::labelled_field(
            ConfigProblem::field("scene", ConfigReason::Required),
            "Required (Scene)"
        )]
        #[case::field_off_form(
            ConfigProblem::field("volume", ConfigReason::Required),
            "Required (volume)"
        )]
        #[case::whole_config(ConfigProblem::whole(ConfigReason::Required), "Required")]
        #[case::coded_with_detail(
            ConfigProblem::field("scene", ConfigReason::Coded(not_json_with_cause())),
            "Must be valid JSON (Scene) (expected value)"
        )]
        fn names_field_after_reason(#[case] problem: ConfigProblem, #[case] expected: &str) {
            install_language(Language::En);

            assert_eq!(
                plain(config_problem_text(&problem, "test.step", &form())),
                expected
            );
        }
    }
}
