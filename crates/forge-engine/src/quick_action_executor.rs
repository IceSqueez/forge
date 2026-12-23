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
