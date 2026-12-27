use std::fmt;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::backend::{AwakeBackend, DisruptionSender, LazyBackend, open_platform_backend};
use crate::supervisor::{Command, Supervisor, SupervisorChannels};
use crate::{AwakeError, AwakeStatus};

#[derive(Debug)]
pub struct StayAwakeConfig {
    pub enabled: bool,
    pub reason: String,
}

#[derive(Clone)]
pub struct StayAwake {
    commands: mpsc::UnboundedSender<Command>,
    status: watch::Receiver<AwakeStatus>,
}

impl StayAwake {
    pub fn spawn(config: StayAwakeConfig) -> Self {
        let StayAwakeConfig { enabled, reason } = config;
        let (handle, _supervisor) = Self::start(enabled, move |disruptions| {
            Box::new(LazyBackend::new(move || {
                open_platform_backend(reason, disruptions)
            }))
        });
        handle
    }

    pub(crate) fn start(
        enabled: bool,
        backend: impl FnOnce(DisruptionSender) -> Box<dyn AwakeBackend> + Send + 'static,
    ) -> (Self, JoinHandle<()>) {
        let (status_tx, status_rx) = watch::channel(AwakeStatus::initial(enabled));
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let supervisor = tokio::spawn(async move {
            let (disruption_tx, disruption_rx) = mpsc::unbounded_channel();
            Supervisor::new(
                backend(disruption_tx),
                enabled,
                SupervisorChannels {
                    status: status_tx,
                    commands: command_rx,
                    disruptions: disruption_rx,
                },
            )
            .run()
            .await;
        });
        let handle = Self {
            commands: command_tx,
            status: status_rx,
        };
        (handle, supervisor)
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), AwakeError> {
        self.commands
            .send(Command::SetEnabled(enabled))
            .map_err(|_| AwakeError::Stopped)
    }

    pub fn watch(&self) -> StatusWatch {
        StatusWatch(self.status.clone())
    }

    pub fn release(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the worker may already have exited"
        )]
        let _ = self.commands.send(Command::Release);
    }
}

impl fmt::Debug for StayAwake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StayAwake")
            .field("status", &*self.status.borrow())
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct StatusWatch(watch::Receiver<AwakeStatus>);

impl StatusWatch {
    pub fn current(&self) -> AwakeStatus {
        self.0.borrow().clone()
    }

    pub async fn changed(&mut self) -> Result<AwakeStatus, AwakeError> {
        self.0.changed().await.map_err(|_| AwakeError::Stopped)?;
        Ok(self.0.borrow_and_update().clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::task::JoinHandle;

    use super::{StatusWatch, StayAwake};
    use crate::fake_backend::{Call, FakeBackend};
    use crate::{Aspect, AwakeError, AwakeStatus};

    const WAIT: Duration = Duration::from_secs(30);

    fn stay_awake(backend: &FakeBackend, enabled: bool) -> (StayAwake, JoinHandle<()>) {
        let fake = backend.clone();
        StayAwake::start(enabled, move |_disruptions| Box::new(fake))
    }

    async fn wait_until(watch: &mut StatusWatch, mut done: impl FnMut(&AwakeStatus) -> bool) {
        tokio::time::timeout(WAIT, async {
            while !done(&watch.current()) {
                watch.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }

    async fn stopped(handle: &StayAwake, task: JoinHandle<()>) {
        handle.release();
        tokio::time::timeout(WAIT, task).await.unwrap().unwrap();
    }

    mod set_enabled {
        use super::*;

        #[tokio::test]
        async fn releases_running_holds_when_disabled() {
            let backend = FakeBackend::default();
            let (handle, _task) = stay_awake(&backend, true);
            let mut watch = handle.watch();
            wait_until(&mut watch, AwakeStatus::fully_held).await;

            handle.set_enabled(false).unwrap();
            wait_until(&mut watch, |s| *s == AwakeStatus::initial(false)).await;

            assert!(!backend.holds(Aspect::Display) && !backend.holds(Aspect::System));
        }

        #[tokio::test]
        async fn acquires_holds_without_restart_when_enabled() {
            let backend = FakeBackend::default();
            let (handle, _task) = stay_awake(&backend, false);
            let mut watch = handle.watch();

            handle.set_enabled(true).unwrap();
            wait_until(&mut watch, AwakeStatus::fully_held).await;

            assert!(backend.holds(Aspect::Display) && backend.holds(Aspect::System));
        }

        #[tokio::test]
        async fn applies_rapid_calls_in_order() {
            let backend = FakeBackend::default();
            let (handle, task) = stay_awake(&backend, true);

            for enabled in [false, true, false] {
                handle.set_enabled(enabled).unwrap();
            }
            stopped(&handle, task).await;

            assert_eq!(
                backend.calls(),
                vec![
                    Call::Acquire(Aspect::Display),
                    Call::Acquire(Aspect::System),
                    Call::Release(Aspect::Display),
                    Call::Release(Aspect::System),
                    Call::Acquire(Aspect::Display),
                    Call::Acquire(Aspect::System),
                    Call::Release(Aspect::Display),
                    Call::Release(Aspect::System),
                ]
            );
        }

        #[tokio::test]
        async fn reports_stopped_after_service_stopped() {
            let backend = FakeBackend::default();
            let (handle, task) = stay_awake(&backend, true);
            stopped(&handle, task).await;

            assert_eq!(handle.set_enabled(false), Err(AwakeError::Stopped));
        }
    }

    mod release {
        use super::*;

        #[tokio::test]
        async fn releases_each_hold_once_when_repeated() {
            let backend = FakeBackend::default();
            let (handle, task) = stay_awake(&backend, true);
            wait_until(&mut handle.watch(), AwakeStatus::fully_held).await;

            handle.release();
            handle.release();
            tokio::time::timeout(WAIT, task).await.unwrap().unwrap();
            handle.release();

            let releases: Vec<Call> = backend
                .calls()
                .into_iter()
                .filter(|call| matches!(call, Call::Release(_)))
                .collect();
            assert_eq!(
                releases,
                vec![
                    Call::Release(Aspect::Display),
                    Call::Release(Aspect::System)
                ]
            );
        }
    }

    mod status_watch {
        use super::*;

        #[tokio::test]
        async fn reports_stopped_when_service_ends() {
            let backend = FakeBackend::default();
            let (handle, task) = stay_awake(&backend, true);
            let mut watch = handle.watch();

            stopped(&handle, task).await;
            let mut outcome = watch.changed().await;
            while outcome.is_ok() {
                outcome = watch.changed().await;
            }

            assert_eq!(outcome, Err(AwakeError::Stopped));
        }
    }
}
