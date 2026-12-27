use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::thread::Thread;

use tokio::sync::Notify;

use crate::error::AudioError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ControlSnapshot {
    pub(crate) stopped: bool,
    pub(crate) paused: bool,
    pub(crate) finished: bool,
}

#[derive(Default)]
pub struct PlaybackControl {
    stop: AtomicBool,
    pause: AtomicBool,
    finish: AtomicBool,
    changed: Notify,
    worker: OnceLock<Thread>,
}

impl PlaybackControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn attach_worker(&self, worker: Thread) {
        self.worker.get_or_init(|| worker);
    }

    pub(crate) fn wake_worker(&self) {
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }

    fn announce(&self) {
        self.changed.notify_waiters();
        self.wake_worker();
    }

    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.announce();
    }

    pub(crate) fn pause(&self) {
        self.pause.store(true, Ordering::Release);
        self.announce();
    }

    pub(crate) fn resume(&self) {
        self.pause.store(false, Ordering::Release);
        self.announce();
    }

    pub(crate) fn finish(&self) {
        self.finish.store(true, Ordering::Release);
        self.announce();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.pause.load(Ordering::Acquire)
    }

    pub(crate) fn snapshot(&self) -> ControlSnapshot {
        ControlSnapshot {
            stopped: self.is_stopped(),
            paused: self.is_paused(),
            finished: self.finish.load(Ordering::Acquire),
        }
    }

    pub(crate) async fn changed_from(&self, seen: ControlSnapshot) -> ControlSnapshot {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let now = self.snapshot();
            if now != seen {
                return now;
            }
            notified.await;
        }
    }
}

#[derive(Clone)]
pub struct PlaybackHandle {
    controls: Arc<[Arc<PlaybackControl>]>,
}

impl PlaybackHandle {
    pub(crate) fn from_control(control: Arc<PlaybackControl>) -> Self {
        Self {
            controls: Arc::from([control]),
        }
    }

    pub(crate) fn merge(handles: impl IntoIterator<Item = PlaybackHandle>) -> Self {
        let controls: Vec<_> = handles
            .into_iter()
            .flat_map(|h| h.controls.iter().cloned().collect::<Vec<_>>())
            .collect();
        Self {
            controls: Arc::from(controls),
        }
    }

    pub fn stop(&self) {
        for control in self.controls.iter() {
            control.stop();
        }
    }

    pub(crate) fn pause(&self) {
        for control in self.controls.iter() {
            control.pause();
        }
    }

    pub(crate) fn resume(&self) {
        for control in self.controls.iter() {
            control.resume();
        }
    }
}

type PlaybackCompletion = Pin<Box<dyn Future<Output = Result<(), AudioError>> + Send>>;

pub struct ControlledPlayback {
    playback: PlaybackHandle,
    completion: PlaybackCompletion,
    settled: bool,
}

impl ControlledPlayback {
    pub fn new(
        control: Arc<PlaybackControl>,
        completion: impl Future<Output = Result<(), AudioError>> + Send + 'static,
    ) -> Self {
        Self::merged(PlaybackHandle::from_control(control), completion)
    }

    pub(crate) fn from_task(
        control: Arc<PlaybackControl>,
        task: tokio::task::JoinHandle<Result<(), AudioError>>,
    ) -> Self {
        Self::new(control, async move {
            task.await
                .map_err(|e| AudioError::JoinFailed(e.to_string()))?
        })
    }

    pub(crate) fn merged(
        playback: PlaybackHandle,
        completion: impl Future<Output = Result<(), AudioError>> + Send + 'static,
    ) -> Self {
        Self {
            playback,
            completion: Box::pin(completion),
            settled: false,
        }
    }

    pub fn handle(&self) -> PlaybackHandle {
        self.playback.clone()
    }

    pub fn stop(&self) {
        self.playback.stop();
    }

    pub fn pause(&self) {
        self.playback.pause();
    }

    pub fn resume(&self) {
        self.playback.resume();
    }
}

impl Future for ControlledPlayback {
    type Output = Result<(), AudioError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let outcome = this.completion.as_mut().poll(cx);
        this.settled = outcome.is_ready();
        outcome
    }
}

impl Drop for ControlledPlayback {
    fn drop(&mut self) {
        if !self.settled {
            self.playback.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::poll;
    use rstest::rstest;

    use super::*;

    const DEVICE_REFUSAL: &str = "no output device accepted the stream";

    mod from_task {
        use super::*;

        #[tokio::test]
        async fn succeeds_when_device_task_played_clip() {
            let played = ControlledPlayback::from_task(
                PlaybackControl::new(),
                tokio::spawn(async { Ok::<(), AudioError>(()) }),
            );

            assert!(played.await.is_ok());
        }

        #[tokio::test]
        async fn carries_device_task_error() {
            let refused = ControlledPlayback::from_task(
                PlaybackControl::new(),
                tokio::spawn(async { Err(AudioError::Host(DEVICE_REFUSAL.to_owned())) }),
            );

            let outcome = refused.await;

            assert!(
                matches!(&outcome, Err(AudioError::Host(reason)) if reason == DEVICE_REFUSAL),
                "got {outcome:?}"
            );
        }

        #[tokio::test]
        async fn reports_join_failure_when_device_task_died() {
            let task = tokio::spawn(std::future::pending::<Result<(), AudioError>>());
            task.abort();

            let outcome = ControlledPlayback::from_task(PlaybackControl::new(), task).await;

            assert!(
                matches!(&outcome, Err(AudioError::JoinFailed(_))),
                "got {outcome:?}"
            );
        }
    }

    fn playback_ending(
        verdict: Option<Result<(), AudioError>>,
    ) -> (Arc<PlaybackControl>, ControlledPlayback) {
        let control = PlaybackControl::new();
        let playback = ControlledPlayback::new(Arc::clone(&control), async move {
            match verdict {
                Some(verdict) => verdict,
                None => std::future::pending().await,
            }
        });
        (control, playback)
    }

    mod drop_playback {
        use super::*;

        #[rstest]
        #[case::never_awaited_still_playing(None, false)]
        #[case::awaited_still_playing(None, true)]
        #[case::never_awaited_though_it_would_finish(Some(Ok(())), false)]
        #[tokio::test]
        async fn stops_unsettled_playback(
            #[case] verdict: Option<Result<(), AudioError>>,
            #[case] polled: bool,
        ) {
            let (control, mut playback) = playback_ending(verdict);
            if polled {
                assert!(poll!(&mut playback).is_pending());
            }

            drop(playback);

            assert!(control.is_stopped());
        }

        #[rstest]
        #[case::played(Ok(()))]
        #[case::failed(Err(AudioError::Host(DEVICE_REFUSAL.to_owned())))]
        #[tokio::test]
        async fn leaves_settled_playback_alone(#[case] verdict: Result<(), AudioError>) {
            let (control, mut playback) = playback_ending(Some(verdict));
            assert!(poll!(&mut playback).is_ready());

            drop(playback);

            assert!(!control.is_stopped());
        }
    }
}
