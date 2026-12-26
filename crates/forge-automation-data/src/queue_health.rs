use std::collections::HashMap;

use forge_engine::{
    QueueDepth, QueueDepths, QueueMode, QueueModeChanged, QueueRunning, RunningAction,
};
use forge_events::Event;
use forge_types::QueueId;

#[derive(Default)]
pub struct QueueHealth {
    modes: HashMap<QueueId, QueueMode>,
    depths: QueueDepths,
    running: QueueRunning,
}

impl QueueHealth {
    pub fn apply_depths(&mut self, depths: QueueDepths) -> bool {
        if self.depths == depths {
            return false;
        }
        self.modes.retain(|id, _| depths.contains_key(id));
        self.depths = depths;
        true
    }

    pub(crate) fn depth(&self, id: QueueId) -> Option<QueueDepth> {
        self.depths.get(&id).copied()
    }

    pub fn apply_running(&mut self, running: QueueRunning) -> bool {
        if self.running == running {
            return false;
        }
        self.running = running;
        true
    }

    pub(crate) fn running(&self, id: QueueId) -> &[RunningAction] {
        self.running.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn apply_event(&mut self, event: &Event) -> bool {
        let Some(changed) = QueueModeChanged::from_event(event) else {
            return false;
        };
        self.modes.insert(changed.queue_id, changed.mode) != Some(changed.mode)
    }

    pub(crate) fn mode(&self, id: QueueId) -> Option<QueueMode> {
        self.modes.get(&id).copied()
    }
}
