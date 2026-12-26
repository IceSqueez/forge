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
