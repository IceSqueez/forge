use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use forge_platform_core::PlatformError;
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use time::{OffsetDateTime, UtcOffset};
use tokio::sync::{Mutex, MutexGuard, watch};

use crate::api::quota_latch::QuotaLatch;

const QUOTA_HIGH_WATER: u32 = 9_000;
pub(crate) const QUOTA_DAILY_LIMIT: u32 = 10_000;
const QUOTA_RESET_ZONE: &str = "America/Los_Angeles";
const PACIFIC_STANDARD_HOURS: i8 = -8;
const SECONDS_PER_DAY: u64 = 86_400;
pub(crate) const BROADCAST_COST: u32 = 1;
pub(crate) const QUOTA_RESET_WAKE_MARGIN: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const CHAT_POLL_COST: u32 = 5;
pub(crate) const STREAM_OPEN_COST: u32 = 5;

pub(crate) struct QuotaState {
    pub(crate) used_today: u32,
    pub(crate) last_reset_date: time::Date,
}

impl Default for QuotaState {
    fn default() -> Self {
        Self {
            used_today: 0,
            last_reset_date: time::Date::MIN,
        }
    }
}

impl QuotaState {
    pub(crate) fn charge(&mut self, cost: u32, today: time::Date) -> Result<(), PlatformError> {
        self.roll_over(today);
        let used_after = self.used_today.saturating_add(cost);
        if used_after > QUOTA_DAILY_LIMIT {
            return Err(PlatformError::QuotaExhausted);
        }
        self.used_today = used_after;
        Ok(())
    }

    pub(crate) fn refund(&mut self, cost: u32, charged_on: time::Date) {
        if self.last_reset_date == charged_on {
            self.used_today = self.used_today.saturating_sub(cost);
        }
    }

    pub(crate) fn used_on(&self, today: time::Date) -> u32 {
        if self.last_reset_date == today {
            self.used_today
        } else {
            0
        }
    }

    pub(crate) fn long_interval_mode(&self, today: time::Date) -> bool {
        self.used_on(today) >= QUOTA_HIGH_WATER
    }

    fn roll_over(&mut self, today: time::Date) {
        if self.last_reset_date != today {
            self.used_today = 0;
            self.last_reset_date = today;
        }
    }
}

#[derive(Clone)]
pub struct SharedQuota {
    state: Arc<Mutex<QuotaState>>,
    spent: Arc<watch::Sender<()>>,
    spent_this_session: Arc<AtomicU64>,
    exhaustion: QuotaLatch,
}

impl Default for SharedQuota {
    fn default() -> Self {
        Self::new(QuotaState::default())
    }
}

impl SharedQuota {
    pub(crate) fn new(state: QuotaState) -> Self {
        let (spent, _) = watch::channel(());
        Self {
            state: Arc::new(Mutex::new(state)),
            spent: Arc::new(spent),
            spent_this_session: Arc::new(AtomicU64::new(0)),
            exhaustion: QuotaLatch::default(),
        }
    }

    pub(crate) async fn lock(&self) -> MutexGuard<'_, QuotaState> {
        self.state.lock().await
    }

    pub(crate) async fn charge(&self, cost: u32, today: time::Date) -> Result<(), PlatformError> {
        let outcome = self.state.lock().await.charge(cost, today);
        if outcome.is_ok() {
            self.spent_this_session
                .fetch_add(u64::from(cost), Ordering::Relaxed);
            self.spent.send_replace(());
        }
        outcome
    }

    pub(crate) async fn refund(&self, cost: u32, charged_on: time::Date) {
        self.state.lock().await.refund(cost, charged_on);
        let refunded = u64::from(cost);
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the update closure never declines, so the result is always Ok"
        )]
        let _ = self
            .spent_this_session
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |spent| {
                Some(spent.saturating_sub(refunded))
            });
        self.spent.send_replace(());
    }

    pub(crate) fn spent_this_session(&self) -> u64 {
        self.spent_this_session.load(Ordering::Relaxed)
    }

    pub(crate) fn subscribe_changes(&self) -> watch::Receiver<()> {
        self.spent.subscribe()
    }

    pub(crate) fn exhaustion(&self) -> &QuotaLatch {
        &self.exhaustion
    }
}

