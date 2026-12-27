use std::ops::RangeInclusive;
use std::time::Duration;

use crate::form::AmountUnit;

pub const DURATION_UNIT_MILLISECONDS: &str = "ms";
pub const DURATION_UNIT_SECONDS: &str = "seconds";
pub const DURATION_UNIT_MINUTES: &str = "minutes";
pub const DURATION_UNIT_HOURS: &str = "hours";
pub const DURATION_UNIT_DAYS: &str = "days";

const MILLIS_PER_MILLISECOND: u64 = 1;
const MILLIS_PER_SECOND: u64 = 1_000;
pub const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;
const HOURS_PER_DAY: u64 = 24;
pub const SECONDS_PER_HOUR: u64 = MINUTES_PER_HOUR * SECONDS_PER_MINUTE;
pub const SECONDS_PER_DAY: u64 = HOURS_PER_DAY * SECONDS_PER_HOUR;
const MILLIS_PER_MINUTE: u64 = SECONDS_PER_MINUTE * MILLIS_PER_SECOND;
const MILLIS_PER_HOUR: u64 = MINUTES_PER_HOUR * MILLIS_PER_MINUTE;
const MILLIS_PER_DAY: u64 = HOURS_PER_DAY * MILLIS_PER_HOUR;

const DURATION_UNITS: &[AmountUnit] = &[
    AmountUnit {
        value: DURATION_UNIT_MILLISECONDS,
        base_units: MILLIS_PER_MILLISECOND,
    },
    AmountUnit {
        value: DURATION_UNIT_SECONDS,
        base_units: MILLIS_PER_SECOND,
    },
    AmountUnit {
        value: DURATION_UNIT_MINUTES,
        base_units: MILLIS_PER_MINUTE,
    },
    AmountUnit {
        value: DURATION_UNIT_HOURS,
        base_units: MILLIS_PER_HOUR,
    },
    AmountUnit {
        value: DURATION_UNIT_DAYS,
        base_units: MILLIS_PER_DAY,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationBase {
    Milliseconds,
    Seconds,
    Minutes,
}

impl DurationBase {
    fn millis(self) -> u64 {
        match self {
            Self::Milliseconds => MILLIS_PER_MILLISECOND,
            Self::Seconds => MILLIS_PER_SECOND,
            Self::Minutes => MILLIS_PER_MINUTE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationBounds {
    pub min: i64,
    pub max: i64,
    pub base: DurationBase,
}

impl DurationBounds {
    pub const fn in_millis(min: i64, max: i64) -> Self {
        Self {
            min,
            max,
            base: DurationBase::Milliseconds,
        }
    }

    pub const fn in_seconds(min: i64, max: i64) -> Self {
        Self {
            min,
            max,
            base: DurationBase::Seconds,
        }
    }

    pub const fn in_minutes(min: i64, max: i64) -> Self {
        Self {
            min,
            max,
            base: DurationBase::Minutes,
        }
    }

    pub fn fitting_units(&self) -> impl DoubleEndedIterator<Item = &'static AmountUnit> + '_ {
        let base = self.base.millis();
        DURATION_UNITS.iter().filter(move |unit| {
            if unit.base_units < base || unit.base_units % base != 0 {
                return false;
            }
            let (start, end) = self.whole_amounts(unit);
            start <= end && (unit.base_units == base || end >= 1)
        })
    }

    pub fn duration_of(&self, stored: u64) -> Duration {
        Duration::from_millis(stored.saturating_mul(self.base.millis()))
    }

    pub fn unit_or_first(&self, value: &str) -> Option<&'static AmountUnit> {
        self.fitting_units()
            .find(|unit| unit.value == value)
            .or_else(|| self.fitting_units().next())
    }

    pub fn range_for(&self, unit: &str) -> RangeInclusive<i64> {
        match self.unit_or_first(unit) {
            Some(unit) => {
                let (start, end) = self.whole_amounts(unit);
                start..=end
            }
            None => self.min..=self.max.max(self.min),
        }
    }

    pub fn in_largest_exact_unit(&self, stored: i64) -> Option<(&'static AmountUnit, i64)> {
        let unit = if stored == 0 {
            self.fitting_units().next()
        } else {
            self.fitting_units()
                .rev()
                .find(|unit| stored % self.factor(unit) == 0)
        }?;
        Some((unit, stored / self.factor(unit)))
    }

    pub fn stored_amount(&self, unit: &str, amount: i64) -> i64 {
        let factor = self.unit_or_first(unit).map_or(1, |unit| self.factor(unit));
        amount.saturating_mul(factor)
    }

    pub fn nearest_amount_in(&self, amount: i64, from: &str, to: &str) -> i64 {
        let stored = self.stored_amount(from, amount);
        let factor = self.unit_or_first(to).map_or(1, |unit| self.factor(unit));
        let half = factor / 2;
        let nudged = if stored < 0 {
            stored.saturating_sub(half)
        } else {
            stored.saturating_add(half)
        };
        nudged / factor
    }

    fn unit_factor(&self, unit: &AmountUnit) -> u64 {
        (unit.base_units / self.base.millis()).max(1)
    }

    fn factor(&self, unit: &AmountUnit) -> i64 {
        i64::try_from(self.unit_factor(unit)).unwrap_or(i64::MAX)
    }

    fn whole_amounts(&self, unit: &AmountUnit) -> (i64, i64) {
        let factor = self.unit_factor(unit);
        let min = u64::try_from(self.min).unwrap_or(0);
        let max = u64::try_from(self.max).unwrap_or(0);
        (
            i64::try_from(min.div_ceil(factor)).unwrap_or(i64::MAX),
            i64::try_from(max / factor).unwrap_or(i64::MAX),
        )
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const POLL: DurationBounds = DurationBounds::in_millis(100, 30_000);
    const TIMEOUT: DurationBounds = DurationBounds::in_millis(100, 600_000);
    const BAN: DurationBounds = DurationBounds::in_seconds(1, 1_209_600);
    const INTERVAL: DurationBounds = DurationBounds::in_minutes(1, 1_440);
    const COOLDOWN: DurationBounds = DurationBounds::in_seconds(0, i64::MAX);

    const MS: &str = DURATION_UNIT_MILLISECONDS;
    const SEC: &str = DURATION_UNIT_SECONDS;
    const MIN: &str = DURATION_UNIT_MINUTES;
    const HOUR: &str = DURATION_UNIT_HOURS;
    const DAY: &str = DURATION_UNIT_DAYS;

    fn unit_values(bounds: DurationBounds) -> Vec<&'static str> {
        bounds.fitting_units().map(|unit| unit.value).collect()
    }

    mod fitting_units {
        use super::*;

        #[rstest]
        #[case::below_one_minute(DurationBounds::in_millis(100, 59_999), vec![MS, SEC])]
        #[case::one_minute(DurationBounds::in_millis(100, 60_000), vec![MS, SEC, MIN])]
        #[case::one_hour(DurationBounds::in_millis(100, 3_600_000), vec![MS, SEC, MIN, HOUR])]
        #[case::below_one_day_in_millis(
            DurationBounds::in_millis(100, 86_399_999),
            vec![MS, SEC, MIN, HOUR]
        )]
        #[case::one_day_in_millis(
            DurationBounds::in_millis(100, 86_400_000),
            vec![MS, SEC, MIN, HOUR, DAY]
        )]
        #[case::below_one_day_in_seconds(DurationBounds::in_seconds(0, 86_399), vec![SEC, MIN, HOUR])]
        #[case::one_day_in_seconds(
            DurationBounds::in_seconds(0, 86_400),
            vec![SEC, MIN, HOUR, DAY]
        )]
        #[case::below_one_day_in_minutes(DurationBounds::in_minutes(1, 1_439), vec![MIN, HOUR])]
        #[case::one_day_in_minutes(INTERVAL, vec![MIN, HOUR, DAY])]
        #[case::zero_minimum(DurationBounds::in_millis(0, 60_000), vec![MS, SEC, MIN])]
        #[case::rounded_up_minimum_past_maximum(DurationBounds::in_millis(1_500, 1_999), vec![MS])]
        #[case::range_top_below_one_second(DurationBounds::in_millis(0, 999), vec![MS])]
        #[case::range_top_exactly_one_second(DurationBounds::in_millis(0, 1_000), vec![MS, SEC])]
        fn offer_only_units_holding_whole_amount_inside_bounds(
            #[case] bounds: DurationBounds,
            #[case] expected: Vec<&'static str>,
        ) {
            assert_eq!(unit_values(bounds), expected);
        }

        #[rstest]
        #[case::seconds(DurationBounds::in_seconds(1, 600), vec![SEC, MIN])]
        #[case::zero_range_in_seconds(DurationBounds::in_seconds(0, 0), vec![SEC])]
        #[case::minutes(DurationBounds::in_minutes(1, 59), vec![MIN])]
        #[case::zero_range_in_minutes(DurationBounds::in_minutes(0, 0), vec![MIN])]
        #[case::zero_range_in_millis(DurationBounds::in_millis(0, 0), vec![MS])]
        #[case::unbounded_seconds(COOLDOWN, vec![SEC, MIN, HOUR, DAY])]
        fn never_offer_unit_smaller_than_stored_base(
            #[case] bounds: DurationBounds,
            #[case] expected: Vec<&'static str>,
        ) {
            assert_eq!(unit_values(bounds), expected);
        }
    }

    mod range_for {
        use super::*;

        const MIXED: DurationBounds = DurationBounds::in_millis(1_500, 150_000);

        #[rstest]
        #[case::millis_base(MIXED, MS, 1_500..=150_000)]
        #[case::minutes_base(INTERVAL, MIN, 1..=1_440)]
        fn keeps_base_unit_range_exact(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] expected: RangeInclusive<i64>,
        ) {
            assert_eq!(bounds.range_for(unit), expected);
        }

        #[rstest]
        #[case::millis_to_seconds(MIXED, SEC, 2)]
        #[case::millis_to_minutes(MIXED, MIN, 1)]
        #[case::minutes_to_hours(INTERVAL, HOUR, 1)]
        #[case::seconds_to_minutes(BAN, MIN, 1)]
        #[case::zero_minimum(COOLDOWN, DAY, 0)]
        fn rounds_minimum_up_to_whole_units(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(*bounds.range_for(unit).start(), expected);
        }

        #[rstest]
        #[case::millis_to_seconds(MIXED, SEC, 150)]
        #[case::millis_to_minutes(MIXED, MIN, 2)]
        #[case::minutes_to_hours(INTERVAL, HOUR, 24)]
        #[case::minutes_to_days(INTERVAL, DAY, 1)]
        #[case::seconds_to_minutes(BAN, MIN, 20_160)]
        #[case::seconds_to_days(BAN, DAY, 14)]
        #[case::unbounded_seconds_to_days(COOLDOWN, DAY, i64::MAX / 86_400)]
        fn rounds_maximum_down_to_whole_units(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(*bounds.range_for(unit).end(), expected);
        }

        #[rstest]
        #[case::minutes_past_millis_maximum(POLL, MIN, 100..=30_000)]
        #[case::hours_past_millis_maximum(POLL, HOUR, 100..=30_000)]
        #[case::unknown_unit(POLL, "weeks", 100..=30_000)]
        #[case::empty_unit(POLL, "", 100..=30_000)]
        #[case::seconds_below_minutes_base(INTERVAL, SEC, 1..=1_440)]
        #[case::millis_below_minutes_base(INTERVAL, MS, 1..=1_440)]
        #[case::millis_below_seconds_base(BAN, MS, 1..=1_209_600)]
        fn uses_first_fitting_unit_when_unit_does_not_fit_or_is_unknown(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] expected: RangeInclusive<i64>,
        ) {
            assert_eq!(bounds.range_for(unit), expected);
        }
    }

    mod in_largest_exact_unit {
        use super::*;

        #[rstest]
        #[case::whole_seconds_in_millis(TIMEOUT, 1_000, SEC, 1)]
        #[case::whole_minute_in_millis(TIMEOUT, 60_000, MIN, 1)]
        #[case::seconds_not_dividing_minute(TIMEOUT, 90_000, SEC, 90)]
        #[case::millis_not_dividing_second(TIMEOUT, 1_500, MS, 1_500)]
        #[case::zero_millis(TIMEOUT, 0, MS, 0)]
        #[case::hour_past_hours_not_fitting(TIMEOUT, 3_600_000, MIN, 60)]
        #[case::minute_past_poll_maximum(POLL, 60_000, SEC, 60)]
        #[case::millis_below_one_second(POLL, 500, MS, 500)]
        #[case::negative_seconds(TIMEOUT, -2_000, SEC, -2)]
        #[case::whole_hour_in_seconds(BAN, 3_600, HOUR, 1)]
        #[case::seconds_not_dividing_minute_in_seconds(BAN, 90, SEC, 90)]
        #[case::whole_minutes_in_seconds(BAN, 120, MIN, 2)]
        #[case::whole_days_in_seconds(BAN, 172_800, DAY, 2)]
        #[case::zero_seconds(BAN, 0, SEC, 0)]
        #[case::whole_day_in_minutes(INTERVAL, 1_440, DAY, 1)]
        #[case::whole_hours_in_minutes(INTERVAL, 120, HOUR, 2)]
        #[case::minutes_not_dividing_hour(INTERVAL, 90, MIN, 90)]
        #[case::zero_minutes(INTERVAL, 0, MIN, 0)]
        #[case::i64_max_seconds(COOLDOWN, i64::MAX, SEC, i64::MAX)]
        fn shows_stored_amount_in_largest_fitting_unit_that_divides_it(
            #[case] bounds: DurationBounds,
            #[case] stored: i64,
            #[case] unit: &str,
            #[case] amount: i64,
        ) {
            let shown = bounds
                .in_largest_exact_unit(stored)
                .map(|(unit, amount)| (unit.value, amount));
            assert_eq!(shown, Some((unit, amount)));
        }

        #[test]
        fn finds_nothing_when_no_unit_fits_bounds() {
            let inverted = DurationBounds::in_millis(5_000, 100);

            assert!(inverted.in_largest_exact_unit(1_000).is_none());
        }
    }

    mod stored_amount {
        use super::*;

        #[rstest]
        #[case::millis(TIMEOUT, MS, 7, 7)]
        #[case::seconds_in_millis(TIMEOUT, SEC, 2, 2_000)]
        #[case::minutes_in_millis(TIMEOUT, MIN, 2, 120_000)]
        #[case::minutes_in_seconds(BAN, MIN, 2, 120)]
        #[case::hours_in_seconds(BAN, HOUR, 1, 3_600)]
        #[case::days_in_seconds(BAN, DAY, 1, 86_400)]
        #[case::hours_in_minutes(INTERVAL, HOUR, 24, 1_440)]
        #[case::days_in_minutes(INTERVAL, DAY, 1, 1_440)]
        fn scales_amount_by_its_unit_in_base_units(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] amount: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.stored_amount(unit, amount), expected);
        }

        #[rstest]
        #[case::unknown_unit(TIMEOUT, "weeks", 7, 7)]
        #[case::millis_below_seconds_base(BAN, MS, 5, 5)]
        #[case::seconds_below_minutes_base(INTERVAL, SEC, 30, 30)]
        fn reads_amount_in_base_units_when_unit_does_not_fit(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] amount: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.stored_amount(unit, amount), expected);
        }

        #[rstest]
        #[case::i64_max_minutes(TIMEOUT, MIN, i64::MAX, i64::MAX)]
        #[case::i64_min_minutes(TIMEOUT, MIN, i64::MIN, i64::MIN)]
        #[case::i64_max_days(COOLDOWN, DAY, i64::MAX, i64::MAX)]
        #[case::one_day_past_largest_exact(COOLDOWN, DAY, i64::MAX / 86_400 + 1, i64::MAX)]
        #[case::largest_exact_days(COOLDOWN, DAY, i64::MAX / 86_400, i64::MAX / 86_400 * 86_400)]
        fn saturates_instead_of_overflowing(
            #[case] bounds: DurationBounds,
            #[case] unit: &str,
            #[case] amount: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.stored_amount(unit, amount), expected);
        }
    }

    mod nearest_amount_in {
        use super::*;

        #[rstest]
        #[case::minutes_to_seconds(TIMEOUT, 2, MIN, SEC, 120)]
        #[case::seconds_to_millis(TIMEOUT, 2, SEC, MS, 2_000)]
        #[case::millis_to_minutes(TIMEOUT, 120_000, MS, MIN, 2)]
        #[case::days_to_hours(BAN, 2, DAY, HOUR, 48)]
        #[case::minutes_to_hours(INTERVAL, 1_440, MIN, HOUR, 24)]
        #[case::days_to_minutes(INTERVAL, 1, DAY, MIN, 1_440)]
        fn converts_exactly_when_units_divide(
            #[case] bounds: DurationBounds,
            #[case] amount: i64,
            #[case] from: &str,
            #[case] to: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.nearest_amount_in(amount, from, to), expected);
        }

        #[rstest]
        #[case::half_up(TIMEOUT, 1_500, MS, SEC, 2)]
        #[case::below_half(TIMEOUT, 1_499, MS, SEC, 1)]
        #[case::half_up_from_zero(TIMEOUT, 500, MS, SEC, 1)]
        #[case::below_half_to_zero(TIMEOUT, 400, MS, SEC, 0)]
        #[case::half_minute_in_millis_base(TIMEOUT, 90, SEC, MIN, 2)]
        #[case::negative_half(TIMEOUT, -1_500, MS, SEC, -2)]
        #[case::negative_below_half(TIMEOUT, -400, MS, SEC, 0)]
        #[case::half_minute_in_seconds_base(BAN, 90, SEC, MIN, 2)]
        #[case::below_half_minute(BAN, 89, SEC, MIN, 1)]
        #[case::half_day(INTERVAL, 36, HOUR, DAY, 2)]
        #[case::below_half_day(INTERVAL, 11, HOUR, DAY, 0)]
        fn rounds_half_away_from_zero(
            #[case] bounds: DurationBounds,
            #[case] amount: i64,
            #[case] from: &str,
            #[case] to: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.nearest_amount_in(amount, from, to), expected);
        }

        #[rstest]
        #[case::i64_max_minutes(TIMEOUT, i64::MAX, MIN, SEC, i64::MAX / 1_000)]
        #[case::i64_max_millis(TIMEOUT, i64::MAX, MS, SEC, i64::MAX / 1_000)]
        #[case::i64_min_millis(TIMEOUT, i64::MIN, MS, SEC, i64::MIN / 1_000)]
        #[case::i64_max_days(COOLDOWN, i64::MAX, DAY, HOUR, i64::MAX / 3_600)]
        fn saturates_at_ends_of_i64(
            #[case] bounds: DurationBounds,
            #[case] amount: i64,
            #[case] from: &str,
            #[case] to: &str,
            #[case] expected: i64,
        ) {
            assert_eq!(bounds.nearest_amount_in(amount, from, to), expected);
        }
    }
}
