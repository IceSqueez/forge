use std::collections::BTreeMap;

use forge_types::{SubActionConfig, Variant};

use crate::config_problem::ConfigReason;
use crate::error::RegistryError;
use crate::run_context::RunContext;

pub trait SubActionConfigExt {
    fn str(&self, key: &str) -> Option<&str>;
    fn str_nonempty(&self, key: &str) -> Option<&str>;
    fn int(&self, key: &str) -> Option<i64>;
    fn float(&self, key: &str) -> Option<f64>;
    fn bool(&self, key: &str) -> Option<bool>;
    fn array(&self, key: &str) -> Option<&[Variant]>;
    fn object(&self, key: &str) -> Option<&BTreeMap<String, Variant>>;

    fn require_str(&self, key: &str) -> Result<&str, RegistryError>;
    fn require_int(&self, key: &str) -> Result<i64, RegistryError>;
    fn require_float(&self, key: &str) -> Result<f64, RegistryError>;
    fn require_bool(&self, key: &str) -> Result<bool, RegistryError>;
    fn require_array(&self, key: &str) -> Result<&[Variant], RegistryError>;
    fn require_object(&self, key: &str) -> Result<&BTreeMap<String, Variant>, RegistryError>;
}

fn missing(key: &str) -> RegistryError {
    RegistryError::invalid_field(key, ConfigReason::Required)
}

impl SubActionConfigExt for SubActionConfig {
    fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.as_str())
    }

    fn str_nonempty(&self, key: &str) -> Option<&str> {
        self.str(key).filter(|s| !s.is_empty())
    }

    fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.as_int())
    }

    fn float(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| v.as_float())
    }

    fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(|v| v.as_bool())
    }

    fn array(&self, key: &str) -> Option<&[Variant]> {
        self.get(key).and_then(|v| v.as_array())
    }

    fn object(&self, key: &str) -> Option<&BTreeMap<String, Variant>> {
        self.get(key).and_then(|v| v.as_object())
    }

    fn require_str(&self, key: &str) -> Result<&str, RegistryError> {
        self.str_nonempty(key).ok_or_else(|| missing(key))
    }

    fn require_int(&self, key: &str) -> Result<i64, RegistryError> {
        self.int(key).ok_or_else(|| missing(key))
    }

    fn require_float(&self, key: &str) -> Result<f64, RegistryError> {
        self.float(key).ok_or_else(|| missing(key))
    }

    fn require_bool(&self, key: &str) -> Result<bool, RegistryError> {
        self.bool(key).ok_or_else(|| missing(key))
    }

    fn require_array(&self, key: &str) -> Result<&[Variant], RegistryError> {
        self.array(key).ok_or_else(|| missing(key))
    }

    fn require_object(&self, key: &str) -> Result<&BTreeMap<String, Variant>, RegistryError> {
        self.object(key).ok_or_else(|| missing(key))
    }
}

