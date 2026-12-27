use time::{Duration, OffsetDateTime};

pub(crate) fn next_due(
    last_success: Option<OffsetDateTime>,
    interval: Duration,
    now: OffsetDateTime,
) -> OffsetDateTime {
    match last_success {
        Some(last) if last <= now => last + interval,
        _ => now,
    }
}

#[cfg(test)]
mod tests {
    mod next_due {
        use rstest::rstest;
        use time::{Date, Duration, Month, OffsetDateTime};

        use super::super::next_due;

        const INTERVAL: Duration = Duration::minutes(60);

        fn noon() -> OffsetDateTime {
            Date::from_calendar_date(2026, Month::October, 21)
                .unwrap()
                .with_hms(12, 0, 0)
                .unwrap()
                .assume_utc()
        }

        #[rstest]
        #[case::never_ran(None, noon())]
        #[case::ran_recently(Some(noon() - Duration::minutes(10)), noon() + Duration::minutes(50))]
        #[case::ran_exactly_now(Some(noon()), noon() + INTERVAL)]
        #[case::missed_slots_while_closed(
            Some(noon() - Duration::days(3)),
            noon() - Duration::days(3) + INTERVAL
        )]
        #[case::clock_moved_back(Some(noon() + Duration::days(1)), noon())]
        fn follows_last_success_or_falls_back_to_now(
            #[case] last: Option<OffsetDateTime>,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(next_due(last, INTERVAL, noon()), expected);
        }
    }
}
