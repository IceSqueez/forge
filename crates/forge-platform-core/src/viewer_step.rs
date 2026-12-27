use std::collections::BTreeMap;

use forge_types::Variant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewerAction {
    Shoutout,
    Whisper(String),
    Timeout { seconds: i64 },
    Ban,
    Unban,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeoutRange {
    max_seconds: i64,
    granularity_seconds: i64,
}

impl TimeoutRange {
    pub const fn new(max_seconds: i64, granularity_seconds: i64) -> Self {
        let max_seconds = if max_seconds < 1 { 1 } else { max_seconds };
        let granularity_seconds = if granularity_seconds < 1 {
            1
        } else if granularity_seconds > max_seconds {
            max_seconds
        } else {
            granularity_seconds
        };
        Self {
            max_seconds,
            granularity_seconds,
        }
    }

    pub const fn max_seconds(&self) -> i64 {
        self.max_seconds
    }

    pub const fn granularity_seconds(&self) -> i64 {
        self.granularity_seconds
    }

    pub fn contains(&self, seconds: i64) -> bool {
        (1..=self.max_seconds).contains(&seconds)
    }

    pub fn clamp(&self, seconds: i64) -> i64 {
        let step = self.granularity_seconds;
        let longest = self.max_seconds / step * step;
        let rounded_up = seconds.max(1).saturating_add(step - 1) / step * step;
        rounded_up.clamp(step, longest)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerRef<'a> {
    pub name: &'a str,
    pub viewer_id: Option<&'a str>,
}

impl ViewerRef<'_> {
    pub fn display_name_entry(&self, key: &str) -> (String, Variant) {
        (key.to_owned(), Variant::String(self.name.to_owned()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewerStep {
    pub kind_id: &'static str,
    pub config: BTreeMap<String, Variant>,
}

impl ViewerStep {
    pub fn new<const N: usize>(kind_id: &'static str, config: [(String, Variant); N]) -> Self {
        Self {
            kind_id,
            config: BTreeMap::from(config),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::TimeoutRange;

    const TWO_WEEKS: i64 = 1_209_600;
    const ONE_WEEK: i64 = 604_800;
    const MINUTE: i64 = 60;

    mod contains {
        use super::*;

        #[rstest]
        #[case::most_negative(i64::MIN, false)]
        #[case::negative(-1, false)]
        #[case::zero(0, false)]
        #[case::one_second(1, true)]
        #[case::max_minus_one(TWO_WEEKS - 1, true)]
        #[case::max(TWO_WEEKS, true)]
        #[case::max_plus_one(TWO_WEEKS + 1, false)]
        #[case::largest(i64::MAX, false)]
        fn accepts_one_second_through_max_only(#[case] seconds: i64, #[case] expected: bool) {
            assert_eq!(TimeoutRange::new(TWO_WEEKS, 1).contains(seconds), expected);
        }
    }

    mod clamp {
        use super::*;

        #[rstest]
        #[case::most_negative(i64::MIN, 1)]
        #[case::negative(-1, 1)]
        #[case::zero(0, 1)]
        #[case::one_second(1, 1)]
        #[case::in_range(600, 600)]
        #[case::max(TWO_WEEKS, TWO_WEEKS)]
        #[case::max_plus_one(TWO_WEEKS + 1, TWO_WEEKS)]
        #[case::largest(i64::MAX, TWO_WEEKS)]
        fn whole_seconds_keep_in_range_values_pinning_ends(
            #[case] seconds: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(TimeoutRange::new(TWO_WEEKS, 1).clamp(seconds), expected);
        }

        #[rstest]
        #[case::zero(0, MINUTE)]
        #[case::one_second(1, MINUTE)]
        #[case::minute_minus_one(59, MINUTE)]
        #[case::minute(60, MINUTE)]
        #[case::minute_plus_one(61, 2 * MINUTE)]
        #[case::inside_last_minute(ONE_WEEK - MINUTE + 1, ONE_WEEK)]
        #[case::max(ONE_WEEK, ONE_WEEK)]
        #[case::max_plus_one(ONE_WEEK + 1, ONE_WEEK)]
        #[case::largest(i64::MAX, ONE_WEEK)]
        fn minute_granularity_rounds_up_to_next_whole_minute(
            #[case] seconds: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(TimeoutRange::new(ONE_WEEK, MINUTE).clamp(seconds), expected);
        }

        #[rstest]
        #[case::one_past_first_step(61, 120)]
        #[case::last_whole_step(120, 120)]
        #[case::one_past_last_step(121, 120)]
        #[case::unaligned_max(150, 120)]
        fn caps_at_largest_whole_step_not_above_unaligned_max(
            #[case] seconds: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(TimeoutRange::new(150, MINUTE).clamp(seconds), expected);
        }

        #[rstest]
        #[case::zero_bounds(0, 0)]
        #[case::negative_bounds(-5, -5)]
        #[case::zero_max(0, MINUTE)]
        #[case::step_longer_than_max(30, MINUTE)]
        #[case::zero_step(30, 0)]
        #[case::single_second(1, 1)]
        #[case::unaligned_max(150, MINUTE)]
        fn lands_on_whole_step_inside_range_for_degenerate_bounds(
            #[case] max: i64,
            #[case] step: i64,
            #[values(i64::MIN, -1, 0, 1, 29, 30, 31, MINUTE, i64::MAX)] seconds: i64,
        ) {
            let range = TimeoutRange::new(max, step);

            let clamped = range.clamp(seconds);

            assert!(
                range.contains(clamped) && clamped % range.granularity_seconds() == 0,
                "{clamped}"
            );
        }
    }
}
