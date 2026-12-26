use std::sync::Arc;

use forge_bus::{EventBus, EventBusConfig, NullEventLogRepo};
use forge_engine::{
    ActionCancelRegistry, ActionEngineHandle, ActionEngineParts, EngineTunables, QueueMode,
    QueueScheduler, QueueSchedulerHandle, spawn_action_engine,
};
use forge_registry::SubActionRegistry;
use forge_types::Queue;

use super::{StubActions, StubHistory, stub_catalog};

pub fn stub_action_engine(bus: Arc<EventBus>) -> ActionEngineHandle {
    spawn_action_engine(ActionEngineParts {
        bus,
        catalog: stub_catalog(),
        actions: Arc::new(StubActions),
        history: Arc::new(StubHistory),
        sub_action_registry: Arc::new(SubActionRegistry::new()),
        cancel_registry: Arc::new(ActionCancelRegistry::new()),
        date_names: forge_bus::DateNamesHandle::default(),
        config: EngineTunables::default(),
    })
}

pub fn held_queue_scheduler(rt: &tokio::runtime::Runtime, queue: Queue) -> QueueSchedulerHandle {
    rt.block_on(async {
        let bus = EventBus::new(Arc::new(NullEventLogRepo), EventBusConfig::default());
        let engine = stub_action_engine(Arc::clone(&bus));
        let id = queue.id;
        let scheduler = QueueScheduler::spawn(engine, bus, vec![queue]);
        scheduler
            .set_mode(id, QueueMode::HOLDING)
            .await
            .expect("the queue was registered at spawn");
        scheduler
    })
}
