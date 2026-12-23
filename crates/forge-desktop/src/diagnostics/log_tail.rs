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
