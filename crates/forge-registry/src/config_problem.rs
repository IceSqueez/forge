use std::fmt;

use forge_types::MessageRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueBounds {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl ValueBounds {
    pub const UNBOUNDED: Self = Self {
        min: None,
        max: None,
    };

    pub fn admits_whole(&self, value: i64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }

    pub fn admits(&self, value: f64) -> bool {
        self.min.is_none_or(|min| value >= min as f64)
            && self.max.is_none_or(|max| value <= max as f64)
    }

    pub fn between(min: impl TryInto<i64>, max: impl TryInto<i64>) -> Self {
        Self {
            min: Some(saturating_bound(min)),
            max: Some(saturating_bound(max)),
        }
    }

    pub fn at_least(min: impl TryInto<i64>) -> Self {
        Self {
            min: Some(saturating_bound(min)),
            max: None,
        }
    }

    pub fn at_most(max: impl TryInto<i64>) -> Self {
        Self {
            min: None,
            max: Some(saturating_bound(max)),
        }
    }
}

fn saturating_bound(value: impl TryInto<i64>) -> i64 {
    value.try_into().unwrap_or(i64::MAX)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigReason {
    Required,
    OutOfRange(ValueBounds),
    LengthOutOfRange(ValueBounds),
    CountOutOfRange(ValueBounds),
    NotANumber,
    NotText,
    InvalidChoice(Vec<String>),
    AnyOfRequired(Vec<String>),
    Coded(MessageRef),
}

impl ConfigReason {
    pub fn choices<I, S>(choices: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::InvalidChoice(choices.into_iter().map(Into::into).collect())
    }

    pub fn any_of<I, S>(fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::AnyOfRequired(fields.into_iter().map(Into::into).collect())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigProblem {
    pub field: Option<String>,
    pub reason: ConfigReason,
}

impl ConfigProblem {
    pub fn field(field: impl Into<String>, reason: ConfigReason) -> Self {
        Self {
            field: Some(field.into()),
            reason,
        }
    }

    pub fn whole(reason: ConfigReason) -> Self {
        Self {
            field: None,
            reason,
        }
    }
}

impl fmt::Display for ValueBounds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.min, self.max) {
            (Some(min), Some(max)) => write!(f, "between {min} and {max}"),
            (Some(min), None) => write!(f, "at least {min}"),
            (None, Some(max)) => write!(f, "at most {max}"),
            (None, None) => f.write_str("within its allowed range"),
        }
    }
}

impl fmt::Display for ConfigReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Required => f.write_str("is required"),
            Self::OutOfRange(bounds) => write!(f, "must be {bounds}"),
            Self::LengthOutOfRange(bounds) => write!(f, "must be {bounds} characters long"),
            Self::CountOutOfRange(bounds) => write!(f, "must list {bounds} items"),
            Self::NotANumber => f.write_str("must be a number"),
            Self::NotText => f.write_str("must be text"),
            Self::InvalidChoice(choices) => write!(f, "must be one of: {}", choices.join(", ")),
            Self::AnyOfRequired(fields) => {
                write!(f, "needs at least one of: {}", fields.join(", "))
            }
            Self::Coded(message) => write!(f, "is invalid: {}", message.code()),
        }
    }
}

