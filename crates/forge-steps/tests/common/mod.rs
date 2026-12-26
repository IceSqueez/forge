#![allow(dead_code)]

pub(crate) mod runners;

use std::sync::Arc;

use forge_engine::{ChainEngine, ChainRun};
use forge_registry::CancelSignal;
use forge_types::{ArgStack, EventId, SubActionStep};

pub(crate) async fn run_top(engine: &Arc<ChainEngine>, steps: Vec<SubActionStep>) -> ChainRun {
    engine
        .run_sequential(
            &steps,
            &ArgStack::new(),
            EventId::new(),
            &CancelSignal::new(),
        )
        .await
}
