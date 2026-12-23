use forge_types::RecoverMutex;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use time::OffsetDateTime;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

const CAPACITY: usize = 500;
const BRIDGED_TARGET_FIELD: &str = "log.target";
const BRIDGED_FIELD_PREFIX: &str = "log.";

#[derive(Clone, Debug)]
pub(crate) struct LogLine {
    pub(crate) at: OffsetDateTime,
    pub(crate) level: Level,
    pub(crate) target: Cow<'static, str>,
    pub(crate) message: String,
}

#[derive(Clone)]
pub(crate) struct LogTail {
    lines: Arc<Mutex<VecDeque<LogLine>>>,
    revision: Arc<AtomicU64>,
}

impl LogTail {
    pub(crate) fn new() -> Self {
        Self {
            lines: Arc::new(Mutex::new(VecDeque::with_capacity(CAPACITY))),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(crate) fn layer(&self) -> LogTailLayer {
        LogTailLayer { tail: self.clone() }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub(crate) fn snapshot(&self) -> Vec<LogLine> {
        let lines = self.lines.lock_recover();
        lines.iter().cloned().collect()
    }

    pub(crate) fn clear(&self) {
        let mut lines = self.lines.lock_recover();
        lines.clear();
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    fn push(&self, line: LogLine) {
        let mut lines = self.lines.lock_recover();
        if lines.len() == CAPACITY {
            lines.pop_front();
        }
        lines.push_back(line);
        self.revision.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) struct LogTailLayer {
    tail: LogTail,
}

impl<S: Subscriber> Layer<S> for LogTailLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = LineVisitor::default();
        event.record(&mut visitor);
        let metadata = event.metadata();
        let target = visitor
            .bridged_target
            .take()
            .map_or(Cow::Borrowed(metadata.target()), Cow::Owned);
        let Some(message) = visitor.line() else {
            return;
        };
        self.tail.push(LogLine {
            at: OffsetDateTime::now_utc(),
            level: *metadata.level(),
            target,
            message: crate::diagnostics::log_scrub::scrub(&message).into_owned(),
        });
    }
}

#[derive(Default)]
struct LineVisitor {
    message: Option<String>,
    fields: String,
    bridged_target: Option<String>,
}

impl LineVisitor {
    fn line(self) -> Option<String> {
        self.message.map(|message| message + self.fields.as_str())
    }

    fn record_value(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else if field.name() == BRIDGED_TARGET_FIELD {
            self.bridged_target = Some(value);
        } else if !field.name().starts_with(BRIDGED_FIELD_PREFIX) {
            self.fields.push(' ');
            self.fields.push_str(field.name());
            self.fields.push('=');
            self.fields.push_str(&value);
        }
    }
}

impl Visit for LineVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_value(field, value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_value(field, format!("{value:?}"));
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    fn line(message: &str) -> LogLine {
        LogLine {
            at: OffsetDateTime::now_utc(),
            level: Level::INFO,
            target: "qa_probe".into(),
            message: message.to_owned(),
        }
    }

    fn messages(tail: &LogTail) -> Vec<String> {
        tail.snapshot().into_iter().map(|l| l.message).collect()
    }

    fn capture(emit: impl FnOnce()) -> Vec<LogLine> {
        crate::test_support::install_tracing_interest_floor();
        let tail = LogTail::new();
        let subscriber = tracing_subscriber::registry().with(tail.layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            emit();
        });
        tail.snapshot()
    }

    #[test]
    fn the_buffer_keeps_the_newest_lines_and_drops_the_oldest_past_capacity() {
        for (pushes, first_kept, last_kept) in [
            (CAPACITY - 1, 0, CAPACITY - 2),
            (CAPACITY, 0, CAPACITY - 1),
            (CAPACITY + 1, 1, CAPACITY),
            (CAPACITY + 2, 2, CAPACITY + 1),
        ] {
            let tail = LogTail::new();
            for i in 0..pushes {
                tail.push(line(&format!("line {i}")));
            }

            let expected: Vec<String> = (first_kept..=last_kept)
                .map(|i| format!("line {i}"))
                .collect();
            assert_eq!(messages(&tail), expected, "after {pushes} pushes");
        }
    }

    #[test]
    fn clear_empties_the_buffer_shared_with_every_clone_and_leaves_it_capturing() {
        let tail = LogTail::new();
        let clone = tail.clone();
        for i in 0..3 {
            tail.push(line(&format!("stale {i}")));
        }

        clone.clear();
        assert!(
            messages(&tail).is_empty(),
            "clearing through a clone must empty the one shared buffer",
        );

        tail.push(line("fresh"));
        assert_eq!(messages(&clone), vec!["fresh".to_owned()]);
    }

    #[test]
    fn a_captured_line_records_the_level_target_and_message_in_emission_order() {
        let captured = capture(|| {
            tracing::info!(target: "qa_probe", "first");
            tracing::warn!(target: "qa_probe", "second");
            tracing::error!(target: "qa_other", "third");
        });

        let seen: Vec<(Level, String, String)> = captured
            .into_iter()
            .map(|l| (l.level, l.target.into_owned(), l.message))
            .collect();
        assert_eq!(
            seen,
            vec![
                (Level::INFO, "qa_probe".to_owned(), "first".to_owned()),
                (Level::WARN, "qa_probe".to_owned(), "second".to_owned()),
                (Level::ERROR, "qa_other".to_owned(), "third".to_owned()),
            ],
        );
    }

    #[test]
    fn events_without_a_message_field_are_skipped() {
        let captured = capture(|| {
            tracing::info!(target: "qa_probe", counter = 7);
            tracing::info!(target: "qa_probe", counter = 8, "carries a message");
        });

        let seen: Vec<String> = captured.into_iter().map(|l| l.message).collect();
        assert_eq!(seen, vec!["carries a message counter=8".to_owned()]);
    }

    #[test]
    fn a_captured_line_appends_each_structured_field_after_the_message() {
        let captured = capture(|| {
            tracing::warn!(
                target: "qa_probe",
                error = "disk full",
                attempt = 3,
                retried = true,
                "save failed"
            );
        });

        let seen: Vec<String> = captured.into_iter().map(|l| l.message).collect();
        assert_eq!(
            seen,
            vec!["save failed error=disk full attempt=3 retried=true".to_owned()]
        );
    }

    #[test]
    fn a_bridged_line_shows_the_crate_that_logged_it_and_none_of_the_bridge_fields() {
        let captured = capture(|| {
            tracing::event!(target: "log", Level::WARN, {
                log.target = "hyper::client",
                log.module_path = "hyper::client::pool",
                log.file = "/home/bob/.cargo/registry/src/pool.rs",
                log.line = 12_u32,
                retried = true,
                message = "connection closed",
            });
        });

        let seen: Vec<(String, String)> = captured
            .into_iter()
            .map(|l| (l.target.into_owned(), l.message))
            .collect();
        assert_eq!(
            seen,
            vec![(
                "hyper::client".to_owned(),
                "connection closed retried=true".to_owned()
            )],
        );
    }

    #[test]
    fn a_field_that_only_starts_like_the_bridge_prefix_stays_on_the_line() {
        let captured = capture(|| {
            tracing::info!(target: "qa_probe", logger = "main", "started");
        });

        let seen: Vec<(String, String)> = captured
            .into_iter()
            .map(|l| (l.target.into_owned(), l.message))
            .collect();
        assert_eq!(
            seen,
            vec![("qa_probe".to_owned(), "started logger=main".to_owned())],
        );
    }

    #[test]
    fn a_secret_in_a_field_is_scrubbed_before_the_line_reaches_the_tail() {
        let captured = capture(|| {
            tracing::info!(target: "qa_probe", token = "abcdef123456", "refreshed");
        });

        let seen: Vec<String> = captured.into_iter().map(|l| l.message).collect();
        assert_eq!(seen, vec!["refreshed token=<redacted:token>".to_owned()]);
    }

    #[test]
    fn the_revision_moves_on_every_change_even_at_capacity_and_on_every_clone() {
        let tail = LogTail::new();
        let clone = tail.clone();
        for i in 0..CAPACITY {
            tail.push(line(&format!("line {i}")));
        }
        assert_eq!(clone.revision(), CAPACITY as u64);

        tail.push(line("evicts the oldest"));
        assert_eq!(clone.revision(), CAPACITY as u64 + 1);

        tail.clear();
        assert_eq!(clone.revision(), CAPACITY as u64 + 2);
    }
}
