use forge_components::tr;
use forge_storage::{RunRefusal, ScheduledRunState};
use time::OffsetDateTime;

const SECS_PER_MINUTE: i64 = 60;
const SECS_PER_HOUR: i64 = 3_600;
const SECS_PER_DAY: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Minutes(i64),
    Hours { hours: i64, minutes: i64 },
    Days { days: i64, hours: i64 },
}

impl Span {
    pub(crate) fn of_seconds(seconds: i64) -> Self {
        let seconds = seconds.max(0);
        let minutes_per_hour = SECS_PER_HOUR / SECS_PER_MINUTE;
        let rounded_up_minutes = (seconds + SECS_PER_MINUTE - 1) / SECS_PER_MINUTE;
        if rounded_up_minutes < minutes_per_hour {
            Span::Minutes(rounded_up_minutes.max(1))
        } else if seconds < SECS_PER_HOUR {
            Span::Hours {
                hours: 1,
                minutes: 0,
            }
        } else if seconds < SECS_PER_DAY {
            Span::Hours {
                hours: seconds / SECS_PER_HOUR,
                minutes: (seconds % SECS_PER_HOUR) / SECS_PER_MINUTE,
            }
        } else {
            Span::Days {
                days: seconds / SECS_PER_DAY,
                hours: (seconds % SECS_PER_DAY) / SECS_PER_HOUR,
            }
        }
    }

