use std::collections::BTreeMap;
use std::time::Instant;

use forge_types::{MessageArg, SubActionOutcome, SubActionTelemetry, UserText};
use time::OffsetDateTime;

use crate::config_problem::ConfigProblem;
use crate::run_context::RunContext;

pub struct StepTimer {
    started_at: OffsetDateTime,
    monotonic_start: Instant,
    index: usize,
    kind: String,
}

impl StepTimer {
    pub fn start(ctx: &RunContext<'_>, kind: impl Into<String>) -> Self {
        Self {
            started_at: OffsetDateTime::now_utc(),
            monotonic_start: Instant::now(),
            index: ctx.index,
            kind: kind.into(),
        }
    }

    pub fn started_at(&self) -> OffsetDateTime {
        self.started_at
    }

    pub fn finish(self, outcome: SubActionOutcome) -> SubActionTelemetry {
        let duration_ms =
            u64::try_from(self.monotonic_start.elapsed().as_millis()).unwrap_or(u64::MAX);
        SubActionTelemetry {
            position: forge_types::StepPosition::TopLevel(self.index),
            kind: self.kind,
            started_at: self.started_at,
            duration_ms,
            outcome,
            args_in: BTreeMap::new(),
            produced: BTreeMap::new(),
        }
    }

    pub fn success(self) -> SubActionTelemetry {
        self.finish(SubActionOutcome::Success)
    }

    pub fn failed(self, message: UserText) -> SubActionTelemetry {
        self.finish(SubActionOutcome::Failed(message))
    }

    pub fn skipped(self, message: UserText) -> SubActionTelemetry {
        self.finish(SubActionOutcome::Skipped(message))
    }

    pub fn invalid_config(self, problem: &ConfigProblem) -> SubActionTelemetry {
        let message = problem.message(|keys| MessageArg::StepFields {
            kind: self.kind.clone(),
            keys: keys.to_vec(),
        });
        self.failed(message.into())
    }
}
