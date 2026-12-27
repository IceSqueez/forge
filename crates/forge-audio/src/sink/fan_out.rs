use std::sync::Arc;

use async_trait::async_trait;

use crate::error::AudioError;
use crate::sink::AudioSink;
use crate::sink::playback::{ControlledPlayback, PlaybackHandle};
use forge_speech_types::PcmBuffer;

const ROUTE_REASON_SEPARATOR: &str = "; ";

pub struct FanOutSink {
    sinks: Vec<Arc<dyn AudioSink>>,
}

impl FanOutSink {
    pub fn new(sinks: Vec<Arc<dyn AudioSink>>) -> Self {
        Self { sinks }
    }
}

#[async_trait]
impl AudioSink for FanOutSink {
    async fn start(&self, buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        let futures: Vec<_> = self
            .sinks
            .iter()
            .map(|sink| {
                let sink = Arc::clone(sink);
                let buf = buffer.clone();
                async move { sink.start(buf).await }
            })
            .collect();

        let starts = futures::future::join_all(futures).await;
        let routes: Vec<RouteStart> = starts
            .into_iter()
            .map(|result| match result {
                Ok(playback) => RouteStart::Started(playback),
                Err(e) => RouteStart::Refused(e),
            })
            .collect();

        if !routes.iter().any(RouteStart::is_started) {
            return Err(route_failure(
                routes
                    .into_iter()
                    .filter_map(RouteStart::into_refusal)
                    .collect(),
            ));
        }
        warn_failed_routes(routes.iter().filter_map(RouteStart::refusal));

        let handle = PlaybackHandle::merge(routes.iter().filter_map(RouteStart::handle));
        let completion = async move {
            let verdicts =
                futures::future::join_all(routes.into_iter().map(RouteStart::verdict)).await;

            if verdicts.iter().any(|verdict| verdict.outcome.is_ok()) {
                let settled_failures = verdicts
                    .iter()
                    .filter(|verdict| verdict.started)
                    .filter_map(|verdict| verdict.outcome.as_ref().err());
                warn_failed_routes(settled_failures);
                Ok(())
            } else {
                Err(route_failure(
                    verdicts
                        .into_iter()
                        .filter_map(|verdict| verdict.outcome.err())
                        .collect(),
                ))
            }
        };
        Ok(ControlledPlayback::merged(handle, completion))
    }
}

enum RouteStart {
    Started(ControlledPlayback),
    Refused(AudioError),
}

struct RouteVerdict {
    started: bool,
    outcome: Result<(), AudioError>,
}

impl RouteStart {
    fn is_started(&self) -> bool {
        matches!(self, Self::Started(_))
    }

    fn handle(&self) -> Option<PlaybackHandle> {
        match self {
            Self::Started(playback) => Some(playback.handle()),
            Self::Refused(_) => None,
        }
    }

    fn refusal(&self) -> Option<&AudioError> {
        match self {
            Self::Started(_) => None,
            Self::Refused(reason) => Some(reason),
        }
    }

    fn into_refusal(self) -> Option<AudioError> {
        match self {
            Self::Started(_) => None,
            Self::Refused(reason) => Some(reason),
        }
    }

    async fn verdict(self) -> RouteVerdict {
        match self {
            Self::Started(playback) => RouteVerdict {
                started: true,
                outcome: playback.await,
            },
            Self::Refused(reason) => RouteVerdict {
                started: false,
                outcome: Err(reason),
            },
        }
    }
}

fn warn_failed_routes<'a>(reasons: impl IntoIterator<Item = &'a AudioError>) {
    for reason in reasons {
        tracing::warn!(error = %reason, "audio route failed; playback continues on the surviving routes");
    }
}