    fn label(self) -> String {
        match self {
            Span::Minutes(minutes) => tr!("scheduled_span_minutes", minutes = minutes),
            Span::Hours { hours, minutes } => {
                tr!("scheduled_span_hours", hours = hours, minutes = minutes)
            }
            Span::Days { days, hours } => tr!("scheduled_span_days", days = days, hours = hours),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Countdown {
    DueNow,
    In(Span),
}

pub(crate) fn countdown(due_at: OffsetDateTime, now: OffsetDateTime) -> Countdown {
    let remaining = (due_at - now).whole_seconds();
    if remaining <= 0 {
        Countdown::DueNow
    } else {
        Countdown::In(Span::of_seconds(remaining))
    }
}

pub(crate) fn countdown_label(countdown: Countdown) -> String {
    match countdown {
        Countdown::DueNow => tr!("queues_scheduled_due_now"),
        Countdown::In(span) => tr!("queues_scheduled_due_in", span = span.label()),
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum OutcomeTone {
    Ran,
    Cancelled,
    Skipped,
    Failed,
}

pub(crate) fn outcome_tone(state: ScheduledRunState) -> OutcomeTone {
    match state {
        ScheduledRunState::Pending | ScheduledRunState::Dispatched => OutcomeTone::Ran,
        ScheduledRunState::Cancelled => OutcomeTone::Cancelled,
        ScheduledRunState::Skipped => OutcomeTone::Skipped,
        ScheduledRunState::Failed => OutcomeTone::Failed,
    }
}

pub(crate) fn outcome_badge_key(tone: OutcomeTone) -> &'static str {
    match tone {
        OutcomeTone::Ran => "queues_scheduled_outcome_ran",
        OutcomeTone::Cancelled => "queues_scheduled_outcome_cancelled",
        OutcomeTone::Skipped => "queues_scheduled_outcome_skipped",
        OutcomeTone::Failed => "queues_scheduled_outcome_failed",
    }
}

fn reason_key(reason: RunRefusal) -> &'static str {
    match reason {
        RunRefusal::Missed => "queues_scheduled_reason_missed",
        RunRefusal::Superseded => "queues_scheduled_reason_superseded",
        RunRefusal::Cancelled => "queues_scheduled_reason_cancelled",
        RunRefusal::ActionRemoved => "queues_scheduled_reason_action_removed",
        RunRefusal::ActionDisabled => "queues_scheduled_reason_action_disabled",
        RunRefusal::ActionNotFound => "queues_scheduled_reason_action_not_found",
        RunRefusal::ActionsUnavailable => "queues_scheduled_reason_actions_unavailable",
        RunRefusal::QueuesClosed => "queues_scheduled_reason_queues_closed",
        RunRefusal::Unreadable => "queues_scheduled_reason_unreadable",
        RunRefusal::QueuePaused => "queues_scheduled_reason_queue_paused",
        RunRefusal::QueueDraining => "queues_scheduled_reason_queue_draining",
        RunRefusal::QueueOverflow => "queues_scheduled_reason_queue_overflow",
        RunRefusal::QueueNotFound => "queues_scheduled_reason_queue_not_found",
        RunRefusal::QueueDeleted => "queues_scheduled_reason_queue_deleted",
        RunRefusal::EngineStopped => "queues_scheduled_reason_engine_stopped",
    }
}

pub(crate) fn reason_label(reason: RunRefusal, late_by: Option<Span>) -> String {
    match (reason, late_by) {
        (RunRefusal::Missed, Some(span)) => {
            tr!("queues_scheduled_reason_missed_by", span = span.label())
        }
        _ => tr!(reason_key(reason)),
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;

    use super::*;
    use crate::test_support::{install_language, message_in};

    const OCT_4_2026_NOON_UTC: i64 = 1_791_115_200;

    fn plain(rendered: String) -> String {
        rendered.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    mod span_of_seconds {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::negative(-30, Span::Minutes(1))]
        #[case::zero(0, Span::Minutes(1))]
        #[case::one_second(1, Span::Minutes(1))]
        #[case::just_below_minute(59, Span::Minutes(1))]
        #[case::one_minute(60, Span::Minutes(1))]
        #[case::just_over_minute(61, Span::Minutes(2))]
        #[case::fifty_nine_minutes(3_540, Span::Minutes(59))]
        #[case::just_over_fifty_nine_minutes(3_541, Span::Hours { hours: 1, minutes: 0 })]
        #[case::just_below_hour(3_599, Span::Hours { hours: 1, minutes: 0 })]
        #[case::one_hour(3_600, Span::Hours { hours: 1, minutes: 0 })]
        #[case::hour_one_minute(3_661, Span::Hours { hours: 1, minutes: 1 })]
        #[case::just_below_day(86_399, Span::Hours { hours: 23, minutes: 59 })]
        #[case::one_day(86_400, Span::Days { days: 1, hours: 0 })]
        #[case::day_one_hour(90_061, Span::Days { days: 1, hours: 1 })]
        fn picks_unit_by_magnitude(#[case] seconds: i64, #[case] expected: Span) {
            assert_eq!(Span::of_seconds(seconds), expected);
        }
    }

    mod countdown {
        use rstest::rstest;

        use super::*;

        fn countdown_at(due_in_secs: i64) -> Countdown {
            let now = OffsetDateTime::from_unix_timestamp(OCT_4_2026_NOON_UTC).unwrap();
            countdown(now + time::Duration::seconds(due_in_secs), now)
        }

        #[rstest]
        #[case::two_days_late(-172_800)]
        #[case::one_second_late(-1)]
        #[case::exactly_due(0)]
        fn returns_due_now_from_due_second(#[case] due_in_secs: i64) {
            assert_eq!(countdown_at(due_in_secs), Countdown::DueNow);
        }

        #[rstest]
        #[case::one_second_ahead(1, Span::Minutes(1))]
        #[case::one_hour_ahead(3_600, Span::Hours { hours: 1, minutes: 0 })]
        fn returns_span_before_due(#[case] due_in_secs: i64, #[case] expected: Span) {
            assert_eq!(countdown_at(due_in_secs), Countdown::In(expected));
        }
    }

    mod countdown_label {
        use rstest::rstest;

        use super::*;

        const IN_TWO_HOURS: Countdown = Countdown::In(Span::Hours {
            hours: 2,
            minutes: 5,
        });

        #[rstest]
        #[case::en_due_now(Language::En, Countdown::DueNow, "due now")]
        #[case::en_span(Language::En, IN_TWO_HOURS, "in 2 h 5 min")]
        #[case::uk_due_now(Language::Uk, Countdown::DueNow, "час настав")]
        #[case::uk_span(Language::Uk, IN_TWO_HOURS, "через 2 год 5 хв")]
        fn renders_in_language(
            #[case] language: Language,
            #[case] remaining: Countdown,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(plain(countdown_label(remaining)), expected);
        }
    }

    mod reason_label {
        use rstest::rstest;

        use super::*;

        const LATE: Option<Span> = Some(Span::Hours {
            hours: 1,
            minutes: 30,
        });

        #[rstest]
        #[case::en_missed_late(
            Language::En,
            RunRefusal::Missed,
            LATE,
            "Missed by 1 h 30 min - forge was not running at the due time"
        )]
        #[case::en_missed_without_span(
            Language::En,
            RunRefusal::Missed,
            None,
            "Missed - forge was not running at the due time"
        )]
        #[case::en_cancelled_ignores_span(
            Language::En,
            RunRefusal::Cancelled,
            LATE,
            "Cancelled before it was due"
        )]
        #[case::uk_missed_late(
            Language::Uk,
            RunRefusal::Missed,
            LATE,
            "Пропущено на 1 год 30 хв - forge не працював у призначений час"
        )]
        fn names_late_span_only_for_missed_runs(
            #[case] language: Language,
            #[case] reason: RunRefusal,
            #[case] late_by: Option<Span>,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(plain(reason_label(reason, late_by)), expected);
        }
    }

    mod catalog {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn labels_every_run_refusal(#[case] language: Language) {
            for reason in RunRefusal::ALL {
                let key = reason_key(reason);
                assert_ne!(message_in(language, key), key, "missing {key}");
            }
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn labels_every_outcome_badge(#[case] language: Language) {
            for state in [
                ScheduledRunState::Pending,
                ScheduledRunState::Dispatched,
                ScheduledRunState::Cancelled,
                ScheduledRunState::Skipped,
                ScheduledRunState::Failed,
            ] {
                let key = outcome_badge_key(outcome_tone(state));
                assert_ne!(message_in(language, key), key, "{state:?}");
            }
        }
    }
}
