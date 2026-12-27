use forge_types::RecoverMutex;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::watch;

const NO_GENERATION: u64 = 0;

#[derive(Clone, Copy)]
pub(crate) struct Generation(u64);

#[derive(Clone)]
pub(crate) struct RunState {
    running: watch::Sender<bool>,
    current: Arc<Mutex<u64>>,
}

#[derive(Debug, Clone)]
pub struct ServerRunWatch(watch::Receiver<bool>);

impl ServerRunWatch {
    pub fn is_running(&self) -> bool {
        *self.0.borrow()
    }

    pub fn latest(&mut self) -> bool {
        *self.0.borrow_and_update()
    }

    pub fn take_changed(&mut self) -> bool {
        let changed = self.0.has_changed().unwrap_or(false);
        self.0.mark_unchanged();
        changed
    }

    pub async fn changed(&mut self) -> Option<bool> {
        self.0.changed().await.ok()?;
        Some(*self.0.borrow_and_update())
    }
}

impl RunState {
    pub(crate) fn new(running: watch::Sender<bool>) -> Self {
        Self {
            running,
            current: Arc::new(Mutex::new(NO_GENERATION)),
        }
    }

    pub(crate) fn subscribe(&self) -> ServerRunWatch {
        ServerRunWatch(self.running.subscribe())
    }

    pub(crate) fn claim(&self) -> Generation {
        let mut current = self.current();
        *current += 1;
        Generation(*current)
    }

    pub(crate) fn report_running(&self, generation: Generation) {
        let current = self.current();
        if *current == generation.0 {
            self.running.send_replace(true);
        }
    }

    pub(crate) fn report_stopped(&self, generation: Generation) {
        let current = self.current();
        if *current == generation.0 {
            self.running.send_replace(false);
        }
    }

    pub(crate) fn stop(&self) {
        let mut current = self.current();
        *current += 1;
        self.running.send_replace(false);
    }

    fn current(&self) -> MutexGuard<'_, u64> {
        self.current.lock_recover()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use Step::{Claim, ReportRunning, ReportStopped, Stop};

    const RUNNING: bool = true;
    const STOPPED: bool = false;

    #[derive(Clone, Copy)]
    enum Step {
        Claim,
        Stop,
        ReportRunning(usize),
        ReportStopped(usize),
    }

    fn replay(initial: bool, script: &[Step]) -> bool {
        let (tx, rx) = watch::channel(initial);
        let state = RunState::new(tx);
        let mut claimed: Vec<Generation> = Vec::new();
        for step in script {
            match *step {
                Step::Claim => claimed.push(state.claim()),
                Step::Stop => state.stop(),
                Step::ReportRunning(nth) => state.report_running(claimed[nth]),
                Step::ReportStopped(nth) => state.report_stopped(claimed[nth]),
            }
        }
        *rx.borrow()
    }

    #[rstest]
    #[case::newest_claim_reports_running(STOPPED, &[Claim, ReportRunning(0)], RUNNING)]
    #[case::newest_claim_reports_stopped(RUNNING, &[Claim, ReportStopped(0)], STOPPED)]
    #[case::superseded_claim_cannot_report_stopped(
        RUNNING,
        &[Claim, ReportRunning(0), Claim, ReportStopped(0)],
        RUNNING
    )]
    #[case::superseded_claim_cannot_report_running(STOPPED, &[Claim, Claim, ReportRunning(0)], STOPPED)]
    #[case::stop_supersedes_live_claim(
        RUNNING,
        &[Claim, ReportRunning(0), Stop, ReportRunning(0)],
        STOPPED
    )]
    #[case::claim_after_stop_reports(RUNNING, &[Claim, Stop, Claim, ReportRunning(1)], RUNNING)]
    fn only_newest_claim_moves_run_state(
        #[case] initial: bool,
        #[case] script: &[Step],
        #[case] expected: bool,
    ) {
        assert_eq!(replay(initial, script), expected);
    }
}
