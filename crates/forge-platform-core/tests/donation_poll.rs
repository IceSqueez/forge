use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use forge_net::Backoff;
use forge_platform_core::{
    CycleError, DonationPoll, DonationStream, HealthMetric, HealthMetricId, HealthText,
    HealthValue, PlatformError, PollError, PollScope, PollStatus, PollWorker,
};
use forge_types::IntegrationId;
use tokio::sync::watch;
use tokio_stream::StreamExt;

const INTERVAL: Duration = Duration::from_secs(1);
const HANG_GUARD: Duration = Duration::from_secs(30);
const MANY_INTERVALS: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FakeFailure {
    Retryable,
    NeedsUser,
}

impl fmt::Display for FakeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl PollError for FakeFailure {
    type Failure = Self;

    fn failure(&self) -> Self {
        *self
    }

    fn failure_label(&self) -> &'static str {
        "fake"
    }

    fn needs_user_action(&self) -> bool {
        matches!(self, Self::NeedsUser)
    }

    fn is_missing_token(&self) -> bool {
        false
    }
}

impl From<FakeFailure> for PlatformError {
    fn from(failure: FakeFailure) -> Self {
        Self::Network {
            reason: failure.to_string(),
        }
    }
}

struct ScriptedWorker {
    script: VecDeque<Result<(), FakeFailure>>,
    cycles: watch::Sender<usize>,
}

impl PollWorker for ScriptedWorker {
    type Subject = ();
    type Failure = FakeFailure;
    type Error = FakeFailure;

    const LOG_NAME: &'static str = "fake";

    fn forget_session(&mut self) {}

    fn cycle(
        &mut self,
        _scope: &PollScope,
    ) -> impl Future<Output = Result<(), CycleError<FakeFailure>>> + Send {
        self.cycles.send_modify(|cycles| *cycles += 1);
        let outcome = self.script.pop_front().unwrap_or(Ok(()));
        async move { outcome.map_err(CycleError::Poll) }
    }
}

fn worker(
    script: impl IntoIterator<Item = Result<(), FakeFailure>>,
) -> (ScriptedWorker, watch::Receiver<usize>) {
    let (cycles, observed) = watch::channel(0);
    let worker = ScriptedWorker {
        script: script.into_iter().collect(),
        cycles,
    };
    (worker, observed)
}

fn fixed_metrics(_: &PollStatus<(), FakeFailure>) -> [HealthMetric; 4] {
    std::array::from_fn(|_| HealthMetric {
        id: HealthMetricId::VIEWERS,
        value: HealthValue::Text {
            primary: HealthText::Span(INTERVAL),
            secondary: None,
        },
    })
}

fn poll() -> DonationPoll<(), FakeFailure> {
    DonationPoll::new(IntegrationId::new("fake"), INTERVAL, fixed_metrics)
}

fn start(poll: &DonationPoll<(), FakeFailure>, worker: ScriptedWorker) -> DonationStream {
    poll.start(
        worker,
        Backoff::new(INTERVAL, INTERVAL),
        PlatformError::Network {
            reason: "no runtime".to_owned(),
        },
    )
}

async fn reaches_cycle(cycles: &mut watch::Receiver<usize>, at_least: usize) -> bool {
    tokio::time::timeout(HANG_GUARD, cycles.wait_for(|count| *count >= at_least))
        .await
        .is_ok_and(|waited| waited.is_ok())
}

mod start {
    use super::*;

    #[tokio::test]
    async fn second_start_closes_first_stream() {
        let poll = poll();
        let (first_worker, _first_cycles) = worker([]);
        let mut first = start(&poll, first_worker);
        let (second_worker, _second_cycles) = worker([]);

        let _second = start(&poll, second_worker);

        let closed = tokio::time::timeout(HANG_GUARD, first.next())
            .await
            .unwrap();
        assert!(closed.is_none(), "{closed:?}");
    }

    #[tokio::test]
    async fn second_start_keeps_new_poller_cycling() {
        let poll = poll();
        let (first_worker, _first_cycles) = worker([]);
        let _first = start(&poll, first_worker);
        let (second_worker, mut second_cycles) = worker([]);

        let _second = start(&poll, second_worker);

        assert!(reaches_cycle(&mut second_cycles, 1).await);
    }
}

mod pause {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn paused_poller_runs_no_cycles() {
        let poll = poll();
        let (worker, mut cycles) = worker([]);
        let _stream = start(&poll, worker);
        assert!(
            reaches_cycle(&mut cycles, 1).await,
            "precondition: first cycle"
        );

        poll.pause();
        tokio::time::sleep(MANY_INTERVALS).await;

        assert_eq!(*cycles.borrow(), 1);
    }
}

mod poll_failure {
    use super::*;

    #[tokio::test]
    async fn retryable_failure_reaches_stream_as_error() {
        let poll = poll();
        let (worker, _cycles) = worker([Err(FakeFailure::Retryable)]);
        let mut stream = start(&poll, worker);

        let first = tokio::time::timeout(HANG_GUARD, stream.next())
            .await
            .unwrap();

        assert!(
            matches!(first, Some(Err(PlatformError::Network { .. }))),
            "{first:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn retryable_failure_retries_on_next_timer() {
        let poll = poll();
        let (worker, mut cycles) = worker([Err(FakeFailure::Retryable)]);
        let _stream = start(&poll, worker);

        assert!(reaches_cycle(&mut cycles, 2).await);
    }

    #[tokio::test(start_paused = true)]
    async fn failure_needing_user_stops_retrying() {
        let poll = poll();
        let (worker, cycles) = worker([Err(FakeFailure::NeedsUser)]);
        let mut stream = start(&poll, worker);
        tokio::time::timeout(HANG_GUARD, stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();

        tokio::time::sleep(MANY_INTERVALS).await;

        assert_eq!(*cycles.borrow(), 1);
    }
}
