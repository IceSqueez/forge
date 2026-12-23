use std::sync::Arc;

use async_trait::async_trait;
use forge_integration_lifecycle::IntegrationGate;
use forge_registry::{CancelSignal, ChainExecutor, ChainSignal, ChildChainOutcome, RegistryError};
use forge_types::{ArgStack, EventId, IntegrationAvailability, SubActionStep};

use crate::engine_messages;

pub(crate) struct GatedLeafExecutor {
    gate: IntegrationGate,
    cancel: CancelSignal,
}

impl GatedLeafExecutor {
    pub(crate) fn new(gate: IntegrationGate, cancel: CancelSignal) -> Self {
        Self { gate, cancel }
    }
}

#[cfg(feature = "test-support")]
pub fn gated_leaf_executor(gate: IntegrationGate, cancel: CancelSignal) -> impl ChainExecutor {
    GatedLeafExecutor::new(gate, cancel)
}

#[async_trait]
impl ChainExecutor for GatedLeafExecutor {
    async fn run_child_chain(
        &self,
        _steps: &[SubActionStep],
        arg_stack: &ArgStack,
        _parent_event_id: EventId,
    ) -> Result<ChildChainOutcome, RegistryError> {
        Ok(ChildChainOutcome {
            signal: ChainSignal::Error(engine_messages::nested_steps_unavailable().into()),
            arg_stack: arg_stack.clone(),
            telemetry: Vec::new(),
        })
    }

    fn cancel_signal(&self) -> CancelSignal {
        self.cancel.clone()
    }

    fn integration_availability(&self) -> Option<Arc<dyn IntegrationAvailability>> {
        Some(Arc::new(self.gate.clone()))
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{IntegrationId, SubActionConfig};

    use super::*;

    fn twitch() -> IntegrationId {
        IntegrationId::from_static("twitch")
    }

    #[tokio::test]
    async fn the_quick_action_executor_reports_live_gate_state_to_scripts() {
        let gate = IntegrationGate::new();
        let executor = GatedLeafExecutor::new(gate.clone(), CancelSignal::new());
        let availability = executor
            .integration_availability()
            .expect("the quick-action executor must expose integration availability");

        gate.disable(twitch());
        let while_disabled = availability.is_disabled(&twitch());
        gate.enable(&twitch());
        let after_enable = availability.is_disabled(&twitch());

        assert!(
            while_disabled,
            "a disable after construction must be visible"
        );
        assert!(!after_enable, "a re-enable must be visible");
    }

    #[tokio::test]
    async fn the_quick_action_executor_refuses_child_chains_without_running_them() {
        let executor = GatedLeafExecutor::new(IntegrationGate::new(), CancelSignal::new());
        let stack = ArgStack::new().set("user".to_owned(), forge_types::Variant::Int(7));
        let steps = [SubActionStep {
            kind_id: "test.step".to_owned(),
            config: SubActionConfig::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }];

        let outcome = executor
            .run_child_chain(&steps, &stack, EventId::new())
            .await
            .unwrap();

        assert_eq!(
            outcome.signal,
            ChainSignal::Error(engine_messages::nested_steps_unavailable().into())
        );
        assert!(outcome.telemetry.is_empty(), "no child step may run");
        assert_eq!(outcome.arg_stack.snapshot(), stack.snapshot());
    }
}
