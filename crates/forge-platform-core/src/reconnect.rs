use std::future::Future;
use std::sync::RwLock;
use std::time::Duration;

use forge_net::Backoff;
use forge_types::{MessageRef, RecoverRwLock};
use tokio::sync::watch;

use crate::chat::AtomicConnectionState;

pub struct AutoReconnectSwitch {
    enabled: watch::Sender<bool>,
}

impl AutoReconnectSwitch {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled: watch::Sender::new(enabled),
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
        }
    }
}

#[derive(Clone)]
pub struct AutoReconnectWatch {
    enabled: watch::Receiver<bool>,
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
                    if !park_until_auto_reconnect(session, &mut auto_reconnect).await {
                        return;
                    }
                    backoff.reset();
                }
            }
        }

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
    use std::sync::Arc;

    use forge_events::ConnectionState;
    use forge_types::MessageCode;

    use super::*;

    const LOST: MessageCode = MessageCode::from_static("test", "connection-lost");
    const REFUSED: MessageCode = MessageCode::from_static("test", "connection-refused");
    const BEYOND_ANY_GUARD: Duration = Duration::from_secs(100 * 24 * 3600);
    const HANG_GUARD: Duration = Duration::from_secs(30);

    #[derive(Default)]
    struct SessionLog {
        attempts: Vec<bool>,
        retries_scheduled: usize,
        stopped_while_retrying: bool,
        turned_off: usize,
    }

    struct ScriptedSession {
        ends: VecDeque<SessionEnd>,
        log: Arc<watch::Sender<SessionLog>>,
        stop: watch::Receiver<bool>,
    }

    impl ScriptedSession {
        fn new(
            ends: impl IntoIterator<Item = SessionEnd>,
        ) -> (Self, Arc<watch::Sender<SessionLog>>, watch::Sender<bool>) {
            let log = Arc::new(watch::Sender::new(SessionLog::default()));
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
            self.log.send_modify(|log| log.retries_scheduled += 1);
        }

        fn stopped_while_retrying(&self) {
            self.log
                .send_modify(|log| log.stopped_while_retrying = true);
        }

        fn auto_reconnect_turned_off(&self) {
            self.log.send_modify(|log| log.turned_off += 1);
        }

        fn attempt(&mut self, reconnecting: bool) -> impl Future<Output = SessionEnd> + Send {
            self.log.send_modify(|log| log.attempts.push(reconnecting));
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

    async fn logged(log: &watch::Sender<SessionLog>, reached: impl FnMut(&SessionLog) -> bool) {
        within_guard(log.subscribe().wait_for(reached))
            .await
            .expect("the session log closed");
    }

    async fn parked(log: &watch::Sender<SessionLog>) {
        logged(log, |log| log.turned_off > 0).await;
    }

    async fn backing_off(log: &watch::Sender<SessionLog>) {
        logged(log, |log| log.retries_scheduled > 0).await;
    }

    mod run_reconnect_loop {
        use super::*;

        #[tokio::test]
        async fn failed_attempt_with_auto_reconnect_off_parks_without_retrying() {
            let switch = AutoReconnectSwitch::new(false);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);

            parked(&log).await;
            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.borrow().attempts, [false]);
        }

        #[tokio::test]
        async fn turning_auto_reconnect_off_while_backing_off_parks_without_waiting_out_pause() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);
            backing_off(&log).await;

            switch.set(false);
            parked(&log).await;
            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.borrow().attempts, [false]);
        }

        #[tokio::test]
        async fn turning_auto_reconnect_back_on_redials_parked_loop_without_pause() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, _stop) =
                ScriptedSession::new([SessionEnd::AttemptFailed, SessionEnd::Stopped]);
            let running = spawn_loop(session, &switch);
            backing_off(&log).await;
            switch.set(false);
            parked(&log).await;

            switch.set(true);
            within_guard(running).await.unwrap();

            assert_eq!(log.borrow().attempts, [false, true]);
        }

        #[tokio::test]
        async fn stop_while_backing_off_reports_stopped_while_retrying() {
            let switch = AutoReconnectSwitch::new(true);
            let (session, log, stop) = ScriptedSession::new([SessionEnd::AttemptFailed]);
            let running = spawn_loop(session, &switch);
            backing_off(&log).await;

            stop.send_replace(true);
            within_guard(running).await.unwrap();

            assert!(log.borrow().stopped_while_retrying);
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

    mod switch {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::turned_on(false, true)]
        #[case::turned_off(true, false)]
        fn reports_state_last_set(#[case] initial: bool, #[case] set: bool) {
            let switch = AutoReconnectSwitch::new(initial);

            switch.set(set);

            assert_eq!(switch.is_enabled(), set);
        }

        #[test]
        fn watch_sees_switch_turned_off() {
            let switch = AutoReconnectSwitch::new(true);
            let mut watch = switch.watch();

            switch.set(false);

            assert!(!watch.is_enabled());
        }
    }
}
