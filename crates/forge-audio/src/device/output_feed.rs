use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use cpal::{FromSample, Sample};

use crate::device::samples::write_frames;
use crate::sink::playback::PlaybackControl;

pub(crate) struct OutputWatch {
    pub(crate) control: Arc<PlaybackControl>,
    pub(crate) failure: OnceLock<String>,
    drained: AtomicBool,
    hiccups: AtomicU64,
}

impl OutputWatch {
    pub(crate) fn new(control: Arc<PlaybackControl>) -> Arc<Self> {
        Arc::new(Self {
            control,
            failure: OnceLock::new(),
            drained: AtomicBool::new(false),
            hiccups: AtomicU64::new(0),
        })
    }

    pub(crate) fn fail(&self, reason: String) {
        if self.failure.set(reason).is_ok() {
            self.control.wake_worker();
        }
    }

    pub(crate) fn note_hiccup(&self) {
        self.hiccups.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn hiccups(&self) -> u64 {
        self.hiccups.load(Ordering::Relaxed)
    }

    fn mark_drained(&self) {
        if !self.drained.swap(true, Ordering::AcqRel) {
            self.control.wake_worker();
        }
    }

    pub(crate) fn is_drained(&self) -> bool {
        self.drained.load(Ordering::Acquire)
    }
}

pub(crate) struct PlaybackFeed {
    pub(crate) samples: Vec<i16>,
    pub(crate) cursor: usize,
    pub(crate) channels: usize,
    pub(crate) tail_left: usize,
    pub(crate) watch: Arc<OutputWatch>,
}

impl PlaybackFeed {
    pub(crate) fn fill<T: Sample + FromSample<i16>>(&mut self, data: &mut [T]) {
        if self.watch.control.is_stopped() || self.watch.control.is_paused() {
            data.fill(T::EQUILIBRIUM);
            return;
        }
        let queued = self.samples.len() - self.cursor;
        let available = data.len().min(queued);
        let whole_frames = available - available % self.channels;
        let block = &self.samples[self.cursor..self.cursor + whole_frames];
        write_frames(block, data);
        self.cursor += whole_frames;
        if self.samples.len() - self.cursor < self.channels {
            self.tail_left = self.tail_left.saturating_sub(data.len() - whole_frames);
            if self.tail_left == 0 {
                self.watch.mark_drained();
            }
        }
    }
}

pub(crate) fn wait_for_completion(watch: &OutputWatch, stall_limit: Duration) {
    let control = &watch.control;
    let mut active = Duration::ZERO;
    loop {
        if control.is_stopped() || watch.failure.get().is_some() || watch.is_drained() {
            return;
        }
        if control.is_paused() {
            std::thread::park();
            continue;
        }
        let left = stall_limit.saturating_sub(active);
        if left.is_zero() {
            return;
        }
        let parked_at = Instant::now();
        std::thread::park_timeout(left);
        if !control.is_paused() {
            active += parked_at.elapsed();
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const LONG_STALL: Duration = Duration::from_secs(600);
    const WAIT_HANG_GUARD: Duration = Duration::from_secs(60);

    const TAIL_SAMPLES: usize = 8;

    fn feed_with(samples: &[i16], stopped: bool, paused: bool) -> PlaybackFeed {
        let control = PlaybackControl::new();
        if stopped {
            control.stop();
        }
        if paused {
            control.pause();
        }
        PlaybackFeed {
            samples: samples.to_vec(),
            cursor: 0,
            channels: 1,
            tail_left: TAIL_SAMPLES,
            watch: OutputWatch::new(control),
        }
    }

    fn stereo_feed_with(samples: &[i16]) -> PlaybackFeed {
        let mut feed = feed_with(samples, false, false);
        feed.channels = 2;
        feed
    }

    mod fill {
        use super::*;

        #[test]
        fn takes_only_whole_frames() {
            let mut feed = stereo_feed_with(&[1, 2, 3, 4]);
            let mut block = [9_i16; 3];

            feed.fill(&mut block);

            assert_eq!(block, [1, 2, 0]);
        }

        #[test]
        fn next_block_resumes_after_taken_frames() {
            let mut feed = stereo_feed_with(&[1, 2, 3, 4]);
            let mut block = [9_i16; 3];
            feed.fill(&mut block);

            feed.fill(&mut block);

            assert_eq!(block, [3, 4, 0]);
        }

        #[test]
        fn drops_trailing_partial_frame() {
            let mut feed = stereo_feed_with(&[1, 2, 3]);
            feed.tail_left = 2;
            let mut block = [9_i16; 4];

            feed.fill(&mut block);

            assert_eq!(block, [1, 2, 0, 0]);
        }

        #[test]
        fn drains_despite_trailing_partial_frame() {
            let mut feed = stereo_feed_with(&[1, 2, 3]);
            feed.tail_left = 2;
            let mut block = [9_i16; 4];

            feed.fill(&mut block);

            assert!(feed.watch.is_drained());
        }

        #[rstest]
        #[case::stopped(true, false)]
        #[case::paused(false, true)]
        #[case::stopped_and_paused(true, true)]
        fn writes_silence_without_draining_queue_when_halted(
            #[case] stopped: bool,
            #[case] paused: bool,
        ) {
            let mut feed = feed_with(&[i16::MAX, i16::MAX, i16::MAX], stopped, paused);
            let mut out = vec![u16::MAX; 8];

            feed.fill(&mut out);

            let all_silent = out.iter().all(|slot| *slot == 32_768);
            assert_eq!((all_silent, feed.cursor), (true, 0));
        }
    }

    fn idle_watch() -> Arc<OutputWatch> {
        OutputWatch::new(PlaybackControl::new())
    }

    #[test]
    fn first_failure_is_reported() {
        let watch = idle_watch();

        watch.fail("device unplugged".to_owned());
        watch.fail("stream invalidated".to_owned());

        assert_eq!(
            watch.failure.get().map(String::as_str),
            Some("device unplugged")
        );
    }

    mod playback_wait {
        use super::*;

        fn assert_wait_returns(watch: &Arc<OutputWatch>) {
            let (returned_tx, returned_rx) = std::sync::mpsc::channel();
            let waited_on = Arc::clone(watch);
            std::thread::spawn(move || {
                wait_for_completion(&waited_on, LONG_STALL);
                returned_tx.send(()).unwrap();
            });

            assert!(
                returned_rx.recv_timeout(WAIT_HANG_GUARD).is_ok(),
                "the wait sat out its stall limit instead of ending at once"
            );
        }

        #[test]
        fn ends_as_soon_as_stream_reports_failure() {
            let watch = idle_watch();
            watch.fail("device unplugged".to_owned());

            assert_wait_returns(&watch);
        }

        #[test]
        fn ends_once_feed_rendered_its_silent_tail() {
            let watch = idle_watch();
            let mut feed = PlaybackFeed {
                samples: vec![1; 4],
                cursor: 0,
                channels: 1,
                tail_left: TAIL_SAMPLES,
                watch: Arc::clone(&watch),
            };
            let mut block = [0_i16; 4];
            for _ in 0..3 {
                feed.fill(&mut block);
            }

            assert_wait_returns(&watch);
        }

        #[test]
        fn feed_is_not_drained_before_whole_silent_tail_renders() {
            let watch = idle_watch();
            let mut feed = PlaybackFeed {
                samples: vec![1; 4],
                cursor: 0,
                channels: 1,
                tail_left: TAIL_SAMPLES,
                watch: Arc::clone(&watch),
            };
            let mut block = [0_i16; 4];

            feed.fill(&mut block);
            feed.fill(&mut block);

            assert!(!watch.is_drained());
        }

        #[test]
        fn gives_up_on_stream_that_never_asks_for_audio() {
            let watch = idle_watch();

            wait_for_completion(&watch, Duration::ZERO);

            assert!(!watch.is_drained());
        }

        #[test]
        fn ends_when_stop_is_requested_with_audio_still_queued() {
            let watch = idle_watch();
            watch.control.stop();

            assert_wait_returns(&watch);
        }
    }
}
