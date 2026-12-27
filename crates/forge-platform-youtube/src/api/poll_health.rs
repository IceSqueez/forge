use std::sync::Arc;

pub(crate) const CONSECUTIVE_POLL_FAILURES_FOR_LOSS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PollLinkHealth {
    Healthy,
    Lost,
}

pub(crate) type PollHealthReporter = Arc<dyn Fn(PollLinkHealth) + Send + Sync>;

pub(crate) struct PollHealthTracker {
    reporter: PollHealthReporter,
    consecutive_failures: u32,
    lost: bool,
    confirmed: bool,
}

impl PollHealthTracker {
    pub(crate) fn new(reporter: PollHealthReporter) -> Self {
        Self {
            reporter,
            consecutive_failures: 0,
            lost: false,
            confirmed: false,
        }
    }

    pub(crate) fn succeeded(&mut self) {
        self.consecutive_failures = 0;
        if self.lost || !self.confirmed {
            self.lost = false;
            self.confirmed = true;
            self.report(PollLinkHealth::Healthy);
        }
    }

    pub(crate) fn failed(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if !self.lost && self.consecutive_failures >= CONSECUTIVE_POLL_FAILURES_FOR_LOSS {
            self.lost = true;
            self.report(PollLinkHealth::Lost);
        }
    }

    fn report(&self, health: PollLinkHealth) {
        (self.reporter)(health);
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use std::sync::Mutex;

    use super::*;

    enum Poll {
        Ok,
        Fail,
    }

    fn reports_after(polls: &[Poll]) -> Vec<PollLinkHealth> {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&reports);
        let mut tracker = PollHealthTracker::new(Arc::new(move |health| {
            sink.lock().unwrap().push(health);
        }));
        for poll in polls {
            match poll {
                Poll::Ok => tracker.succeeded(),
                Poll::Fail => tracker.failed(),
            }
        }
        reports.lock().unwrap().clone()
    }

    fn failures(count: u32) -> Vec<Poll> {
        (0..count).map(|_| Poll::Fail).collect()
    }

    mod loss {
        use super::*;

        #[rstest]
        #[case::below_threshold(CONSECUTIVE_POLL_FAILURES_FOR_LOSS - 1, vec![])]
        #[case::at_threshold(CONSECUTIVE_POLL_FAILURES_FOR_LOSS, vec![PollLinkHealth::Lost])]
        fn is_reported_at_failure_threshold(
            #[case] count: u32,
            #[case] expected: Vec<PollLinkHealth>,
        ) {
            assert_eq!(reports_after(&failures(count)), expected);
        }

        #[test]
        fn is_reported_once_past_threshold() {
            let reports = reports_after(&failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS * 2));
            assert_eq!(reports, [PollLinkHealth::Lost]);
        }

        #[test]
        fn needs_full_new_streak_after_recovery() {
            let mut polls = failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS);
            polls.push(Poll::Ok);
            polls.extend(failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS - 1));
            assert_eq!(
                reports_after(&polls),
                [PollLinkHealth::Lost, PollLinkHealth::Healthy]
            );
        }
    }

    mod failure_count {
        use super::*;

        #[test]
        fn restarts_on_success_before_threshold() {
            let mut polls = failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS - 1);
            polls.push(Poll::Ok);
            polls.extend(failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS - 1));
            assert_eq!(reports_after(&polls), [PollLinkHealth::Healthy]);
        }
    }

    mod recovery {
        use super::*;

        #[test]
        fn is_reported_once_on_first_success_after_loss() {
            let mut polls = failures(CONSECUTIVE_POLL_FAILURES_FOR_LOSS);
            polls.extend([Poll::Ok, Poll::Ok]);
            assert_eq!(
                reports_after(&polls),
                [PollLinkHealth::Lost, PollLinkHealth::Healthy]
            );
        }
    }

    mod healthy {
        use super::*;

        #[test]
        fn is_reported_once_on_first_success() {
            assert_eq!(
                reports_after(&[Poll::Ok, Poll::Ok, Poll::Ok]),
                [PollLinkHealth::Healthy]
            );
        }
    }
}
