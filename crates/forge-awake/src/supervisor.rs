use tokio::sync::{mpsc, watch};

use crate::backend::AwakeBackend;
use crate::{Aspect, AspectState, AwakeStatus};

pub(crate) enum Command {
    SetEnabled(bool),
    Release,
}

pub(crate) struct SupervisorChannels {
    pub(crate) status: watch::Sender<AwakeStatus>,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    pub(crate) disruptions: mpsc::UnboundedReceiver<Aspect>,
}

pub(crate) struct Supervisor {
    backend: Box<dyn AwakeBackend>,
    enabled: bool,
    status: watch::Sender<AwakeStatus>,
    commands: mpsc::UnboundedReceiver<Command>,
    disruptions: mpsc::UnboundedReceiver<Aspect>,
}

impl Supervisor {
    pub(crate) fn new(
        backend: Box<dyn AwakeBackend>,
        enabled: bool,
        channels: SupervisorChannels,
    ) -> Self {
        Self {
            backend,
            enabled,
            status: channels.status,
            commands: channels.commands,
            disruptions: channels.disruptions,
        }
    }

    pub(crate) async fn run(mut self) {
        if self.enabled {
            self.acquire_all().await;
        }
        loop {
            tokio::select! {
                command = self.commands.recv() => match command {
                    Some(Command::SetEnabled(enabled)) => self.apply_enabled(enabled).await,
                    Some(Command::Release) | None => {
                        self.release_all().await;
                        tracing::info!("stay awake: holds released");
                        return;
                    }
                },
                Some(aspect) = self.disruptions.recv() => self.reacquire(aspect).await,
            }
        }
    }

    async fn apply_enabled(&mut self, enabled: bool) {
        if enabled == self.enabled {
            return;
        }
        self.enabled = enabled;
        self.status.send_modify(|status| status.enabled = enabled);
        if enabled {
            tracing::info!("stay awake: turned on");
            for aspect in Aspect::ALL {
                self.record(aspect, AspectState::Pending);
            }
            self.acquire_all().await;
        } else {
            tracing::info!("stay awake: turned off");
            self.release_all().await;
        }
    }

    async fn acquire_all(&mut self) {
        for aspect in Aspect::ALL {
            self.acquire(aspect).await;
        }
    }

    async fn release_all(&mut self) {
        for aspect in Aspect::ALL {
            if self.backend.is_held(aspect) {
                self.backend.release(aspect).await;
            }
            self.record(aspect, AspectState::Off);
        }
    }

    async fn reacquire(&mut self, aspect: Aspect) {
        if !self.enabled {
            return;
        }
        self.acquire(aspect).await;
    }

    async fn acquire(&mut self, aspect: Aspect) {
        if self.backend.is_held(aspect) {
            self.backend.release(aspect).await;
        }
        let state = match self.backend.acquire(aspect).await {
            Ok(()) => AspectState::Held,
            Err(e) => AspectState::Unavailable {
                reason: e.message(),
            },
        };
        self.record(aspect, state);
    }

