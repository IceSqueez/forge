use std::collections::HashMap;
use std::time::Duration;

use forge_types::ActionId;
use tokio::time::Instant;

use super::intent::{ActionFailureNotice, NotificationIntent};

pub(crate) const ACTION_FAILURE_REARM: Duration = Duration::from_secs(30 * 60);
pub(crate) const ACTION_NOTICE_WINDOW: Duration = Duration::from_secs(60);
pub(crate) const MAX_ACTION_NOTICES_PER_WINDOW: u32 = 3;

struct NoticeWindow {
    opened_at: Instant,
    shown: u32,
    folded: u32,
}

impl NoticeWindow {
    fn opened(now: Instant) -> Self {
        Self {
            opened_at: now,
            shown: 1,
            folded: 0,
        }
    }

    fn closes_at(&self) -> Instant {
        self.opened_at + ACTION_NOTICE_WINDOW
    }
}

#[derive(Default)]
pub(super) struct ActionFailureGate {
    silenced_since: HashMap<ActionId, Instant>,
    window: Option<NoticeWindow>,
}

impl ActionFailureGate {
    pub(super) fn succeeded(&mut self, action_id: &ActionId) {
        self.silenced_since.remove(action_id);
    }

    pub(super) fn failed(
        &mut self,
        notice: ActionFailureNotice,
        now: Instant,
        out: &mut Vec<NotificationIntent>,
    ) {
        self.flush_due(now, out);
        let still_silenced = self
            .silenced_since
            .get(&notice.action_id)
            .is_some_and(|since| now.saturating_duration_since(*since) < ACTION_FAILURE_REARM);
        if still_silenced {
            return;
        }
        self.silenced_since
            .retain(|_, since| now.saturating_duration_since(*since) < ACTION_FAILURE_REARM);
        self.silenced_since.insert(notice.action_id, now);
        if self.admit(now) {
            out.push(NotificationIntent::ActionFailed(notice));
        }
    }

    pub(super) fn flush_due(&mut self, now: Instant, out: &mut Vec<NotificationIntent>) {
        let Some(window) = &self.window else {
            return;
        };
        if now < window.closes_at() {
            return;
        }
        let folded = window.folded;
        if folded == 0 {
            self.window = None;
            return;
        }
        out.push(NotificationIntent::ActionFailuresFolded { count: folded });
        self.window = Some(NoticeWindow::opened(now));
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.window
            .as_ref()
            .filter(|window| window.folded > 0)
            .map(NoticeWindow::closes_at)
    }

    fn admit(&mut self, now: Instant) -> bool {
        match &mut self.window {
            Some(window) if now < window.closes_at() => {
                if window.shown < MAX_ACTION_NOTICES_PER_WINDOW {
                    window.shown += 1;
                    true
                } else {
                    window.folded += 1;
                    false
                }
            }
            _ => {
                self.window = Some(NoticeWindow::opened(now));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn notice(action_id: ActionId) -> ActionFailureNotice {
        ActionFailureNotice {
            action_id,
            action_name: "action".to_owned(),
            reason: None,
        }
    }

    fn fail(
        gate: &mut ActionFailureGate,
        action_id: ActionId,
        at: Instant,
    ) -> Vec<NotificationIntent> {
        let mut out = Vec::new();
        gate.failed(notice(action_id), at, &mut out);
        out
    }

    fn flush(gate: &mut ActionFailureGate, at: Instant) -> Vec<NotificationIntent> {
        let mut out = Vec::new();
        gate.flush_due(at, &mut out);
        out
    }

    fn fail_distinct(
        gate: &mut ActionFailureGate,
        count: usize,
        at: Instant,
    ) -> Vec<NotificationIntent> {
        (0..count)
            .flat_map(|_| fail(gate, ActionId::new(), at))
            .collect()
    }

    fn shown(intents: &[NotificationIntent]) -> usize {
        intents
            .iter()
            .filter(|intent| matches!(intent, NotificationIntent::ActionFailed(_)))
            .count()
    }

    #[test]
    fn repeated_failures_of_one_action_notify_once() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        let action = ActionId::new();
        let intents: Vec<_> = [Duration::ZERO, 10 * SECOND, ACTION_FAILURE_REARM - SECOND]
            .into_iter()
            .flat_map(|offset| fail(&mut gate, action, t0 + offset))
            .collect();
        assert_eq!(
            intents,
            vec![NotificationIntent::ActionFailed(notice(action))]
        );
    }

    #[rstest]
    #[case::one_second_short(ACTION_FAILURE_REARM - SECOND, false)]
    #[case::at_window(ACTION_FAILURE_REARM, true)]
    fn silenced_action_rearms_at_rearm_window(
        #[case] offset: Duration,
        #[case] notifies_again: bool,
    ) {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        let action = ActionId::new();
        fail(&mut gate, action, t0);
        let again = fail(&mut gate, action, t0 + offset);
        assert_eq!(shown(&again) == 1, notifies_again);
    }

    #[test]
    fn success_rearms_action_for_next_failure() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        let action = ActionId::new();
        fail(&mut gate, action, t0);
        gate.succeeded(&action);
        assert_eq!(shown(&fail(&mut gate, action, t0 + SECOND)), 1);
    }

    #[test]
    fn success_of_other_action_keeps_failing_one_silenced() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        let action = ActionId::new();
        fail(&mut gate, action, t0);
        gate.succeeded(&ActionId::new());
        assert!(fail(&mut gate, action, t0 + SECOND).is_empty());
    }