pub(crate) fn today_pacific() -> time::Date {
    pacific_date(OffsetDateTime::now_utc())
}

pub(crate) fn until_next_reset(now: OffsetDateTime) -> std::time::Duration {
    let zone = TimeZone::get(QUOTA_RESET_ZONE)
        .unwrap_or_else(|_| TimeZone::fixed(Offset::constant(PACIFIC_STANDARD_HOURS)));
    let now_seconds = now.unix_timestamp();
    let next_midnight = Timestamp::from_second(now_seconds)
        .ok()
        .map(|instant| instant.to_zoned_datetime(zone))
        .and_then(|local| local.tomorrow().ok())
        .and_then(|next_day| next_day.start_of_day().ok())
        .map(|midnight| midnight.timestamp().as_second());
    match next_midnight {
        Some(reset) => {
            std::time::Duration::from_secs(u64::try_from(reset - now_seconds).unwrap_or(0))
        }
        None => std::time::Duration::from_secs(SECONDS_PER_DAY),
    }
}

pub(crate) fn pacific_date(at: OffsetDateTime) -> time::Date {
    let zone = TimeZone::get(QUOTA_RESET_ZONE)
        .unwrap_or_else(|_| TimeZone::fixed(Offset::constant(PACIFIC_STANDARD_HOURS)));
    let offset_seconds = Timestamp::from_second(at.unix_timestamp()).map_or(
        Offset::constant(PACIFIC_STANDARD_HOURS).seconds(),
        |instant| zone.to_offset(instant).seconds(),
    );
    UtcOffset::from_whole_seconds(offset_seconds)
        .ok()
        .and_then(|offset| at.checked_to_offset(offset))
        .map_or(at.date(), |local| local.date())
}

#[cfg(test)]
mod tests {
    use forge_platform_core::PlatformError;
    use rstest::rstest;
    use time::{Month, PrimitiveDateTime, Time};

    use super::*;

    const DAY: time::Date = day(2026, Month::March, 7);
    const NEXT_DAY: time::Date = day(2026, Month::March, 8);

    const fn day(year: i32, month: Month, day: u8) -> time::Date {
        match time::Date::from_calendar_date(year, month, day) {
            Ok(date) => date,
            Err(_) => panic!("invalid fixture date"),
        }
    }

    fn utc(date: time::Date, hour: u8, minute: u8, second: u8) -> OffsetDateTime {
        PrimitiveDateTime::new(date, Time::from_hms(hour, minute, second).unwrap()).assume_utc()
    }

    fn used_on_day(used_today: u32) -> QuotaState {
        QuotaState {
            used_today,
            last_reset_date: DAY,
        }
    }

    const HOUR: u64 = 3_600;

    mod charge {
        use super::*;

        #[rstest]
        #[case::from_zero(0, CHAT_POLL_COST, CHAT_POLL_COST)]
        #[case::exactly_to_limit(QUOTA_DAILY_LIMIT - CHAT_POLL_COST, CHAT_POLL_COST, QUOTA_DAILY_LIMIT)]
        fn accepts_up_to_daily_limit(
            #[case] used: u32,
            #[case] cost: u32,
            #[case] used_after: u32,
        ) {
            let mut qt = used_on_day(used);

            let result = qt.charge(cost, DAY);

            assert_eq!((result.is_ok(), qt.used_on(DAY)), (true, used_after));
        }

