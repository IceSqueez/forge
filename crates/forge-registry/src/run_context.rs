use forge_events::EventPublisher;
use forge_types::{ArgStack, EventId, RehearsalKind};

use crate::chain::{CancelSignal, ChainExecutor, ControlCell, TelemetrySink};

pub struct RunContext<'a> {
    pub arg_stack: &'a ArgStack,
    pub index: usize,
    pub parent_event_id: EventId,
    pub publisher: &'a dyn EventPublisher,
    pub executor: &'a dyn ChainExecutor,
    pub cancel: CancelSignal,
    pub control: ControlCell,
    pub telemetry: TelemetrySink,
}

impl RunContext<'_> {
    pub fn rehearsal(&self) -> Option<RehearsalKind> {
        self.executor
            .running_action()
            .and_then(|running| running.rehearsal)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use forge_types::{ArgStack, SubActionConfig, SubActionStep, Variant};

    use super::*;
    use crate::chain::ChainSignal;

    fn one_step() -> Vec<SubActionStep> {
        vec![SubActionStep {
            kind_id: "core.log.write".to_owned(),
            config: SubActionConfig::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }]
    }

    #[tokio::test]
    async fn leaf_executor_completes_without_running_any_step() {
        let stack = ArgStack::new().set("user".to_owned(), Variant::String("alice".to_owned()));
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

        let outcome = ctx
            .executor
            .run_child_chain(&one_step(), &stack, EventId::new())
            .await
            .expect("null executor never exceeds the depth bound");

        assert_eq!(
            (outcome.signal, outcome.telemetry.is_empty()),
            (ChainSignal::Completed, true)
        );
    }
}
