use forge_registry::{ConfigReason, FieldLiteral, FormField, TypedField, ValueBounds};
use forge_types::Variant;

use crate::vocabulary::config_keys;

const REASON_MAX_CHARS: usize = 100;

pub(super) struct BanReasonField;

pub(super) const REASON: BanReasonField = BanReasonField;

fn moderator_reason(text: &str) -> Option<String> {
    let reason: String = text.trim().chars().take(REASON_MAX_CHARS).collect();
    (!reason.is_empty()).then_some(reason)
}

impl TypedField for BanReasonField {
    type Value = Option<String>;

    fn key(&self) -> &'static str {
        config_keys::REASON
    }

    fn form_field(&self) -> FormField {
        FormField::Text {
            key: config_keys::REASON,
            label: "Reason (optional, max 100 chars)",
            placeholder: "",
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(String::new())
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Option<String>>, ConfigReason> {
        let Variant::String(text) = value else {
            return Err(ConfigReason::NotText);
        };
        if let Some(template) = FieldLiteral::of_text(text) {
            return Ok(template);
        }
        if text.chars().count() > REASON_MAX_CHARS {
            return Err(ConfigReason::LengthOutOfRange(ValueBounds::at_most(
                REASON_MAX_CHARS,
            )));
        }
        Ok(FieldLiteral::Value(moderator_reason(text)))
    }

    fn parse_text(&self, text: &str) -> Result<Option<String>, ConfigReason> {
        Ok(moderator_reason(text))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_registry::{ConfigProblem, Interpolation};
    use forge_types::{ArgStack, SubActionConfig};
    use rstest::rstest;

    use super::*;

    fn reason_config(reason: Variant) -> SubActionConfig {
        BTreeMap::from([(config_keys::REASON.to_owned(), reason)])
    }

    fn text(reason: &str) -> SubActionConfig {
        reason_config(Variant::String(reason.to_owned()))
    }

    mod edit_check {
        use super::*;

        fn check(config: &SubActionConfig) -> Result<(), ConfigProblem> {
            REASON.peek(config, Interpolation::Deferred).map(|_| ())
        }

        #[rstest]
        #[case::absent(BTreeMap::new())]
        #[case::blank(text(""))]
        #[case::at_limit(text(&"a".repeat(100)))]
        #[case::multibyte_at_limit(text(&"ї".repeat(100)))]
        #[case::template(text("%reason%"))]
        fn accepts_reason(#[case] config: SubActionConfig) {
            assert_eq!(check(&config), Ok(()));
        }

        #[rstest]
        #[case::one_over_limit(text(&"a".repeat(101)))]
        #[case::multibyte_one_over_limit(text(&"ї".repeat(101)))]
        fn rejects_over_long_reason(#[case] config: SubActionConfig) {
            assert_eq!(
                check(&config),
                Err(ConfigProblem::field(
                    config_keys::REASON,
                    ConfigReason::LengthOutOfRange(ValueBounds::at_most(REASON_MAX_CHARS))
                ))
            );
        }

        #[rstest]
        #[case::integer(Variant::Int(7))]
        #[case::bool(Variant::Bool(true))]
        fn rejects_non_text_reason(#[case] reason: Variant) {
            assert_eq!(
                check(&reason_config(reason)),
                Err(ConfigProblem::field(
                    config_keys::REASON,
                    ConfigReason::NotText
                ))
            );
        }
    }

    mod read {
        use super::*;

        fn stack() -> ArgStack {
            ArgStack::new()
                .set(
                    "why".to_owned(),
                    Variant::String("  spam links ".to_owned()),
                )
                .set("nothing".to_owned(), Variant::String("   ".to_owned()))
        }

        #[rstest]
        #[case::template(text("%why%"), "spam links")]
        #[case::text_around_template(text("rule 3: %why%"), "rule 3:   spam links")]
        #[case::padded_plain(text("  plain  "), "plain")]
        fn trims_resolved_reason(#[case] config: SubActionConfig, #[case] expected: &str) {
            assert_eq!(
                REASON.read(&config, &stack()).unwrap().as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::blank_template(text("%nothing%"))]
        #[case::whitespace(text("   "))]
        #[case::empty(text(""))]
        #[case::absent(BTreeMap::new())]
        fn drops_blank_reason(#[case] config: SubActionConfig) {
            assert_eq!(REASON.read(&config, &stack()).unwrap(), None);
        }

        #[test]
        fn truncates_resolved_reason_to_limit() {
            let stack = ArgStack::new().set("why".to_owned(), Variant::String("ї".repeat(150)));

            let reason = REASON.read(&text("%why%"), &stack).unwrap();

            assert_eq!(reason, Some("ї".repeat(100)));
        }
    }
}
