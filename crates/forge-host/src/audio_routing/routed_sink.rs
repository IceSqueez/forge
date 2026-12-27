use forge_types::RecoverRwLock;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use forge_audio::{AudioError, AudioSink, ControlledPlayback};
use forge_speech_types::PcmBuffer;

pub(crate) struct RoutedSink {
    current: RwLock<Arc<dyn AudioSink>>,
}

impl RoutedSink {
    pub(crate) fn new(initial: Arc<dyn AudioSink>) -> Self {
        Self {
            current: RwLock::new(initial),
        }
    }

    pub(crate) fn install(&self, sink: Arc<dyn AudioSink>) {
        *self.current.write_recover() = sink;
    }

    fn current(&self) -> Arc<dyn AudioSink> {
        Arc::clone(&self.current.read_recover())
    }
}

#[async_trait]
impl AudioSink for RoutedSink {
    async fn start(&self, buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        self.current().start(buffer).await
    }
}

#[cfg(test)]
mod tests {
    use std::panic::AssertUnwindSafe;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

    use forge_audio::PlaybackControl;

    use super::*;
    use crate::test_support::{RecordingSink, tone};

    struct GatedSink {
        started: UnboundedSender<()>,
        release: Notify,
        plays: AtomicUsize,
    }

    impl GatedSink {
        fn new(started: UnboundedSender<()>) -> Self {
            Self {
                started,
                release: Notify::new(),
                plays: AtomicUsize::new(0),
            }
        }

        fn plays(&self) -> usize {
            self.plays.load(Ordering::SeqCst)
        }

        fn release(&self) {
            self.release.notify_one();
        }
    }

    #[async_trait]
    impl AudioSink for GatedSink {
        async fn start(&self, _: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
            self.plays.fetch_add(1, Ordering::SeqCst);
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = self.started.send(());
            self.release.notified().await;
            Ok(ControlledPlayback::new(
                PlaybackControl::new(),
                std::future::ready(Ok(())),
            ))
        }
    }

    struct PanicsWhenDropped;

    #[async_trait]
    impl AudioSink for PanicsWhenDropped {
        async fn start(&self, _: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
            Ok(ControlledPlayback::new(
                PlaybackControl::new(),
                std::future::ready(Ok(())),
            ))
        }
    }

    impl Drop for PanicsWhenDropped {
        fn drop(&mut self) {
            panic!("the replaced sink refuses to go quietly");
        }
    }

    #[tokio::test]
    async fn install_keeps_in_flight_playback_on_earlier_sink() {
        let (started, mut starts) = unbounded_channel();
        let playing_sink = Arc::new(GatedSink::new(started));
        let installed = RecordingSink::new();
        let routed = Arc::new(RoutedSink::new(
            Arc::clone(&playing_sink) as Arc<dyn AudioSink>
        ));

        let in_flight = tokio::spawn({
            let routed = Arc::clone(&routed);
            async move { routed.play(tone()).await }
        });
        starts.recv().await.expect("the first sink began playing");

        routed.install(Arc::clone(&installed) as Arc<dyn AudioSink>);
        playing_sink.release();
        in_flight
            .await
            .expect("the playback task joins")
            .expect("the playback finishes");

        assert_eq!(playing_sink.plays(), 1);
        assert_eq!(installed.calls(), 0);
    }

    #[tokio::test]
    async fn play_reaches_installed_sink() {
        let replaced = RecordingSink::new();
        let installed = RecordingSink::new();
        let routed = RoutedSink::new(Arc::clone(&replaced) as Arc<dyn AudioSink>);

        routed.install(Arc::clone(&installed) as Arc<dyn AudioSink>);
        routed.play(tone()).await.expect("play reaches a sink");

        assert_eq!((installed.calls(), replaced.calls()), (1, 0));
    }

    #[tokio::test]
    async fn start_reaches_installed_sink() {
        let replaced = RecordingSink::new();
        let installed = RecordingSink::new();
        let routed = RoutedSink::new(Arc::clone(&replaced) as Arc<dyn AudioSink>);

        routed.install(Arc::clone(&installed) as Arc<dyn AudioSink>);
        routed.start(tone()).await.expect("start reaches a sink");

        assert_eq!((installed.calls(), replaced.calls()), (1, 0));
    }

    #[tokio::test]
    async fn plays_after_lock_poisoned() {
        let routed = RoutedSink::new(Arc::new(PanicsWhenDropped) as Arc<dyn AudioSink>);
        let installed = RecordingSink::new();

        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let unwound = std::panic::catch_unwind(AssertUnwindSafe(|| {
            routed.install(Arc::clone(&installed) as Arc<dyn AudioSink>);
        }));
        std::panic::set_hook(quiet);

        assert!(
            unwound.is_err(),
            "the replaced sink did not poison the lock"
        );
        routed
            .play(tone())
            .await
            .expect("playback survives the poisoned lock");
        assert_eq!(installed.calls(), 1);
    }
}