fn route_failure(refusals: Vec<AudioError>) -> AudioError {
    if refusals.is_empty() {
        AudioError::NoRoute
    } else {
        let reasons: Vec<String> = refusals.iter().map(ToString::to_string).collect();
        AudioError::AllRoutesFailed(reasons.join(ROUTE_REASON_SEPARATOR))
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::sink::playback::PlaybackControl;

    use futures::poll;
    use rstest::rstest;
    use tokio::sync::oneshot;

    use super::*;

    const CLIP_RATE: u32 = 22_050;
    const CLIP_CHANNELS: u16 = 1;
    const START_REFUSAL_A: &str = "first route has no device";
    const START_REFUSAL_B: &str = "second route reached nobody";
    const VERDICT_FAILURE_A: &str = "first route never reported a verdict";
    const VERDICT_FAILURE_B: &str = "second route refused to play";
    const VERDICT_ABANDONED: &str = "the test dropped this route's verdict";

    type FinishOutcome = Result<(), String>;

    struct MockRoute {
        start_refusal: Option<String>,
        finish: Mutex<Option<oneshot::Receiver<FinishOutcome>>>,
        control: Arc<PlaybackControl>,
        completions: Arc<AtomicUsize>,
        received: Mutex<Vec<PcmBuffer>>,
    }

    #[async_trait]
    impl AudioSink for MockRoute {
        async fn start(&self, buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
            self.received.lock().unwrap().push(buffer);
            if let Some(reason) = &self.start_refusal {
                return Err(AudioError::Host(reason.clone()));
            }
            let finish = self.finish.lock().unwrap().take().unwrap();
            let completions = Arc::clone(&self.completions);
            let completion = async move {
                let outcome = finish
                    .await
                    .unwrap_or_else(|_| Err(VERDICT_ABANDONED.to_owned()));
                completions.fetch_add(1, Ordering::Relaxed);
                outcome.map_err(AudioError::Host)
            };
            Ok(ControlledPlayback::new(
                Arc::clone(&self.control),
                completion,
            ))
        }
    }

    struct Probe {
        route: Arc<MockRoute>,
        finish: Option<oneshot::Sender<FinishOutcome>>,
    }

    impl Probe {
        fn sink(&self) -> Arc<dyn AudioSink> {
            Arc::clone(&self.route) as Arc<dyn AudioSink>
        }

        fn finish(&mut self, outcome: FinishOutcome) -> bool {
            self.finish.take().unwrap().send(outcome).is_ok()
        }

        fn stopped(&self) -> bool {
            self.route.control.is_stopped()
        }

        fn paused(&self) -> bool {
            self.route.control.is_paused()
        }

        fn completions(&self) -> usize {
            self.route.completions.load(Ordering::Relaxed)
        }

        fn received(&self) -> Vec<PcmBuffer> {
            self.route.received.lock().unwrap().clone()
        }
    }

    fn route(start_refusal: Option<&str>) -> Probe {
        let (finish_tx, finish_rx) = oneshot::channel();
        Probe {
            route: Arc::new(MockRoute {
                start_refusal: start_refusal.map(str::to_owned),
                finish: Mutex::new(Some(finish_rx)),
                control: PlaybackControl::new(),
                completions: Arc::new(AtomicUsize::new(0)),
                received: Mutex::new(Vec::new()),
            }),
            finish: Some(finish_tx),
        }
    }

    fn fan(probes: &[Probe]) -> FanOutSink {
        FanOutSink::new(probes.iter().map(Probe::sink).collect())
    }

    fn clip() -> PcmBuffer {
        PcmBuffer::new(vec![7, -7, 21, -21], CLIP_RATE, CLIP_CHANNELS)
    }

    fn reported_reasons(err: &AudioError) -> &str {
        match err {
            AudioError::AllRoutesFailed(reasons) => reasons,
            _ => "",
        }
    }

    fn assert_every_reason_survives(err: &AudioError, expected: &[&str]) {
        assert!(
            matches!(err, AudioError::AllRoutesFailed(_)),
            "every route failed yet the fan-out reported {err:?}"
        );
        for reason in expected {
            assert!(
                reported_reasons(err).contains(reason),
                "{err} drops {reason:?}"
            );
        }
    }

    fn joined_reasons(reasons: &[&str]) -> String {
        reasons
            .iter()
            .map(|reason| AudioError::Host((*reason).to_owned()).to_string())
            .collect::<Vec<_>>()
            .join(ROUTE_REASON_SEPARATOR)
    }

    #[derive(Debug, Clone, Copy)]
    enum Entry {
        Play,
        Start,
    }

    #[derive(Debug, Clone, Copy)]
    enum Control {
        Stop,
        Pause,
    }

    #[rstest]
    #[case::play(Entry::Play)]
    #[case::start(Entry::Start)]
    #[tokio::test]
    async fn refuses_distinctly_without_routes(#[case] entry: Entry) {
        let empty = FanOutSink::new(Vec::new());

        let outcome = match entry {
            Entry::Play => empty.play(clip()).await,
            Entry::Start => empty.start(clip()).await.map(|_| ()),
        };

        assert!(
            matches!(&outcome, Err(AudioError::NoRoute)),
            "got {outcome:?}"
        );
    }

    mod start {
        use super::*;

        #[rstest]
        #[case::only_route_plays(vec![None])]
        #[case::second_of_two_refuses(vec![None, Some(START_REFUSAL_B)])]
        #[case::first_of_two_refuses(vec![Some(START_REFUSAL_A), None])]
        #[case::both_routes_play(vec![None, None])]
        #[tokio::test]
        async fn succeeds_while_any_route_starts(#[case] refusals: Vec<Option<&str>>) {
            let probes: Vec<Probe> = refusals.iter().map(|r| route(*r)).collect();

            let outcome = fan(&probes).start(clip()).await.map(|_| ());

            assert!(outcome.is_ok(), "got {outcome:?}");
        }

        #[rstest]
        #[case::only_route_refuses(vec![START_REFUSAL_A])]
        #[case::both_routes_refuse(vec![START_REFUSAL_A, START_REFUSAL_B])]
        #[tokio::test]
        async fn carries_every_reason_when_no_route_starts(#[case] refusals: Vec<&str>) {
            let probes: Vec<Probe> = refusals.iter().map(|r| route(Some(r))).collect();

            let outcome = fan(&probes).start(clip()).await.map(|_| ());

            assert_every_reason_survives(&outcome.unwrap_err(), &refusals);
        }

        #[rstest]
        #[case::refusing_route_first([Some(START_REFUSAL_A), None])]
        #[case::refusing_route_second([None, Some(START_REFUSAL_B)])]
        #[tokio::test]
        async fn stop_reaches_only_started_routes(#[case] refusals: [Option<&str>; 2]) {
            let probes: Vec<Probe> = refusals.iter().map(|r| route(*r)).collect();
            let playback = fan(&probes).start(clip()).await.unwrap();

            playback.stop();

            let stopped: Vec<bool> = probes.iter().map(Probe::stopped).collect();
            let started: Vec<bool> = refusals.iter().map(Option::is_none).collect();
            assert_eq!(stopped, started);
        }

        #[tokio::test]
        async fn every_route_receives_clip_untouched() {
            let probes = [route(None), route(None)];

            fan(&probes).start(clip()).await.unwrap();

            for probe in &probes {
                assert_eq!(probe.received(), vec![clip()]);
            }
        }

        struct NeverStarts;

        #[async_trait]
        impl AudioSink for NeverStarts {
            async fn start(&self, _buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
                std::future::pending().await
            }
        }

        #[rstest]
        #[case::hung_first(0)]
        #[case::hung_middle(1)]
        #[case::hung_last(2)]
        #[tokio::test]
        async fn abandoned_start_stops_already_started_routes(#[case] hung_position: usize) {
            let probes = [route(None), route(None)];
            let mut sinks: Vec<Arc<dyn AudioSink>> = probes.iter().map(Probe::sink).collect();
            sinks.insert(hung_position, Arc::new(NeverStarts));
            let fan_out = FanOutSink::new(sinks);
            let mut start = fan_out.start(clip());
            assert!(poll!(start.as_mut()).is_pending());
            assert!(probes.iter().all(|probe| !probe.stopped()));

            drop(start);

            assert!(probes.iter().all(Probe::stopped));
        }
    }

    mod completion {
        use super::*;

        #[tokio::test]
        async fn waits_for_every_started_route() {
            let mut probes = [route(None), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();
            let mut playback = pin!(playback);

            assert!(probes[0].finish(Ok(())));

            assert!(poll!(playback.as_mut()).is_pending());
        }

        #[tokio::test]
        async fn succeeds_once_every_started_route_finished() {
            let mut probes = [route(None), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();
            assert!(probes[0].finish(Ok(())));
            assert!(probes[1].finish(Ok(())));

            assert!(matches!(playback.await, Ok(())));
        }

        #[rstest]
        #[case::failing_route_reports_first(Err(VERDICT_FAILURE_A.to_owned()), Ok(()))]
        #[case::failing_route_reports_last(Ok(()), Err(VERDICT_FAILURE_B.to_owned()))]
        #[tokio::test]
        async fn route_failing_after_start_cannot_fail_utterance_another_route_played(
            #[case] first: FinishOutcome,
            #[case] second: FinishOutcome,
        ) {
            let mut probes = [route(None), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();
            let mut playback = pin!(playback);
            assert!(probes[0].finish(first));
            assert!(poll!(playback.as_mut()).is_pending());
            assert!(probes[1].finish(second));

            let outcome = playback.await;

            assert!(outcome.is_ok(), "got {outcome:?}");
        }

        #[tokio::test]
        async fn carries_every_reason_when_every_started_route_fails() {
            let mut probes = [route(None), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();
            assert!(probes[0].finish(Err(VERDICT_FAILURE_A.to_owned())));
            assert!(probes[1].finish(Err(VERDICT_FAILURE_B.to_owned())));

            let outcome = playback.await;

            assert_every_reason_survives(
                &outcome.unwrap_err(),
                &[VERDICT_FAILURE_A, VERDICT_FAILURE_B],
            );
        }

        #[rstest]
        #[case::refused_route_first(
            [(Some(START_REFUSAL_A), None), (None, Some(VERDICT_FAILURE_B))],
            [START_REFUSAL_A, VERDICT_FAILURE_B],
        )]
        #[case::refused_route_last(
            [(None, Some(VERDICT_FAILURE_A)), (Some(START_REFUSAL_B), None)],
            [VERDICT_FAILURE_A, START_REFUSAL_B],
        )]
        #[tokio::test]
        async fn names_start_refusal_in_route_order_when_started_route_fails(
            #[case] plan: [(Option<&str>, Option<&str>); 2],
            #[case] expected: [&str; 2],
        ) {
            let mut probes: Vec<Probe> = plan.iter().map(|(refusal, _)| route(*refusal)).collect();
            let playback = fan(&probes).start(clip()).await.unwrap();
            for (probe, (refusal, verdict)) in probes.iter_mut().zip(&plan) {
                if refusal.is_none() {
                    assert!(probe.finish(verdict.map_or(Ok(()), |reason| Err(reason.to_owned()))));
                }
            }

            let err = playback.await.unwrap_err();

            assert!(
                matches!(&err, AudioError::AllRoutesFailed(reasons) if *reasons == joined_reasons(&expected)),
                "got {err:?}"
            );
        }

        #[tokio::test]
        async fn succeeds_when_started_route_plays_despite_refused_one() {
            let mut probes = [route(Some(START_REFUSAL_A)), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();
            assert!(probes[1].finish(Ok(())));

            let outcome = playback.await;

            assert!(outcome.is_ok(), "got {outcome:?}");
        }

        #[tokio::test]
        async fn dropped_playback_records_no_late_verdict() {
            let mut probes = [route(None), route(None)];
            let playback = fan(&probes).start(clip()).await.unwrap();

            drop(playback);

            let delivered: Vec<bool> = probes
                .iter_mut()
                .map(|probe| probe.finish(Ok(())))
                .collect();
            tokio::task::yield_now().await;
            let completions: Vec<usize> = probes.iter().map(Probe::completions).collect();
            assert_eq!((delivered, completions), (vec![false, false], vec![0, 0]));
        }
    }

    #[rstest]
    #[case::stop(Control::Stop)]
    #[case::pause(Control::Pause)]
    #[tokio::test]
    async fn control_reaches_started_route_that_already_finished(#[case] control: Control) {
        let mut probes = [route(Some(START_REFUSAL_A)), route(None), route(None)];
        let playback = fan(&probes).start(clip()).await.unwrap();
        let mut playback = pin!(playback);
        assert!(probes[1].finish(Ok(())));
        assert!(poll!(playback.as_mut()).is_pending());

        match control {
            Control::Stop => playback.stop(),
            Control::Pause => playback.pause(),
        }

        let reached: Vec<bool> = probes[1..]
            .iter()
            .map(|probe| match control {
                Control::Stop => probe.stopped(),
                Control::Pause => probe.paused(),
            })
            .collect();
        assert_eq!(reached, [true, true]);
    }
}
