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

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;
    use rstest::rstest;

    use super::*;

    fn pending(depths: &QueueDepths, id: QueueId) -> Option<usize> {
        depths.get(&id).map(|depth| depth.pending)
    }

    fn run() -> RunningAction {
        RunningAction {
            action_id: ActionId::new(),
            started_at: Instant::now(),
        }
    }

    mod watch {
        use super::*;

        fn burst() -> (DepthBoard, QueueId, QueueDepthWatch) {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let cell = board.register(id);
            let watch = board.watch();
            for n in 1..=3 {
                cell.update(|depth| depth.pending = n);
            }
            (board, id, watch)
        }

        #[tokio::test]
        async fn coalesces_burst_into_one_change_with_final_depth() {
            let (_board, id, mut watch) = burst();

            let first = watch.changed().await.map(|depths| pending(&depths, id));

            assert_eq!(first, Some(Some(3)));
        }

        #[tokio::test]
        async fn leaves_no_change_after_coalesced_burst() {
            let (_board, _, mut watch) = burst();
            watch.changed().await;

            assert!(watch.changed().now_or_never().is_none());
        }

        #[test]
        fn ignores_write_that_changes_nothing() {
            let board = DepthBoard::new();
            let cell = board.register(QueueId::new());
            let mut watch = board.watch();

            cell.update(|depth| depth.pending = 0);
            board.deregister(&QueueId::new());

            assert!(watch.changed().now_or_never().is_none());
        }

        #[tokio::test]
        async fn ends_once_board_cells_are_gone() {
            let board = DepthBoard::new();
            let cell = board.register(QueueId::new());
            let mut watch = board.watch();

            drop(cell);
            drop(board);

            assert!(watch.changed().await.is_none());
        }
    }

    mod update {
        use super::*;

        #[test]
        fn ignores_cell_of_replaced_registration() {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let stale = board.register(id);
            let fresh = board.register(id);

            stale.update(|depth| depth.pending = 5);
            fresh.update(|depth| depth.in_flight = 1);

            assert_eq!(
                board.watch().current().get(&id).copied(),
                Some(QueueDepth {
                    pending: 0,
                    in_flight: 1,
                    overflowed: 0,
                })
            );
        }

        #[test]
        fn cannot_bring_back_deregistered_queue() {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let cell = board.register(id);
            cell.update(|depth| depth.pending = 2);

            board.deregister(&id);
            cell.update(|depth| depth.pending = 7);

            assert!(!board.watch().current().contains_key(&id));
        }
    }

    mod publish_running {
        use super::*;

        #[test]
        fn keeps_in_flight_depth_in_step_with_running_list() {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let cell = board.register(id);
            let runs = vec![run(), run()];

            cell.publish_running(runs.clone());

            let watch = board.watch();
            assert_eq!(
                (
                    watch.current().get(&id).map(|depth| depth.in_flight),
                    watch.running().get(&id).cloned(),
                ),
                (Some(2), Some(runs))
            );
        }

        fn stale_publish() -> (QueueId, RunningAction, QueueDepthWatch, DepthBoard) {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let stale = board.register(id);
            let fresh = board.register(id);
            let live = run();
            fresh.publish_running(vec![live]);
            let watch = board.watch();
            stale.publish_running(vec![run(), run()]);
            (id, live, watch, board)
        }

        #[test]
        fn ignores_runs_of_stale_registration() {
            let (id, live, watch, _board) = stale_publish();

            assert_eq!(
                (
                    watch.running().get(&id).cloned(),
                    watch.current().get(&id).map(|depth| depth.in_flight),
                ),
                (Some(vec![live]), Some(1))
            );
        }

        #[test]
        fn stale_registration_wakes_no_watcher() {
            let (_, _, mut watch, _board) = stale_publish();

            assert!(watch.changed().now_or_never().is_none());
        }

        #[test]
        fn empty_list_on_idle_queue_wakes_no_watcher() {
            let board = DepthBoard::new();
            let cell = board.register(QueueId::new());
            let mut watch = board.watch();

            cell.publish_running(Vec::new());

            assert!(watch.changed().now_or_never().is_none());
        }

        #[test]
        fn republishing_same_runs_wakes_no_watcher() {
            let board = DepthBoard::new();
            let cell = board.register(QueueId::new());
            let runs = vec![run()];
            cell.publish_running(runs.clone());
            let mut watch = board.watch();

            cell.publish_running(runs);

            assert!(watch.changed().now_or_never().is_none());
        }

        #[tokio::test]
        async fn swapping_run_wakes_watcher_at_same_depth() {
            let board = DepthBoard::new();
            let cell = board.register(QueueId::new());
            cell.publish_running(vec![run()]);
            let mut watch = board.watch();

            cell.publish_running(vec![run()]);

            assert!(watch.changed().await.is_some());
        }

        fn leave(board: &DepthBoard, id: QueueId) {
            board.deregister(&id);
        }

        fn rejoin(board: &DepthBoard, id: QueueId) {
            drop(board.register(id));
        }

        #[rstest]
        #[case::leaving(leave as fn(&DepthBoard, QueueId))]
        #[case::rejoining(rejoin as fn(&DepthBoard, QueueId))]
        fn forgets_runs_of_old_registration(#[case] reregister: fn(&DepthBoard, QueueId)) {
            let board = DepthBoard::new();
            let id = QueueId::new();
            let cell = board.register(id);
            cell.publish_running(vec![run()]);

            reregister(&board, id);
            cell.publish_running(vec![run()]);

            assert!(!board.watch().running().contains_key(&id));
        }
    }
}
