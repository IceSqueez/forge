#![expect(clippy::expect_used, reason = "test fixtures")]

pub(crate) mod runners;

use std::sync::Arc;

use forge_engine::ChainEngine;
use forge_registry::{CancelSignal, ChainExecutor, ChildChainOutcome};
use forge_types::{ArgStack, EventId, SubActionStep};

pub(crate) async fn run_chain(
    engine: &Arc<ChainEngine>,
    steps: &[SubActionStep],
    stack: &ArgStack,
    cancel: &CancelSignal,
) -> ChildChainOutcome {
    engine
        .root_scope(cancel.clone())
        .run_child_chain(steps, stack, EventId::new())
        .await
        .expect("a top-level chain stays within the nesting limit")
}

pub(crate) async fn run_top(
    engine: &Arc<ChainEngine>,
    steps: Vec<SubActionStep>,
) -> ChildChainOutcome {
    run_chain(engine, &steps, &ArgStack::new(), &CancelSignal::new()).await
}
