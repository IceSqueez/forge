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

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use serde_json::json;

    use super::*;

    fn mode_event(kind: &str, id: QueueId, processing: &str, intake: &str) -> Event {
        Event::new(
            EventSource::Core,
            kind,
            json!({
                "queue_id": id.to_string(),
                "queue_name": "default",
                "processing": processing,
                "intake": intake,
            }),
        )
    }

    fn idle() -> QueueDepth {
        QueueDepth {
            pending: 0,
            in_flight: 0,
            overflowed: 0,
        }
    }

    fn run() -> RunningAction {
        RunningAction {
            action_id: forge_types::ActionId::new(),
            started_at: std::time::Instant::now(),
        }
    }

    mod apply_event {
        use super::*;

        #[test]
        fn tracks_decoded_mode() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();

            health.apply_event(&mode_event("queue.paused", id, "frozen", "skip"));

            assert_eq!(health.mode(id), Some(QueueMode::PAUSED));
        }

        #[test]
        fn reports_change_for_first_mode() {
            let mut health = QueueHealth::default();

            assert!(health.apply_event(&mode_event(
                "queue.paused",
                QueueId::new(),
                "frozen",
                "skip"
            )));
        }

        #[test]
        fn reports_no_change_for_repeated_mode() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            let paused = mode_event("queue.paused", id, "frozen", "skip");
            health.apply_event(&paused);

            assert!(!health.apply_event(&paused));
        }

        #[test]
        fn reports_change_when_one_axis_flips() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            health.apply_event(&mode_event("queue.paused", id, "frozen", "skip"));

            assert!(health.apply_event(&mode_event("queue.draining", id, "running", "skip")));
        }

        fn cleared(id: QueueId) -> Event {
            Event::new(
                EventSource::Core,
                "queue.cleared",
                json!({ "queue_id": id.to_string(), "queue_name": "default", "keep_current": true }),
            )
        }

        #[test]
        fn reports_no_change_for_unreadable_event() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            health.apply_event(&mode_event("queue.paused", id, "frozen", "skip"));

            assert!(!health.apply_event(&cleared(id)));
        }

        #[test]
        fn keeps_mode_when_event_unreadable() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            health.apply_event(&mode_event("queue.paused", id, "frozen", "skip"));

            health.apply_event(&cleared(id));

            assert_eq!(health.mode(id), Some(QueueMode::PAUSED));
        }
    }

    mod apply_depths {
        use super::*;

        fn busy(id: QueueId) -> QueueDepths {
            QueueDepths::from([(
                id,
                QueueDepth {
                    pending: 2,
                    in_flight: 1,
                    overflowed: 0,
                },
            )])
        }

        #[test]
        fn reports_change_for_new_snapshot() {
            assert!(QueueHealth::default().apply_depths(busy(QueueId::new())));
        }

        #[test]
        fn reports_no_change_for_repeated_snapshot() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            health.apply_depths(busy(id));

            assert!(!health.apply_depths(busy(id)));
        }

        #[test]
        fn forgets_depth_of_queue_missing_from_snapshot() {
            let id = QueueId::new();
            let mut health = QueueHealth::default();
            health.apply_depths(busy(id));

            health.apply_depths(QueueDepths::new());

            assert_eq!(health.depth(id), None);
        }

        #[test]
        fn drops_mode_of_queue_missing_from_snapshot() {
            let (kept, removed) = (QueueId::new(), QueueId::new());
            let mut health = QueueHealth::default();
            health.apply_depths(QueueDepths::from([(kept, idle()), (removed, idle())]));
            health.apply_event(&mode_event("queue.paused", kept, "frozen", "skip"));
            health.apply_event(&mode_event("queue.held", removed, "frozen", "accept"));

            health.apply_depths(QueueDepths::from([(kept, idle())]));

            assert_eq!(
                (health.mode(kept), health.mode(removed)),
                (Some(QueueMode::PAUSED), None)
            );
        }
    }

    mod apply_running {
        use super::*;

        #[test]
        fn reports_change_for_first_run() {
            let busy = QueueRunning::from([(QueueId::new(), vec![run()])]);

            assert!(QueueHealth::default().apply_running(busy));
        }

        #[test]
        fn reports_no_change_for_repeated_list() {
            let busy = QueueRunning::from([(QueueId::new(), vec![run()])]);
            let mut health = QueueHealth::default();
            health.apply_running(busy.clone());

            assert!(!health.apply_running(busy));
        }

        #[test]
        fn reports_change_when_run_ends() {
            let mut health = QueueHealth::default();
            health.apply_running(QueueRunning::from([(QueueId::new(), vec![run()])]));

            assert!(health.apply_running(QueueRunning::new()));
        }
    }

    mod running {
        use super::*;

        #[test]
        fn returns_queue_runs() {
            let id = QueueId::new();
            let started = run();
            let mut health = QueueHealth::default();

            health.apply_running(QueueRunning::from([(id, vec![started])]));

            assert_eq!(health.running(id), [started]);
        }

        #[test]
        fn returns_empty_for_unknown_queue() {
            let mut health = QueueHealth::default();

            health.apply_running(QueueRunning::from([(QueueId::new(), vec![run()])]));

            assert!(health.running(QueueId::new()).is_empty());
        }
    }
}
