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
        let step = self.granularity_seconds.max(1);
        let longest = (self.max_seconds / step * step).max(step);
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
