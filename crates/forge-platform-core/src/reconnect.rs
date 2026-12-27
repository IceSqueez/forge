use std::future::Future;
use std::sync::RwLock;
use std::time::Duration;

use forge_net::Backoff;
use forge_types::{MessageRef, RecoverRwLock};
use tokio::sync::watch;

use crate::chat::AtomicConnectionState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedialPhase {
    Dialing,
    BackingOff,
    Parked,
}

pub struct AutoReconnectSwitch {
    enabled: watch::Sender<bool>,
    phase: watch::Sender<RedialPhase>,
}

impl AutoReconnectSwitch {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled: watch::Sender::new(enabled),
            phase: watch::Sender::new(RedialPhase::Dialing),
        }
    }

    pub fn set(&self, enabled: bool) {
        self.enabled.send_replace(enabled);
    }

    pub fn is_enabled(&self) -> bool {
        *self.enabled.borrow()
    }

    pub fn watch(&self) -> AutoReconnectWatch {
        AutoReconnectWatch {
            enabled: self.enabled.subscribe(),
            phase: self.phase.clone(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn reached_phase(&self, wanted: RedialPhase) {
        if self
            .phase
            .subscribe()
            .wait_for(|phase| *phase == wanted)
            .await
            .is_err()
        {
            tracing::debug!("the reconnect switch closed before reaching a redial phase");
        }
    }
}

#[derive(Clone)]
pub struct AutoReconnectWatch {
    enabled: watch::Receiver<bool>,
    phase: watch::Sender<RedialPhase>,
}

impl AutoReconnectWatch {
    pub fn is_enabled(&mut self) -> bool {
        *self.enabled.borrow_and_update()
    }

    async fn reaches(&mut self, wanted: bool) -> bool {
        self.enabled
            .wait_for(|enabled| *enabled == wanted)
            .await
            .is_ok()
    }

    fn enter(&self, phase: RedialPhase) {
        self.phase.send_replace(phase);
    }
}

pub enum SessionEnd {
    Stopped,
    AttemptFailed,
    SessionLost,
}

pub trait ReconnectingSession: Send + Sync {
    fn stop_requested(&self) -> impl Future<Output = ()> + Send;

    fn retry_scheduled(&self, delay: Duration);

    fn stopped_while_retrying(&self);

    fn auto_reconnect_turned_off(&self);

    fn attempt(&mut self, reconnecting: bool) -> impl Future<Output = SessionEnd> + Send;
}

enum RetryWait {
    Elapsed,
    Disabled,
    Shutdown,
}

async fn wait_before_retry<S: ReconnectingSession>(
    delay: Duration,
    session: &S,
    auto_reconnect: &mut AutoReconnectWatch,
) -> RetryWait {
    tokio::select! {
        () = tokio::time::sleep(delay) => RetryWait::Elapsed,
        () = session.stop_requested() => RetryWait::Shutdown,
        _ = auto_reconnect.reaches(false) => RetryWait::Disabled,
    }
}

async fn park_until_auto_reconnect<S: ReconnectingSession>(
    session: &S,
    auto_reconnect: &mut AutoReconnectWatch,
) -> bool {
    tokio::select! {
        () = session.stop_requested() => false,
        resumed = auto_reconnect.reaches(true) => resumed,
    }
}

pub async fn run_reconnect_loop<S: ReconnectingSession>(
    session: &mut S,
    mut backoff: Backoff,
    mut auto_reconnect: AutoReconnectWatch,
) {
    let mut reconnecting = false;

    loop {
        if reconnecting {
            let delay = backoff.next_delay();
            let wait = if auto_reconnect.is_enabled() {
                session.retry_scheduled(delay);
                auto_reconnect.enter(RedialPhase::BackingOff);
                wait_before_retry(delay, session, &mut auto_reconnect).await
            } else {
                RetryWait::Disabled
            };
            match wait {
                RetryWait::Elapsed => {}
                RetryWait::Shutdown => {
                    session.stopped_while_retrying();
                    return;
                }
                RetryWait::Disabled => {
                    session.auto_reconnect_turned_off();
                    auto_reconnect.enter(RedialPhase::Parked);
                    if !park_until_auto_reconnect(session, &mut auto_reconnect).await {
                        return;
                    }
                    backoff.reset();
                }
            }
        }

        auto_reconnect.enter(RedialPhase::Dialing);
        match session.attempt(reconnecting).await {
            SessionEnd::Stopped => return,
            SessionEnd::AttemptFailed => reconnecting = true,
            SessionEnd::SessionLost => {
                backoff.reset();
                reconnecting = true;
            }
        }
    }
}

pub fn record_connection_failure(
    state: &AtomicConnectionState,
    slot: &RwLock<Option<MessageRef>>,
    failure: Option<MessageRef>,
) {
    let previous = std::mem::replace(&mut *slot.write_recover(), failure.clone());
    if previous != failure {
        state.mark_status_changed();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use forge_events::ConnectionState;
    use forge_types::MessageCode;

    use super::*;

    const LOST: MessageCode = MessageCode::from_static("test", "connection-lost");
    const REFUSED: MessageCode = MessageCode::from_static("test", "connection-refused");
    const BEYOND_ANY_GUARD: Duration = Duration::from_secs(100 * 24 * 3600);
    const HANG_GUARD: Duration = Duration::from_secs(30);

    async fn is_ready(wait: Pin<&mut impl Future<Output = ()>>) -> bool {
        tokio::time::timeout(Duration::ZERO, wait).await.is_ok()
    }

    #[derive(Default)]
    struct SessionLog {
        attempts: Vec<bool>,
        retries_scheduled: usize,
        stopped_while_retrying: bool,
        turned_off: usize,
    }

    struct ScriptedSession {
        ends: VecDeque<SessionEnd>,
        log: Arc<Mutex<SessionLog>>,
        stop: watch::Receiver<bool>,
    }

    impl ScriptedSession {
        fn new(
            ends: impl IntoIterator<Item = SessionEnd>,
        ) -> (Self, Arc<Mutex<SessionLog>>, watch::Sender<bool>) {
            let log = Arc::new(Mutex::new(SessionLog::default()));
            let (stop_tx, stop) = watch::channel(false);
            let session = Self {
                ends: ends.into_iter().collect(),
                log: Arc::clone(&log),
                stop,
            };
            (session, log, stop_tx)
        }
    }

    impl ReconnectingSession for ScriptedSession {
        fn stop_requested(&self) -> impl Future<Output = ()> + Send {
            let mut stop = self.stop.clone();
            async move {
                if stop.wait_for(|stopped| *stopped).await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        }

        fn retry_scheduled(&self, _delay: Duration) {
            self.log.lock().unwrap().retries_scheduled += 1;
        }

        fn stopped_while_retrying(&self) {
            self.log.lock().unwrap().stopped_while_retrying = true;
        }

        fn auto_reconnect_turned_off(&self) {
            self.log.lock().unwrap().turned_off += 1;
        }

        fn attempt(&mut self, reconnecting: bool) -> impl Future<Output = SessionEnd> + Send {
            self.log.lock().unwrap().attempts.push(reconnecting);
            let end = self.ends.pop_front().unwrap_or(SessionEnd::Stopped);
            async move { end }
        }
    }

    fn endless_backoff() -> Backoff {
        Backoff::new(BEYOND_ANY_GUARD, BEYOND_ANY_GUARD)
    }

    fn spawn_loop(
        mut session: ScriptedSession,
        switch: &AutoReconnectSwitch,
    ) -> tokio::task::JoinHandle<()> {
        let watch = switch.watch();
        tokio::spawn(
            async move { run_reconnect_loop(&mut session, endless_backoff(), watch).await },
        )
    }

    async fn within_guard<T>(work: impl Future<Output = T>) -> T {
        tokio::time::timeout(HANG_GUARD, work)
            .await
            .expect("the reconnect loop hung")
    }

    mod run_reconnect_loop {
        use super::*;

        #[tokio::test]
        async fn failed_attempt_with_auto_reconnect_off_parks_without_retrying() {
            let switch = AutoReconnectSwitch::new(false);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);

            within_guard(switch.reached_phase(RedialPhase::Parked)).await;
            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.lock().unwrap().attempts, [false]);
        }

        #[tokio::test]
        async fn turning_auto_reconnect_off_while_backing_off_parks_without_waiting_out_pause() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);
            within_guard(switch.reached_phase(RedialPhase::BackingOff)).await;

            switch.set(false);
            within_guard(switch.reached_phase(RedialPhase::Parked)).await;
            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.lock().unwrap().turned_off, 1);
        }

        #[tokio::test]
        async fn turning_auto_reconnect_back_on_redials_parked_loop_without_pause() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, _stop) =
                ScriptedSession::new([SessionEnd::AttemptFailed, SessionEnd::Stopped]);
            let running = spawn_loop(session, &switch);
            within_guard(switch.reached_phase(RedialPhase::BackingOff)).await;
            switch.set(false);
            within_guard(switch.reached_phase(RedialPhase::Parked)).await;

            switch.set(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.lock().unwrap().attempts, [false, true]);
        }

        #[tokio::test]
        async fn stop_while_backing_off_reports_stopped_while_retrying() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);
            within_guard(switch.reached_phase(RedialPhase::BackingOff)).await;

            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert!(log.lock().unwrap().stopped_while_retrying);
        }
    }

    mod record_connection_failure {
        use super::*;

        fn recorded(previous: Option<MessageCode>, next: Option<MessageCode>) -> bool {
            let state = AtomicConnectionState::new(ConnectionState::Reconnecting);
            let slot = RwLock::new(previous.map(MessageRef::new));
            let mut revisions = state.status_revisions();

            super::super::record_connection_failure(&state, &slot, next.map(MessageRef::new));

            revisions.moved()
        }

        #[test]
        fn none_replacing_none_keeps_status_revision() {
            assert!(!recorded(None, None));
        }

        #[test]
        fn first_failure_moves_status_revision() {
            assert!(recorded(None, Some(LOST)));
        }

        #[test]
        fn same_failure_again_keeps_status_revision() {
            assert!(!recorded(Some(LOST), Some(LOST)));
        }

        #[test]
        fn different_failure_moves_status_revision() {
            assert!(recorded(Some(LOST), Some(REFUSED)));
        }

        #[test]
        fn cleared_failure_moves_status_revision() {
            assert!(recorded(Some(REFUSED), None));
        }
    }

    mod reached_phase {
        use super::*;

        #[tokio::test]
        async fn answers_at_once_for_phase_already_entered() {
            let switch = AutoReconnectSwitch::new(true);
            switch.watch().enter(RedialPhase::BackingOff);

            let wait = switch.reached_phase(RedialPhase::BackingOff);
            tokio::pin!(wait);

            assert!(is_ready(wait.as_mut()).await);
        }

        #[tokio::test]
        async fn waits_while_still_dialing() {
            let switch = AutoReconnectSwitch::new(true);

            let wait = switch.reached_phase(RedialPhase::Parked);
            tokio::pin!(wait);

            assert!(!is_ready(wait.as_mut()).await);
        }

        #[tokio::test]
        async fn ignores_other_entered_phase() {
            let switch = AutoReconnectSwitch::new(true);
            let watcher = switch.watch();
            let wait = switch.reached_phase(RedialPhase::Parked);
            tokio::pin!(wait);

            watcher.enter(RedialPhase::BackingOff);

            assert!(!is_ready(wait.as_mut()).await);
        }

        #[tokio::test]
        async fn completes_once_watcher_enters_wanted_phase() {
            let switch = AutoReconnectSwitch::new(true);
            let watcher = switch.watch();
            let wait = switch.reached_phase(RedialPhase::Parked);
            tokio::pin!(wait);

            watcher.enter(RedialPhase::Parked);

            assert!(is_ready(wait.as_mut()).await);
        }

        #[tokio::test]
        async fn reads_current_phase_not_one_already_left() {
            let switch = AutoReconnectSwitch::new(true);
            let watcher = switch.watch();
            watcher.enter(RedialPhase::Parked);
            watcher.enter(RedialPhase::Dialing);

            let wait = switch.reached_phase(RedialPhase::Parked);
            tokio::pin!(wait);

            assert!(!is_ready(wait.as_mut()).await);
        }
    }
}