    fn record(&mut self, aspect: Aspect, state: AspectState) {
        let previous = self.status.borrow().aspect(aspect).clone();
        if previous == state {
            return;
        }
        match &state {
            AspectState::Held => tracing::info!(?aspect, "stay awake: hold acquired"),
            AspectState::Unavailable { reason } => {
                tracing::warn!(?aspect, code = %reason.code(), "stay awake: hold unavailable")
            }
            AspectState::Off | AspectState::Pending => {}
        }
        self.status.send_modify(|status| status.set(aspect, state));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rstest::rstest;
    use tokio::sync::watch;

    use super::Command;
    use crate::fake_backend::{Call, FakeBackend, spawn_supervisor, supervisor};
    use crate::{Aspect, AspectState, AwakeError, AwakeService, AwakeStatus};

    const WAIT: Duration = Duration::from_secs(30);

    async fn wait_until(
        status: &mut watch::Receiver<AwakeStatus>,
        done: impl FnMut(&AwakeStatus) -> bool,
    ) {
        tokio::time::timeout(WAIT, status.wait_for(done))
            .await
            .unwrap()
            .unwrap();
    }

    fn missing_screen_saver() -> AwakeError {
        AwakeError::ServiceMissing {
            service: AwakeService::ScreenSaver,
        }
    }

    fn holds_nothing(backend: &FakeBackend) -> bool {
        !backend.holds(Aspect::Display) && !backend.holds(Aspect::System)
    }

    mod start {
        use super::*;

        #[tokio::test]
        async fn holds_both_aspects_when_enabled() {
            let backend = FakeBackend::default();
            let (mut harness, _task) = spawn_supervisor(&backend, true);

            wait_until(&mut harness.status, AwakeStatus::fully_held).await;

            assert!(backend.holds(Aspect::Display) && backend.holds(Aspect::System));
        }

        #[tokio::test]
        async fn takes_no_hold_when_disabled() {
            let backend = FakeBackend::default();
            let (harness, task) = spawn_supervisor(&backend, false);

            harness.commands.send(Command::Release).unwrap();
            tokio::time::timeout(WAIT, task).await.unwrap().unwrap();

            assert!(
                !backend
                    .calls()
                    .iter()
                    .any(|call| matches!(call, Call::Acquire(_)))
            );
        }
    }

    mod acquire {
        use super::*;

        #[rstest]
        #[case::service_missing(missing_screen_saver())]
        #[case::unreachable(AwakeError::Unreachable {
            service: AwakeService::SessionBus,
            reason: "connection timed out".into(),
        })]
        #[case::refused(AwakeError::Refused {
            service: AwakeService::PowerManager,
            reason: "access denied".into(),
        })]
        #[case::unsupported(AwakeError::Unsupported)]
        #[tokio::test]
        async fn reports_error_as_unavailable_reason(#[case] err: AwakeError) {
            let backend = FakeBackend::default();
            backend.refuse(Aspect::Display, err.clone());
            let (mut sup, harness) = supervisor(&backend, true);

            sup.acquire_all().await;

            assert_eq!(
                *harness.status.borrow().aspect(Aspect::Display),
                AspectState::Unavailable {
                    reason: err.message()
                }
            );
        }

        #[tokio::test]
        async fn holds_system_when_display_refused() {
            let backend = FakeBackend::default();
            backend.refuse(Aspect::Display, missing_screen_saver());
            let (mut sup, harness) = supervisor(&backend, true);

            sup.acquire_all().await;

            assert_eq!(
                *harness.status.borrow().aspect(Aspect::System),
                AspectState::Held
            );
        }
    }

    mod disruption {
        use super::*;

        #[tokio::test]
        async fn acquires_display_when_provider_appears() {
            let backend = FakeBackend::default();
            backend.refuse(Aspect::Display, missing_screen_saver());
            let (mut harness, _task) = spawn_supervisor(&backend, true);
            wait_until(&mut harness.status, |s| {
                matches!(s.display, AspectState::Unavailable { .. })
            })
            .await;

            backend.grant(Aspect::Display);
            harness.disruptions.send(Aspect::Display).unwrap();

            wait_until(&mut harness.status, |s| s.display == AspectState::Held).await;

            assert!(backend.holds(Aspect::Display));
        }

        #[tokio::test]
        async fn reports_loss_when_os_refuses_new_hold() {
            let backend = FakeBackend::default();
            let (mut sup, harness) = supervisor(&backend, true);
            sup.acquire_all().await;
            backend.refuse(Aspect::Display, missing_screen_saver());

            sup.reacquire(Aspect::Display).await;

            assert!(matches!(
                harness.status.borrow().display,
                AspectState::Unavailable { .. }
            ));
        }

        #[tokio::test]
        async fn takes_no_hold_when_disabled() {
            let backend = FakeBackend::default();
            let (mut sup, _harness) = supervisor(&backend, false);

            sup.reacquire(Aspect::Display).await;

            assert!(backend.calls().is_empty());
        }

        #[tokio::test]
        async fn skips_notify_when_outcome_unchanged() {
            let backend = FakeBackend::default();
            let (mut sup, mut harness) = supervisor(&backend, true);
            sup.acquire_all().await;
            harness.status.mark_unchanged();

            sup.reacquire(Aspect::Display).await;

            assert!(!harness.status.has_changed().unwrap());
        }
    }

    mod disable {
        use super::*;

        #[tokio::test]
        async fn reports_both_off_when_one_unavailable() {
            let backend = FakeBackend::default();
            backend.refuse(Aspect::Display, missing_screen_saver());
            let (mut sup, harness) = supervisor(&backend, true);
            sup.acquire_all().await;

            sup.apply_enabled(false).await;

            assert_eq!(*harness.status.borrow(), AwakeStatus::initial(false));
        }
    }

    mod enable {
        use super::*;

        #[tokio::test]
        async fn skips_reacquire_when_already_enabled() {
            let backend = FakeBackend::default();
            let (mut sup, _harness) = supervisor(&backend, true);
            sup.acquire_all().await;

            sup.apply_enabled(true).await;

            assert_eq!(backend.acquire_count(Aspect::Display), 1);
        }
    }

    mod release_command {
        use super::*;

        #[tokio::test]
        async fn releases_every_hold() {
            let backend = FakeBackend::default();
            let (mut harness, task) = spawn_supervisor(&backend, true);
            wait_until(&mut harness.status, AwakeStatus::fully_held).await;

            harness.commands.send(Command::Release).unwrap();
            tokio::time::timeout(WAIT, task).await.unwrap().unwrap();

            assert!(holds_nothing(&backend));
        }
    }

    mod dropped_handles {
        use super::*;

        #[tokio::test]
        async fn release_every_hold() {
            let backend = FakeBackend::default();
            let (mut harness, task) = spawn_supervisor(&backend, true);
            wait_until(&mut harness.status, AwakeStatus::fully_held).await;

            drop(harness.commands);
            tokio::time::timeout(WAIT, task).await.unwrap().unwrap();

            assert!(holds_nothing(&backend));
        }
    }
}