        #[rstest]
        #[case::one_over_limit(QUOTA_DAILY_LIMIT - CHAT_POLL_COST + 1, CHAT_POLL_COST)]
        #[case::already_at_limit(QUOTA_DAILY_LIMIT, BROADCAST_COST)]
        fn rejects_past_daily_limit_without_counting(#[case] used: u32, #[case] cost: u32) {
            let mut qt = used_on_day(used);

            let result = qt.charge(cost, DAY);

            assert_eq!(
                (
                    matches!(result, Err(PlatformError::QuotaExhausted)),
                    qt.used_on(DAY)
                ),
                (true, used)
            );
        }

        #[rstest]
        #[case::used_at_max(u32::MAX, CHAT_POLL_COST)]
        #[case::cost_at_max(CHAT_POLL_COST, u32::MAX)]
        fn rejects_without_overflow_near_u32_max(#[case] used: u32, #[case] cost: u32) {
            let mut qt = used_on_day(used);

            let result = qt.charge(cost, DAY);

            assert_eq!(
                (
                    matches!(result, Err(PlatformError::QuotaExhausted)),
                    qt.used_on(DAY)
                ),
                (true, used)
            );
        }
    }

    mod long_interval_mode {
        use super::*;

        #[rstest]
        #[case::below(QUOTA_HIGH_WATER - 1, false)]
        #[case::at(QUOTA_HIGH_WATER, true)]
        #[case::above(QUOTA_HIGH_WATER + 1, true)]
        fn engages_at_high_water_mark(#[case] used: u32, #[case] expected: bool) {
            assert_eq!(used_on_day(used).long_interval_mode(DAY), expected);
        }

        #[test]
        fn engages_when_charge_crosses_high_water_mark() {
            let mut qt = used_on_day(QUOTA_HIGH_WATER - 1);
            qt.charge(CHAT_POLL_COST, DAY).unwrap();
            assert!(qt.long_interval_mode(DAY));
        }
    }

    mod rollover {
        use super::*;

        #[test]
        fn reads_new_day_as_untouched_before_any_charge() {
            let qt = used_on_day(QUOTA_HIGH_WATER + 500);
            assert_eq!(
                (
                    qt.long_interval_mode(DAY),
                    qt.long_interval_mode(NEXT_DAY),
                    qt.used_on(NEXT_DAY)
                ),
                (true, false, 0)
            );
        }

        #[test]
        fn first_charge_on_new_day_counts_only_itself() {
            let mut qt = used_on_day(QUOTA_DAILY_LIMIT - 1);
            qt.charge(CHAT_POLL_COST, NEXT_DAY).unwrap();
            assert_eq!(
                (qt.used_on(NEXT_DAY), qt.long_interval_mode(NEXT_DAY)),
                (CHAT_POLL_COST, false)
            );
        }
    }

    mod refund {
        use super::*;

        #[test]
        fn restores_same_day_charge() {
            let mut qt = used_on_day(QUOTA_HIGH_WATER - 1);
            qt.charge(CHAT_POLL_COST, DAY).unwrap();

            qt.refund(CHAT_POLL_COST, DAY);

            assert_eq!(
                (qt.used_on(DAY), qt.long_interval_mode(DAY)),
                (QUOTA_HIGH_WATER - 1, false)
            );
        }

        #[test]
        fn ignores_day_already_rolled_over() {
            let mut qt = used_on_day(QUOTA_HIGH_WATER);
            qt.charge(CHAT_POLL_COST, NEXT_DAY).unwrap();

            qt.refund(CHAT_POLL_COST, DAY);

            assert_eq!(qt.used_on(NEXT_DAY), CHAT_POLL_COST);
        }

        #[test]
        fn floors_usage_at_zero() {
            let mut qt = used_on_day(BROADCAST_COST);

            qt.refund(CHAT_POLL_COST, DAY);

            assert_eq!(qt.used_on(DAY), 0);
        }
    }

    mod pacific_date {
        use super::*;