impl fmt::Display for ConfigProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.field, &self.reason) {
            (Some(field), reason) => write!(f, "'{field}' {reason}"),
            (None, reason @ ConfigReason::AnyOfRequired(_)) => write!(f, "step {reason}"),
            (None, reason) => write!(f, "value {reason}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::config_messages::{invalid_id, step_rejected};
    use crate::error::RegistryError;

    mod display {
        use super::*;

        fn keyed(reason: ConfigReason) -> ConfigProblem {
            ConfigProblem::field("k", reason)
        }

        #[rstest]
        #[case::field_required(keyed(ConfigReason::Required), "'k' is required")]
        #[case::value_required(ConfigProblem::whole(ConfigReason::Required), "value is required")]
        #[case::field_coded(keyed(invalid_id()), "'k' is invalid: config.invalid_id")]
        #[case::value_coded(
            ConfigProblem::whole(invalid_id()),
            "value is invalid: config.invalid_id"
        )]
        #[case::field_between(
            keyed(ConfigReason::OutOfRange(ValueBounds::between(1, 10))),
            "'k' must be between 1 and 10"
        )]
        #[case::field_at_least(keyed(ConfigReason::OutOfRange(ValueBounds::at_least(-1))), "'k' must be at least -1")]
        #[case::field_at_most(
            keyed(ConfigReason::OutOfRange(ValueBounds::at_most(5))),
            "'k' must be at most 5"
        )]
        #[case::field_unbounded(
            keyed(ConfigReason::OutOfRange(ValueBounds::UNBOUNDED)),
            "'k' must be within its allowed range"
        )]
        #[case::field_length(
            keyed(ConfigReason::LengthOutOfRange(ValueBounds::at_most(100))),
            "'k' must be at most 100 characters long"
        )]
        #[case::field_not_a_number(keyed(ConfigReason::NotANumber), "'k' must be a number")]
        #[case::field_not_text(keyed(ConfigReason::NotText), "'k' must be text")]
        #[case::field_count(
            keyed(ConfigReason::CountOutOfRange(ValueBounds::at_most(25))),
            "'k' must list at most 25 items"
        )]
        #[case::step_any_of(ConfigProblem::whole(ConfigReason::any_of(["title", "cost"])), "step needs at least one of: title, cost")]
        #[case::field_choices(keyed(ConfigReason::choices(["public", "unlisted"])), "'k' must be one of: public, unlisted")]
        fn prefixes_subject_before_reason(#[case] problem: ConfigProblem, #[case] expected: &str) {
            assert_eq!(problem.to_string(), expected);
        }
    }

    mod value_bounds {
        use super::*;

        #[test]
        fn between_saturates_max_beyond_i64_to_i64_max() {
            assert_eq!(ValueBounds::between(-3_i32, usize::MAX).max, Some(i64::MAX));
        }

        #[test]
        fn between_keeps_in_range_min() {
            assert_eq!(ValueBounds::between(-3_i32, usize::MAX).min, Some(-3));
        }

        #[test]
        fn at_least_saturates_min_beyond_i64_to_i64_max() {
            assert_eq!(ValueBounds::at_least(u64::MAX).min, Some(i64::MAX));
        }

        #[rstest]
        #[case::min(ValueBounds::between(1, 10), 1)]
        #[case::max(ValueBounds::between(1, 10), 10)]
        #[case::at_least_open_top(ValueBounds::at_least(1), i64::MAX)]
        #[case::at_most_open_bottom(ValueBounds::at_most(10), i64::MIN)]
        #[case::unbounded_min(ValueBounds::UNBOUNDED, i64::MIN)]
        #[case::unbounded_max(ValueBounds::UNBOUNDED, i64::MAX)]
        fn admits_whole_includes_each_bound(#[case] bounds: ValueBounds, #[case] value: i64) {
            assert!(bounds.admits_whole(value));
        }

        #[rstest]
        #[case::below_min(ValueBounds::between(1, 10), 0)]
        #[case::above_max(ValueBounds::between(1, 10), 11)]
        #[case::below_at_least(ValueBounds::at_least(1), 0)]
        #[case::above_at_most(ValueBounds::at_most(10), 11)]
        fn admits_whole_excludes_one_past_each_bound(
            #[case] bounds: ValueBounds,
            #[case] value: i64,
        ) {
            assert!(!bounds.admits_whole(value));
        }

        #[rstest]
        #[case::min(ValueBounds::between(1, 10), 1.0)]
        #[case::inside(ValueBounds::between(1, 10), 5.5)]
        #[case::max(ValueBounds::between(1, 10), 10.0)]
        #[case::at_least_open_top(ValueBounds::at_least(1), f64::MAX)]
        #[case::at_most_open_bottom(ValueBounds::at_most(10), f64::MIN)]
        fn admits_includes_each_bound(#[case] bounds: ValueBounds, #[case] value: f64) {
            assert!(bounds.admits(value));
        }

        #[rstest]
        #[case::below_min(0.999)]
        #[case::above_max(10.001)]
        fn admits_excludes_fractions_past_bounds(#[case] value: f64) {
            assert!(!ValueBounds::between(1, 10).admits(value));
        }

        #[test]
        fn admits_refuses_nan() {
            assert!(!ValueBounds::between(1, 10).admits(f64::NAN));
        }
    }

    mod into_config_problem {
        use super::*;

        #[test]
        fn keeps_invalid_config_problem_intact() {
            let problem = ConfigProblem::field("volume", ConfigReason::NotANumber);

            assert_eq!(
                RegistryError::InvalidConfig(problem.clone()).into_config_problem(),
                problem
            );
        }

        #[rstest]
        #[case::duplicate_id(RegistryError::DuplicateId("a.b".to_owned()))]
        #[case::unknown_kind_id(RegistryError::UnknownKindId("a.b".to_owned()))]
        #[case::depth_exceeded(RegistryError::DepthExceeded(9))]
        #[case::invalid_remap(RegistryError::InvalidRemap {
            namespace: "action".to_owned(),
            value: "x".to_owned(),
        })]
        #[case::runner_init(RegistryError::RunnerInit("boom".to_owned()))]
        fn folds_other_errors_into_whole_config_rejection(#[case] error: RegistryError) {
            assert_eq!(
                error.into_config_problem(),
                ConfigProblem::whole(step_rejected())
            );
        }
    }
}
