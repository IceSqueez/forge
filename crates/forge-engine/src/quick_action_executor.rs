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

    mod integration_availability {
        use super::*;

        #[tokio::test]
        async fn reports_disable_made_after_construction() {
            let gate = IntegrationGate::new();
            let executor = GatedLeafExecutor::new(gate.clone(), CancelSignal::new());
            let availability = executor.integration_availability().unwrap();

            gate.disable(twitch());

            assert!(availability.is_disabled(&twitch()));
        }

        #[tokio::test]
        async fn reports_re_enable() {
            let gate = IntegrationGate::new();
            let executor = GatedLeafExecutor::new(gate.clone(), CancelSignal::new());
            let availability = executor.integration_availability().unwrap();
            gate.disable(twitch());

            gate.enable(&twitch());

            assert!(!availability.is_disabled(&twitch()));
        }
    }

    mod run_child_chain {
        use super::*;

        fn steps() -> [SubActionStep; 1] {
            [SubActionStep {
                kind_id: "test.step".to_owned(),
                config: SubActionConfig::new(),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            }]
        }

        #[tokio::test]
        async fn refuses_with_nested_steps_unavailable() {
            let executor = GatedLeafExecutor::new(IntegrationGate::new(), CancelSignal::new());

            let outcome = executor
                .run_child_chain(&steps(), &ArgStack::new(), EventId::new())
                .await
                .unwrap();

            assert_eq!(
                outcome.signal,
                ChainSignal::Error(engine_messages::nested_steps_unavailable().into())
            );
        }

        #[tokio::test]
        async fn runs_no_child_step() {
            let executor = GatedLeafExecutor::new(IntegrationGate::new(), CancelSignal::new());

            let outcome = executor
                .run_child_chain(&steps(), &ArgStack::new(), EventId::new())
                .await
                .unwrap();

            assert!(outcome.telemetry.is_empty());
        }

        #[tokio::test]
        async fn returns_arg_stack_unchanged() {
            let executor = GatedLeafExecutor::new(IntegrationGate::new(), CancelSignal::new());
            let stack = ArgStack::new().set("user".to_owned(), forge_types::Variant::Int(7));

            let outcome = executor
                .run_child_chain(&steps(), &stack, EventId::new())
                .await
                .unwrap();

            assert_eq!(outcome.arg_stack.snapshot(), stack.snapshot());
        }
    }
}
