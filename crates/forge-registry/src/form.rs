use std::ops::RangeInclusive;

use crate::duration_bounds::DurationBounds;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLanguage {
    Rhai,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeKind {
    Expression,
    Script,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmountUnit {
    pub value: &'static str,
    pub base_units: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitAmountBounds {
    pub min: i64,
    pub max_base_units: u64,
    pub units: &'static [AmountUnit],
}

impl UnitAmountBounds {
    pub fn unit_or_first(&self, value: &str) -> Option<&'static AmountUnit> {
        self.units
            .iter()
            .find(|unit| unit.value == value)
            .or_else(|| self.units.first())
    }

    pub fn range_for(&self, unit: &str) -> RangeInclusive<i64> {
        let base_units = self
            .unit_or_first(unit)
            .map_or(1, |unit| unit.base_units.max(1));
        let max = i64::try_from(self.max_base_units / base_units).unwrap_or(i64::MAX);
        self.min..=max.max(self.min)
    }
}

#[derive(Debug, Clone)]
pub enum FormField {
    Text {
        key: &'static str,
        label: &'static str,
        placeholder: &'static str,
    },
    TextArea {
        key: &'static str,
        label: &'static str,
    },
    Code {
        key: &'static str,
        label: &'static str,
        language: CodeLanguage,
        kind: CodeKind,
    },
    Integer {
        key: &'static str,
        label: &'static str,
        min: i64,
        max: i64,
    },
    OneBasedInteger {
        key: &'static str,
        label: &'static str,
        count: i64,
    },
    Slider {
        key: &'static str,
        label: &'static str,
        min: i64,
        max: i64,
        unit: &'static str,
    },
    Toggle {
        key: &'static str,
        label: &'static str,
    },
    FilePicker {
        key: &'static str,
        label: &'static str,
    },
    DateTime {
        key: &'static str,
        label: &'static str,
    },
    Select {
        key: &'static str,
        label: &'static str,
        options: &'static [&'static str],
    },
    UnitAmount {
        key: &'static str,
        label: &'static str,
        unit_key: &'static str,
        bounds: UnitAmountBounds,
    },
    Duration {
        key: &'static str,
        label: &'static str,
        bounds: DurationBounds,
    },
    DynamicSelect {
        key: &'static str,
        label: &'static str,
        options_key: &'static str,
    },
    DependentSelect {
        key: &'static str,
        label: &'static str,
        options_prefix: &'static str,
        depends_on: &'static str,
    },
    Swatch {
        key: &'static str,
        label: &'static str,
        options: &'static [&'static str],
    },
    Optional {
        key: &'static str,
        label: &'static str,
        inner: Box<FormField>,
    },
    SubChain {
        key: &'static str,
        label: &'static str,
    },
    CaseList {
        key: &'static str,
        label: &'static str,
    },
}

impl FormField {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Text { key, .. }
            | Self::TextArea { key, .. }
            | Self::Code { key, .. }
            | Self::Integer { key, .. }
            | Self::OneBasedInteger { key, .. }
            | Self::Slider { key, .. }
            | Self::Toggle { key, .. }
            | Self::FilePicker { key, .. }
            | Self::DateTime { key, .. }
            | Self::Select { key, .. }
            | Self::UnitAmount { key, .. }
            | Self::Duration { key, .. }
            | Self::DynamicSelect { key, .. }
            | Self::DependentSelect { key, .. }
            | Self::Swatch { key, .. }
            | Self::Optional { key, .. }
            | Self::SubChain { key, .. }
            | Self::CaseList { key, .. } => key,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Text { label, .. }
            | Self::TextArea { label, .. }
            | Self::Code { label, .. }
            | Self::Integer { label, .. }
            | Self::OneBasedInteger { label, .. }
            | Self::Slider { label, .. }
            | Self::Toggle { label, .. }
            | Self::FilePicker { label, .. }
            | Self::DateTime { label, .. }
            | Self::Select { label, .. }
            | Self::UnitAmount { label, .. }
            | Self::Duration { label, .. }
            | Self::DynamicSelect { label, .. }
            | Self::DependentSelect { label, .. }
            | Self::Swatch { label, .. }
            | Self::Optional { label, .. }
            | Self::SubChain { label, .. }
            | Self::CaseList { label, .. } => label,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const SECONDS_PER_DAY: u64 = 86_400;