        #[rstest]
        #[case::summer_before_reset(
            utc(day(2026, Month::July, 15), 6, 59, 59),
            day(2026, Month::July, 14)
        )]
        #[case::summer_at_reset(
            utc(day(2026, Month::July, 15), 7, 0, 0),
            day(2026, Month::July, 15)
        )]
        #[case::summer_after_reset(
            utc(day(2026, Month::July, 15), 7, 30, 0),
            day(2026, Month::July, 15)
        )]
        #[case::winter_before_reset_in_summer_hour(
            utc(day(2026, Month::January, 15), 7, 30, 0),
            day(2026, Month::January, 14)
        )]
        #[case::winter_before_reset(
            utc(day(2026, Month::January, 15), 7, 59, 59),
            day(2026, Month::January, 14)
        )]
        #[case::winter_at_reset(
            utc(day(2026, Month::January, 15), 8, 0, 0),
            day(2026, Month::January, 15)
        )]
        #[case::spring_forward_eve_before_reset(
            utc(day(2026, Month::March, 8), 7, 59, 59),
            day(2026, Month::March, 7)
        )]
        #[case::spring_forward_eve_at_reset(
            utc(day(2026, Month::March, 8), 8, 0, 0),
            day(2026, Month::March, 8)
        )]
        #[case::spring_forward_before_switch(
            utc(day(2026, Month::March, 8), 9, 59, 59),
            day(2026, Month::March, 8)
        )]
        #[case::spring_forward_at_switch(
            utc(day(2026, Month::March, 8), 10, 0, 0),
            day(2026, Month::March, 8)
        )]
        #[case::spring_forward_next_before_reset(
            utc(day(2026, Month::March, 9), 6, 59, 59),
            day(2026, Month::March, 8)
        )]
        #[case::spring_forward_next_at_reset(
            utc(day(2026, Month::March, 9), 7, 0, 0),
            day(2026, Month::March, 9)
        )]
        #[case::fall_back_eve_before_reset(
            utc(day(2026, Month::November, 1), 6, 59, 59),
            day(2026, Month::October, 31)
        )]
        #[case::fall_back_eve_at_reset(
            utc(day(2026, Month::November, 1), 7, 0, 0),
            day(2026, Month::November, 1)
        )]
        #[case::fall_back_before_switch(
            utc(day(2026, Month::November, 1), 8, 30, 0),
            day(2026, Month::November, 1)
        )]
        #[case::fall_back_after_switch(
            utc(day(2026, Month::November, 1), 9, 30, 0),
            day(2026, Month::November, 1)
        )]
        #[case::fall_back_next_before_reset(
            utc(day(2026, Month::November, 2), 7, 59, 59),
            day(2026, Month::November, 1)
        )]
        #[case::fall_back_next_at_reset(
            utc(day(2026, Month::November, 2), 8, 0, 0),
            day(2026, Month::November, 2)
        )]
        fn follows_daylight_saving_time(#[case] at: OffsetDateTime, #[case] local: time::Date) {
            assert_eq!(pacific_date(at), local);
        }

        #[test]
        fn ignores_instant_offset() {
            assert_eq!(
                pacific_date(
                    utc(day(2026, Month::July, 15), 22, 0, 0)
                        .to_offset(time::UtcOffset::from_hms(3, 0, 0).unwrap())
                ),
                day(2026, Month::July, 15)
            );
        }
    }

    mod until_next_reset {
        use super::*;

        #[rstest]
        #[case::summer_second_before_reset(utc(day(2026, Month::July, 15), 6, 59, 59), 1)]
        #[case::summer_at_reset(utc(day(2026, Month::July, 15), 7, 0, 0), SECONDS_PER_DAY)]
        #[case::summer_second_after_reset(utc(day(2026, Month::July, 15), 7, 0, 1), SECONDS_PER_DAY - 1)]
        #[case::summer_half_day(utc(day(2026, Month::July, 15), 19, 0, 0), SECONDS_PER_DAY / 2)]
        #[case::winter_second_before_reset(utc(day(2026, Month::January, 15), 7, 59, 59), 1)]
        #[case::winter_at_reset(utc(day(2026, Month::January, 15), 8, 0, 0), SECONDS_PER_DAY)]
        fn counts_down_to_next_pacific_midnight(#[case] at: OffsetDateTime, #[case] seconds: u64) {
            assert_eq!(
                until_next_reset(at),
                std::time::Duration::from_secs(seconds)
            );
        }

        #[rstest]
        #[case::spring_forward_at_reset(utc(day(2026, Month::March, 8), 8, 0, 0), 23 * HOUR)]
        #[case::spring_forward_noon(utc(day(2026, Month::March, 8), 12, 0, 0), 19 * HOUR)]
        #[case::fall_back_at_reset(utc(day(2026, Month::November, 1), 7, 0, 0), 25 * HOUR)]
        #[case::fall_back_late_morning(utc(day(2026, Month::November, 1), 10, 0, 0), 22 * HOUR)]
        fn spans_daylight_saving_day(#[case] at: OffsetDateTime, #[case] seconds: u64) {
            assert_eq!(
                until_next_reset(at),
                std::time::Duration::from_secs(seconds)
            );
        }
    }

    mod shared_quota {
        use super::*;

        #[tokio::test]
        async fn clones_share_daily_budget() {
            let poller = SharedQuota::new(used_on_day(QUOTA_DAILY_LIMIT - CHAT_POLL_COST));
            let sender = poller.clone();

            sender.lock().await.charge(CHAT_POLL_COST, DAY).unwrap();
            let result = poller.lock().await.charge(BROADCAST_COST, DAY);

            assert!(
                matches!(result, Err(PlatformError::QuotaExhausted)),
                "a spend through one clone must exhaust the other; got {result:?}"
            );
        }

        #[tokio::test]
        async fn notifies_subscribers_on_accepted_charge() {
            let quota = SharedQuota::new(used_on_day(0));
            let changes = quota.subscribe_changes();

            quota.charge(CHAT_POLL_COST, DAY).await.unwrap();

            assert!(changes.has_changed().unwrap());
        }

        #[tokio::test]
        async fn notifies_subscribers_on_refund() {
            let quota = SharedQuota::new(used_on_day(BROADCAST_COST));
            let changes = quota.subscribe_changes();

            quota.refund(CHAT_POLL_COST, DAY).await;

            assert!(changes.has_changed().unwrap());
        }

        #[tokio::test]
        async fn does_not_notify_when_charge_is_rejected() {
            let quota = SharedQuota::new(used_on_day(QUOTA_DAILY_LIMIT));
            let changes = quota.subscribe_changes();

            let result = quota.charge(BROADCAST_COST, DAY).await;

            assert_eq!(
                (
                    matches!(result, Err(PlatformError::QuotaExhausted)),
                    changes.has_changed().unwrap()
                ),
                (true, false)
            );
        }
    }

    mod session_count {
        use super::*;

        #[tokio::test]
        async fn counts_only_accepted_charges() {
            let quota = SharedQuota::new(used_on_day(QUOTA_DAILY_LIMIT - BROADCAST_COST));
            let counted_from_start = quota.spent_this_session();

            quota.charge(BROADCAST_COST, DAY).await.unwrap();
            let rejected = quota.charge(CHAT_POLL_COST, DAY).await;

            assert_eq!(
                (
                    counted_from_start,
                    matches!(rejected, Err(PlatformError::QuotaExhausted)),
                    quota.spent_this_session()
                ),
                (0, true, u64::from(BROADCAST_COST))
            );
        }

        #[tokio::test]
        async fn refund_lowers_count() {
            let quota = SharedQuota::new(used_on_day(0));
            quota.charge(5, DAY).await.unwrap();

            quota.refund(3, DAY).await;

            assert_eq!(quota.spent_this_session(), 2);
        }

        #[tokio::test]
        async fn refund_floors_at_zero() {
            let quota = SharedQuota::new(used_on_day(0));
            quota.charge(5, DAY).await.unwrap();

            quota.refund(10, DAY).await;

            assert_eq!(quota.spent_this_session(), 0);
        }
    }
}
