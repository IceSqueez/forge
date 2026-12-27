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
pub struct LogLine {
    pub at: OffsetDateTime,
    pub level: Level,
    pub target: Cow<'static, str>,
    pub message: String,
}

#[derive(Clone)]
pub struct LogTail {
    lines: Arc<Mutex<VecDeque<LogLine>>>,
    revision: Arc<AtomicU64>,
}

impl Default for LogTail {
    fn default() -> Self {
        Self {
            lines: Arc::new(Mutex::new(VecDeque::with_capacity(CAPACITY))),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl LogTail {
    pub fn layer(&self) -> LogTailLayer {
        LogTailLayer { tail: self.clone() }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Vec<LogLine> {
        let lines = self.lines.lock_recover();
        lines.iter().cloned().collect()
    }

    pub fn clear(&self) {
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

pub struct LogTailLayer {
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
            message: crate::log_scrub::scrub(&message).into_owned(),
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
    use rstest::rstest;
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

    fn filled(pushes: usize) -> LogTail {
        let tail = LogTail::default();
        for i in 0..pushes {
            tail.push(line(&format!("line {i}")));
        }
        tail
    }

    fn capture(emit: impl FnOnce()) -> Vec<LogLine> {
        forge_test_support::install_tracing_interest_floor();
        let tail = LogTail::default();
        let subscriber = tracing_subscriber::registry().with(tail.layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            emit();
        });
        tail.snapshot()
    }

    fn captured_messages(emit: impl FnOnce()) -> Vec<String> {
        capture(emit).into_iter().map(|l| l.message).collect()
    }

    mod push {
        use super::*;

        #[rstest]
        #[case::below_capacity(CAPACITY - 1, 0, CAPACITY - 2)]
        #[case::at_capacity(CAPACITY, 0, CAPACITY - 1)]
        #[case::one_over(CAPACITY + 1, 1, CAPACITY)]
        #[case::two_over(CAPACITY + 2, 2, CAPACITY + 1)]
        fn keeps_newest_lines(
            #[case] pushes: usize,
            #[case] first_kept: usize,
            #[case] last_kept: usize,
        ) {
            let tail = filled(pushes);

            let expected: Vec<String> = (first_kept..=last_kept)
                .map(|i| format!("line {i}"))
                .collect();
            assert_eq!(messages(&tail), expected);
        }
    }

    mod clear {
        use super::*;

        #[test]
        fn empties_buffer_shared_with_clones() {
            let tail = filled(3);

            tail.clone().clear();

            assert!(messages(&tail).is_empty());
        }

        #[test]
        fn keeps_capturing() {
            let tail = filled(3);
            let clone = tail.clone();
            clone.clear();

            tail.push(line("fresh"));

            assert_eq!(messages(&clone), vec!["fresh".to_owned()]);
        }
    }

    mod revision {
        use super::*;

        fn push_line(tail: &LogTail) {
            tail.push(line("change"));
        }

        #[rstest]
        #[case::push(0, push_line)]
        #[case::evicting_push(CAPACITY, push_line)]
        #[case::clear(CAPACITY, LogTail::clear)]
        fn advances_on_every_clone(#[case] prefill: usize, #[case] change: fn(&LogTail)) {
            let tail = filled(prefill);
            let clone = tail.clone();
            let before = clone.revision();

            change(&tail);

            assert_eq!(clone.revision(), before + 1);
        }
    }

    mod layer {
        use super::*;

        fn bridged_line() -> LogLine {
            let mut captured = capture(|| {
                tracing::event!(target: "log", Level::WARN, {
                    log.target = "hyper::client",
                    log.module_path = "hyper::client::pool",
                    log.file = "/home/bob/.cargo/registry/src/pool.rs",
                    log.line = 12_u32,
                    retried = true,
                    message = "connection closed",
                });
            });
            assert_eq!(captured.len(), 1);
            captured.remove(0)
        }

        #[test]
        fn records_level_target_message_in_order() {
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
        fn skips_events_without_message() {
            let seen = captured_messages(|| {
                tracing::info!(target: "qa_probe", counter = 7);
                tracing::info!(target: "qa_probe", counter = 8, "carries a message");
            });

            assert_eq!(seen, vec!["carries a message counter=8".to_owned()]);
        }

        #[test]
        fn appends_fields_after_message() {
            let seen = captured_messages(|| {
                tracing::warn!(
                    target: "qa_probe",
                    error = "disk full",
                    attempt = 3,
                    retried = true,
                    "save failed"
                );
            });

            assert_eq!(
                seen,
                vec!["save failed error=disk full attempt=3 retried=true".to_owned()]
            );
        }

        #[test]
        fn bridged_line_uses_log_target() {
            assert_eq!(bridged_line().target, "hyper::client");
        }

        #[test]
        fn bridged_line_drops_bridge_fields() {
            assert_eq!(bridged_line().message, "connection closed retried=true");
        }

        #[test]
        fn keeps_field_resembling_bridge_prefix() {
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
        fn scrubs_secret_fields() {
            let seen = captured_messages(|| {
                tracing::info!(target: "qa_probe", token = "abcdef123456", "refreshed");
            });

            assert_eq!(seen, vec!["refreshed token=<redacted:token>".to_owned()]);
        }
    }
}