    const CLOCK_BOUNDS: UnitAmountBounds = UnitAmountBounds {
        min: 1,
        max_base_units: 365 * SECONDS_PER_DAY,
        units: &[
            AmountUnit {
                value: "minutes",
                base_units: 60,
            },
            AmountUnit {
                value: "hours",
                base_units: 3_600,
            },
            AmountUnit {
                value: "days",
                base_units: SECONDS_PER_DAY,
            },
        ],
    };

    fn one_unit(value: &'static str, base_units: u64) -> &'static [AmountUnit] {
        Box::leak(Box::new([AmountUnit { value, base_units }]))
    }

    fn single_unit_bounds(min: i64, max_base_units: u64, base_units: u64) -> UnitAmountBounds {
        UnitAmountBounds {
            min,
            max_base_units,
            units: one_unit("units", base_units),
        }
    }

    const NO_UNITS: UnitAmountBounds = UnitAmountBounds {
        min: 1,
        max_base_units: 90,
        units: &[],
    };

    mod range_for {
        use super::*;

        #[rstest]
        #[case::minutes("minutes", 1..=525_600)]
        #[case::hours("hours", 1..=8_760)]
        #[case::days("days", 1..=365)]
        fn caps_each_unit_at_shared_total_expressed_in_that_unit(
            #[case] unit: &str,
            #[case] expected: RangeInclusive<i64>,
        ) {
            assert_eq!(CLOCK_BOUNDS.range_for(unit), expected);
        }

        #[rstest]
        #[case::unknown("weeks")]
        #[case::empty("")]
        #[case::other_case("Days")]
        #[case::padded(" hours")]
        fn uses_first_unit_when_unit_is_unlisted(#[case] unit: &str) {
            assert_eq!(
                CLOCK_BOUNDS.range_for(unit),
                CLOCK_BOUNDS.range_for("minutes")
            );
        }

        #[test]
        fn rounds_total_unit_does_not_divide_down_to_whole_units() {
            assert_eq!(single_unit_bounds(1, 100, 30).range_for("units"), 1..=3);
        }

        #[test]
        fn counts_zero_sized_unit_as_one_base_unit() {
            assert_eq!(single_unit_bounds(0, 500, 0).range_for("units"), 0..=500);
        }

        #[rstest]
        #[case::total_below_one_unit(59, 1..=1)]
        #[case::total_of_one_unit(60, 1..=1)]
        #[case::total_of_two_units(120, 1..=2)]
        #[case::zero_total(0, 1..=1)]
        fn never_drops_end_below_minimum(
            #[case] max_base_units: u64,
            #[case] expected: RangeInclusive<i64>,
        ) {
            assert_eq!(
                single_unit_bounds(1, max_base_units, 60).range_for("units"),
                expected
            );
        }

        #[test]
        fn spans_whole_total_when_no_units_are_listed() {
            assert_eq!(NO_UNITS.range_for("minutes"), 1..=90);
        }

        #[test]
        fn saturates_at_i64_max_when_total_exceeds_i64() {
            assert_eq!(
                *single_unit_bounds(1, u64::MAX, 1).range_for("units").end(),
                i64::MAX
            );
        }
    }

    mod unit_or_first {
        use super::*;

        #[test]
        fn finds_named_unit() {
            assert_eq!(
                CLOCK_BOUNDS.unit_or_first("hours").map(|unit| unit.value),
                Some("hours")
            );
        }

        #[test]
        fn falls_back_to_first_unit_when_unit_is_unlisted() {
            assert_eq!(
                CLOCK_BOUNDS
                    .unit_or_first("fortnights")
                    .map(|unit| unit.value),
                Some("minutes")
            );
        }

        #[test]
        fn returns_none_when_no_units_are_listed() {
            assert!(NO_UNITS.unit_or_first("minutes").is_none());
        }
    }
}
