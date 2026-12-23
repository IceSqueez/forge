use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use forge_types::{ActionId, QueueId};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueDepth {
    pub pending: usize,
    pub in_flight: usize,
    pub overflowed: u64,
}

pub type QueueDepths = HashMap<QueueId, QueueDepth>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunningAction {
    pub action_id: ActionId,
    pub started_at: Instant,
}

pub type QueueRunning = HashMap<QueueId, Vec<RunningAction>>;

#[derive(Default)]
struct Board {
    depths: QueueDepths,
    running: QueueRunning,
    epochs: HashMap<QueueId, u64>,
    next_epoch: u64,
}

pub struct QueueDepthWatch {
    board: watch::Receiver<Board>,
}

impl QueueDepthWatch {
    pub fn current(&self) -> QueueDepths {
        self.board.borrow().depths.clone()
    }

    pub fn running(&self) -> QueueRunning {
        self.board.borrow().running.clone()
    }

    pub async fn changed(&mut self) -> Option<QueueDepths> {
        self.board.changed().await.ok()?;
        Some(self.board.borrow_and_update().depths.clone())
    }
}

#[derive(Clone)]
pub(crate) struct DepthBoard {
    board: Arc<watch::Sender<Board>>,
}

impl DepthBoard {
    pub(crate) fn new() -> Self {
        Self {
            board: Arc::new(watch::Sender::new(Board::default())),
        }
    }

    pub(crate) fn watch(&self) -> QueueDepthWatch {
        QueueDepthWatch {
            board: self.board.subscribe(),
        }
    }

    pub(crate) fn register(&self, id: QueueId) -> DepthCell {
        let mut epoch = 0;
        self.board.send_modify(|board| {
            epoch = board.next_epoch;
            board.next_epoch = board.next_epoch.wrapping_add(1);
            board.epochs.insert(id, epoch);
            board.depths.insert(id, QueueDepth::default());
            board.running.remove(&id);
        });
        DepthCell {
            id,
            epoch,
            board: Arc::clone(&self.board),
        }
    }

    pub(crate) fn deregister(&self, id: &QueueId) {
        self.board.send_if_modified(|board| {
            board.epochs.remove(id);
            board.running.remove(id);
            board.depths.remove(id).is_some()
        });
    }
}

#[derive(Clone)]
pub(crate) struct DepthCell {
    id: QueueId,
    epoch: u64,
    board: Arc<watch::Sender<Board>>,
}

impl DepthCell {
    pub(crate) fn update(&self, apply: impl FnOnce(&mut QueueDepth)) {
        self.board.send_if_modified(|board| {
            if board.epochs.get(&self.id) != Some(&self.epoch) {
                return false;
            }
            let Some(depth) = board.depths.get_mut(&self.id) else {
                return false;
            };
            let before = *depth;
            apply(depth);
            *depth != before
        });
    }

    pub(crate) fn publish_running(&self, running: Vec<RunningAction>) {
        self.board.send_if_modified(|board| {
            if board.epochs.get(&self.id) != Some(&self.epoch) {
                return false;
            }
            let Some(depth) = board.depths.get_mut(&self.id) else {
                return false;
            };
            let published = board.running.get(&self.id).map_or(&[][..], Vec::as_slice);
            if depth.in_flight == running.len() && published == running {
                return false;
            }
            depth.in_flight = running.len();
            board.running.insert(self.id, running);
            true
        });
    }
}