    mod burst_cap {
        use super::*;

        #[rstest]
        #[case::exactly_three(3)]
        #[case::four(4)]
        #[case::seven(7)]
        fn shows_three_notices(#[case] failures: usize) {
            let mut gate = ActionFailureGate::default();
            let intents = fail_distinct(&mut gate, failures, Instant::now());
            assert_eq!(shown(&intents), 3);
        }

        #[rstest]
        #[case::exactly_three(3, None)]
        #[case::four(4, Some(1))]
        #[case::seven(7, Some(4))]
        fn folds_rest_at_window_close(#[case] failures: usize, #[case] folded: Option<u32>) {
            let t0 = Instant::now();
            let mut gate = ActionFailureGate::default();
            fail_distinct(&mut gate, failures, t0);
            let summary = flush(&mut gate, t0 + ACTION_NOTICE_WINDOW);
            let expected: Vec<_> = folded
                .map(|count| NotificationIntent::ActionFailuresFolded { count })
                .into_iter()
                .collect();
            assert_eq!(summary, expected);
        }
    }

    mod deadline {
        use super::*;

        #[test]
        fn is_none_while_nothing_is_folded() {
            let mut gate = ActionFailureGate::default();
            fail_distinct(&mut gate, 3, Instant::now());
            assert_eq!(gate.deadline(), None);
        }

        #[test]
        fn is_window_close_once_failure_is_folded() {
            let t0 = Instant::now();
            let mut gate = ActionFailureGate::default();
            fail_distinct(&mut gate, 4, t0);
            assert_eq!(gate.deadline(), Some(t0 + ACTION_NOTICE_WINDOW));
        }
    }

    #[test]
    fn folded_summary_is_held_until_window_closes() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        fail_distinct(&mut gate, 4, t0);
        let early = flush(&mut gate, t0 + ACTION_NOTICE_WINDOW - SECOND);
        assert!(early.is_empty());
    }

    #[rstest]
    #[case::one_second_short(ACTION_NOTICE_WINDOW - SECOND, false)]
    #[case::at_close(ACTION_NOTICE_WINDOW, true)]
    fn failure_opens_fresh_window_at_window_close(
        #[case] offset: Duration,
        #[case] notifies: bool,
    ) {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        fail_distinct(&mut gate, 3, t0);
        let next = fail_distinct(&mut gate, 1, t0 + offset);
        assert_eq!(shown(&next) == 1, notifies);
    }

    #[test]
    fn folded_summary_counts_against_next_window_cap() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        fail_distinct(&mut gate, 4, t0);
        let close = t0 + ACTION_NOTICE_WINDOW;
        flush(&mut gate, close);
        let next = fail_distinct(&mut gate, 3, close + SECOND);
        assert_eq!(shown(&next), 2);
    }

    #[test]
    fn folded_action_stays_silenced_after_summary() {
        let t0 = Instant::now();
        let mut gate = ActionFailureGate::default();
        fail_distinct(&mut gate, 3, t0);
        let folded_action = ActionId::new();
        fail(&mut gate, folded_action, t0);
        let later = fail(&mut gate, folded_action, t0 + ACTION_NOTICE_WINDOW + SECOND);
        assert_eq!(
            later,
            vec![NotificationIntent::ActionFailuresFolded { count: 1 }]
        );
    }
}
