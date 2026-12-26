use forge_types::WallClock;
use time::OffsetDateTime;

const FIXED_UNIX_SECS: i64 = 1_791_115_200;

pub fn fixed_now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(FIXED_UNIX_SECS).expect("a representable instant")
}

pub struct FixedClock;

impl WallClock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        fixed_now()
    }
}
