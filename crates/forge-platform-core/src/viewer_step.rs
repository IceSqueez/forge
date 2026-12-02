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
    use super::TimeoutRange;

    const TWO_WEEKS: i64 = 1_209_600;
    const ONE_WEEK: i64 = 604_800;
    const MINUTE: i64 = 60;

    #[test]
    fn contains_accepts_one_second_through_the_max_only() {
        let range = TimeoutRange::new(TWO_WEEKS, 1);
        for (seconds, expected) in [
            (i64::MIN, false),
            (-1, false),
            (0, false),
            (1, true),
            (TWO_WEEKS - 1, true),
            (TWO_WEEKS, true),
            (TWO_WEEKS + 1, false),
            (i64::MAX, false),
        ] {
            assert_eq!(range.contains(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn clamp_on_whole_seconds_keeps_in_range_values_and_pins_the_ends() {
        let range = TimeoutRange::new(TWO_WEEKS, 1);
        for (seconds, expected) in [
            (i64::MIN, 1),
            (-1, 1),
            (0, 1),
            (1, 1),
            (600, 600),
            (TWO_WEEKS, TWO_WEEKS),
            (TWO_WEEKS + 1, TWO_WEEKS),
            (i64::MAX, TWO_WEEKS),
        ] {
            assert_eq!(range.clamp(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn clamp_on_minute_granularity_rounds_up_to_the_next_whole_minute() {
        let range = TimeoutRange::new(ONE_WEEK, MINUTE);
        for (seconds, expected) in [
            (0, MINUTE),
            (1, MINUTE),
            (59, MINUTE),
            (60, MINUTE),
            (61, 2 * MINUTE),
            (ONE_WEEK - MINUTE + 1, ONE_WEEK),
            (ONE_WEEK, ONE_WEEK),
            (ONE_WEEK + 1, ONE_WEEK),
            (i64::MAX, ONE_WEEK),
        ] {
            assert_eq!(range.clamp(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn clamp_caps_at_the_largest_whole_step_not_above_an_unaligned_max() {
        let range = TimeoutRange::new(150, MINUTE);
        for (seconds, expected) in [(61, 120), (120, 120), (121, 120), (150, 120)] {
            assert_eq!(range.clamp(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn clamp_always_lands_inside_the_range_even_for_degenerate_bounds() {
        for (max, step) in [
            (0, 0),
            (-5, -5),
            (0, MINUTE),
            (30, MINUTE),
            (30, 0),
            (1, 1),
            (150, MINUTE),
        ] {
            let range = TimeoutRange::new(max, step);
            for seconds in [i64::MIN, -1, 0, 1, 29, 30, 31, MINUTE, i64::MAX] {
                let clamped = range.clamp(seconds);
                assert!(
                    range.contains(clamped) && clamped % range.granularity_seconds() == 0,
                    "new({max}, {step}).clamp({seconds}) = {clamped}"
                );
            }
        }
    }

    #[test]
    fn a_step_longer_than_the_max_shrinks_to_the_max() {
        let range = TimeoutRange::new(30, MINUTE);

        assert_eq!(
            [i64::MIN, 0, 1, 30, MINUTE, i64::MAX].map(|seconds| range.clamp(seconds)),
            [30; 6]
        );
    }
}