pub fn interpolated_text(
    config: &SubActionConfig,
    key: &str,
    ctx: &RunContext<'_>,
) -> Option<String> {
    config
        .str(key)
        .map(|template| ctx.arg_stack.interpolate(template).trim().to_owned())
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::config_problem::ConfigProblem;
    use forge_events::test_support::NullPublisher;
    use forge_types::{ArgStack, EventId, Variant};

    fn cfg(value: Variant) -> SubActionConfig {
        let mut c = SubActionConfig::new();
        c.insert("k".to_owned(), value);
        c
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod numeric_getters {
        use super::*;

        #[test]
        fn int_reads_int() {
            assert_eq!(cfg(Variant::Int(5)).int("k"), Some(5));
        }

        #[test]
        fn int_refuses_float() {
            assert_eq!(cfg(Variant::Float(5.0)).int("k"), None);
        }

        #[test]
        fn float_reads_float() {
            assert_eq!(cfg(Variant::Float(2.5)).float("k"), Some(2.5));
        }

        #[test]
        fn float_refuses_int() {
            assert_eq!(cfg(Variant::Int(2)).float("k"), None);
        }
    }

    mod optional_getters {
        use super::*;

        #[rstest]
        #[case::str(|c: &SubActionConfig| c.str("k").is_none())]
        #[case::str_nonempty(|c: &SubActionConfig| c.str_nonempty("k").is_none())]
        #[case::int(|c: &SubActionConfig| c.int("k").is_none())]
        #[case::float(|c: &SubActionConfig| c.float("k").is_none())]
        #[case::bool(|c: &SubActionConfig| c.bool("k").is_none())]
        #[case::array(|c: &SubActionConfig| c.array("k").is_none())]
        #[case::object(|c: &SubActionConfig| c.object("k").is_none())]
        fn return_none_for_absent_key(#[case] reads_none: fn(&SubActionConfig) -> bool) {
            assert!(reads_none(&SubActionConfig::new()));
        }
    }

    mod str_nonempty {
        use super::*;

        #[test]
        fn str_keeps_empty_string() {
            assert_eq!(cfg(text("")).str("k"), Some(""));
        }

        #[test]
        fn rejects_empty_string() {
            assert_eq!(cfg(text("")).str_nonempty("k"), None);
        }

        #[test]
        fn keeps_whitespace_only() {
            assert_eq!(cfg(text("   ")).str_nonempty("k"), Some("   "));
        }
    }

    mod require_getters {
        use super::*;

        #[rstest]
        #[case::str(|c: &SubActionConfig| c.require_str("k").err())]
        #[case::int(|c: &SubActionConfig| c.require_int("k").err())]
        #[case::float(|c: &SubActionConfig| c.require_float("k").err())]
        #[case::bool(|c: &SubActionConfig| c.require_bool("k").err())]
        #[case::array(|c: &SubActionConfig| c.require_array("k").err())]
        #[case::object(|c: &SubActionConfig| c.require_object("k").err())]
        fn name_missing_field_in_error(
            #[case] require: fn(&SubActionConfig) -> Option<RegistryError>,
        ) {
            assert!(matches!(
                require(&SubActionConfig::new()),
                Some(RegistryError::InvalidConfig(ConfigProblem {
                    field: Some(ref key),
                    reason: ConfigReason::Required,
                })) if key == "k"
            ));
        }

        #[test]
        fn require_str_treats_present_empty_string_as_missing() {
            assert!(matches!(
                cfg(text("")).require_str("k"),
                Err(RegistryError::InvalidConfig(ConfigProblem {
                    reason: ConfigReason::Required,
                    ..
                }))
            ));
        }

        #[test]
        fn require_str_keeps_whitespace_only() {
            assert_eq!(cfg(text("  ")).require_str("k").ok(), Some("  "));
        }
    }

    mod interpolated_text {
        use super::*;

        #[rstest]
        #[case::interpolates_and_trims_reference(cfg(text("%user_name%")), "Alice")]
        #[case::trims_literal(cfg(text("  Олена  ")), "Олена")]
        fn reads_trimmed_interpolated_text(
            #[case] config: SubActionConfig,
            #[case] expected: &str,
        ) {
            let stack = ArgStack::new().set("user_name".to_owned(), text("  Alice "));
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

            assert_eq!(
                super::super::interpolated_text(&config, "k", &ctx).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::blank_after_interpolation(cfg(text("%blank%")))]
        #[case::whitespace(cfg(text("   ")))]
        #[case::empty(cfg(text("")))]
        #[case::non_string(cfg(Variant::Int(7)))]
        #[case::absent(SubActionConfig::new())]
        fn returns_none_for_blank_or_non_string_value(#[case] config: SubActionConfig) {
            let stack = ArgStack::new().set("blank".to_owned(), text("   "));
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

            assert_eq!(super::super::interpolated_text(&config, "k", &ctx), None);
        }
    }
}
