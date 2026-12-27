use super::{
    SubscribeCtx, TOPICS, TopicOutcome, TopicSpec, classify_failure, mark_active, record_created,
};
use crate::error::TwitchError;
use crate::subscriptions::{SubStatus, SubscriptionTracker};
use forge_net::Backoff;
use forge_types::RecoverMutex;
use futures_util::stream::{self, StreamExt};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;
use tracing::{debug, info, warn};

const RETRY_BASE_DELAY: Duration = Duration::from_secs(2);
const RETRY_MAX_DELAY: Duration = Duration::from_secs(60);
const RETRY_ATTEMPT_LIMIT: u32 = 6;
const RETRY_CONCURRENCY: usize = 3;

pub(crate) struct TopicRetryRun {
    run: Pin<Box<dyn Future<Output = ()> + Send>>,
    session_tx: watch::Sender<String>,
}

impl TopicRetryRun {
    pub(crate) fn move_to_session(&self, session_id: &str) {
        self.session_tx.send_replace(session_id.to_owned());
    }

    pub(crate) async fn finished(&mut self) {
        self.run.as_mut().await;
    }
}

pub(crate) struct TopicRetries {
    ctx: SubscribeCtx,
    settle: RetryingSettle,
}

impl TopicRetries {
    pub(super) fn new(ctx: SubscribeCtx, settle: RetryingSettle) -> Self {
        Self { ctx, settle }
    }

    pub(crate) fn into_run(self) -> Option<TopicRetryRun> {
        let pending = self.settle.registered().len();
        if pending == 0 {
            return None;
        }
        debug!(
            topics = pending,
            concurrency = RETRY_CONCURRENCY,
            "retrying failed eventsub subscriptions"
        );
        let (session_tx, session_rx) = watch::channel(self.ctx.session_id.clone());
        Some(TopicRetryRun {
            run: Box::pin(self.run(session_rx)),
            session_tx,
        })
    }

    async fn run(self, session: watch::Receiver<String>) {
        let Self { ctx, settle } = self;
        let tracker = settle.tracker.clone();
        stream::iter(settle.registered())
            .for_each_concurrent(RETRY_CONCURRENCY, |index| {
                retry_topic(ctx.clone(), tracker.clone(), index, session.clone())
            })
            .await;
        drop(settle);
    }
}

pub(super) struct RetryingSettle {
    tracker: SubscriptionTracker,
    indexes: Mutex<Vec<usize>>,
}

impl RetryingSettle {
    pub(super) fn new(tracker: SubscriptionTracker) -> Self {
        Self {
            tracker,
            indexes: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn register(&self, index: usize) {
        let mut indexes = self.indexes.lock_recover();
        if !indexes.contains(&index) {
            indexes.push(index);
        }
    }

    fn registered(&self) -> Vec<usize> {
        self.indexes.lock_recover().clone()
    }
}

impl Drop for RetryingSettle {
    fn drop(&mut self) {
        let indexes = self.indexes.get_mut().unwrap_or_else(|p| p.into_inner());
        for index in indexes.iter() {
            self.tracker.settle_retrying(*index);
        }
    }
}

async fn retry_topic(
    ctx: SubscribeCtx,
    tracker: SubscriptionTracker,
    index: usize,
    session: watch::Receiver<String>,
) {
    let Some(topic) = TOPICS.get(index) else {
        return;
    };
    let mut backoff = Backoff::new(RETRY_BASE_DELAY, RETRY_MAX_DELAY);
    while backoff.attempt() < RETRY_ATTEMPT_LIMIT {
        tokio::time::sleep(backoff.next_delay()).await;
        if tracker.retrying_reason(index).is_none() {
            return;
        }
        let session_id = session.borrow().clone();
        let attempt = ctx.on_session(session_id.clone());
        let outcome = match attempt.create(topic).await {
            Ok(response) => record_created(&attempt, &tracker, index, topic, response),
            Err(error) if error.is_already_exists() => mark_active(
                &attempt,
                &tracker,
                index,
                topic.kind,
                None,
                attempt.condition(topic),
            ),
            Err(error) => {
                let session_moved = *session.borrow() != session_id;
                record_retry_failure(&tracker, index, topic, &error, session_moved)
            }
        };
        match outcome {
            TopicOutcome::Active => {
                info!(
                    kind = topic.kind,
                    attempts = backoff.attempt(),
                    "eventsub subscription recovered after retry"
                );
                return;
            }
            TopicOutcome::Retryable => {}
            TopicOutcome::AlreadyExists
            | TopicOutcome::Failed
            | TopicOutcome::ScopeRejected
            | TopicOutcome::Unauthorized => return,
        }
    }
    let reason = tracker.retrying_reason(index);
    tracker.settle_retrying(index);
    warn!(
        kind = topic.kind,
        attempts = backoff.attempt(),
        error = ?reason,
        "eventsub subscription retries exhausted; giving up for this session"
    );
}

fn record_retry_failure(
    tracker: &SubscriptionTracker,
    index: usize,
    topic: &TopicSpec,
    error: &TwitchError,
    session_moved: bool,
) -> TopicOutcome {
    let (reason, outcome) = classify_failure(error);
    let outcome = match outcome {
        TopicOutcome::Failed if session_moved => TopicOutcome::Retryable,
        other => other,
    };
    if matches!(outcome, TopicOutcome::Retryable) {
        debug!(kind = topic.kind, error = %error, "eventsub subscription retry failed; will retry");
        tracker.set_status(index, SubStatus::Retrying(reason));
    } else {
        warn!(kind = topic.kind, error = %error, "eventsub subscription retry rejected; giving up for this session");
        tracker.set_status(index, SubStatus::Failed(reason));
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::super::{TOPICS, subscribe_all};
    use super::TopicRetryRun;
    use crate::error::TwitchError;
    use crate::helix::{HelixRequest, HelixTransport};
    use crate::subscriptions::{SubStatus, SubscriptionFailure, SubscriptionTracker};
    use crate::test_support::bot_account::RecordingBus;
    use crate::vocabulary::event_kinds::EVENTSUB_SUBSCRIPTION_CREATED;
    use async_trait::async_trait;
    use forge_events::EventPublisher;
    use reqwest::StatusCode;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::watch;
    use tokio::time::Instant;

    const PROBED: &str = "stream.online";
    const PASS_SESSION: &str = "sess-1";
    const SUCCESSOR_SESSION: &str = "sess-2";
    const RECOVERED_ID: &str = "sub-recovered";
    const ATTEMPT_CEILINGS: [Duration; 6] = [
        Duration::from_secs(2),
        Duration::from_secs(4),
        Duration::from_secs(8),
        Duration::from_secs(16),
        Duration::from_secs(32),
        Duration::from_secs(60),
    ];
    const TIMER_GRANULARITY: Duration = Duration::from_millis(1);
    const SLOW_REPLY: Duration = Duration::from_secs(1000);
    const CONCURRENT_RETRY_CEILING: usize = 3;
    const DELAY_SAMPLES: usize = 128;

    #[derive(Clone)]
    enum Answer {
        Created(&'static str),
        Status(StatusCode),
        RateLimited,
        Transport,
        Undecodable,
        NoData,
        Reauth,
        Slow(Box<Answer>),
        Gated(Box<Answer>),
    }

    struct Post {
        topic: String,
        session_id: String,
        condition: serde_json::Value,
        at: Instant,
    }

    #[derive(Default)]
    struct Load {
        now: usize,
        peak: usize,
    }

    struct ScriptedHelix {
        scripts: Mutex<HashMap<&'static str, Vec<Answer>>>,
        posts: watch::Sender<Vec<Post>>,
        gate: watch::Sender<bool>,
        load: Mutex<Load>,
    }

    impl ScriptedHelix {
        fn new(scripts: impl IntoIterator<Item = (&'static str, Vec<Answer>)>) -> Arc<Self> {
            Arc::new(Self {
                scripts: Mutex::new(scripts.into_iter().collect()),
                posts: watch::Sender::new(Vec::new()),
                gate: watch::Sender::new(false),
                load: Mutex::new(Load::default()),
            })
        }

        fn next_answer(&self, topic: &str) -> Answer {
            let mut scripts = self.scripts.lock().unwrap();
            match scripts.get_mut(topic) {
                Some(answers) if answers.len() > 1 => answers.remove(0),
                Some(answers) => answers[0].clone(),
                None => Answer::Created("sub-default"),
            }
        }

        fn sessions_posted(&self, topic: &str) -> Vec<String> {
            self.posts
                .borrow()
                .iter()
                .filter(|post| post.topic == topic)
                .map(|post| post.session_id.clone())
                .collect()
        }

        fn post_times(&self, topic: &str) -> Vec<Instant> {
            self.posts
                .borrow()
                .iter()
                .filter(|post| post.topic == topic)
                .map(|post| post.at)
                .collect()
        }

        fn condition_posted(&self, topic: &str) -> serde_json::Value {
            self.posts
                .borrow()
                .iter()
                .find(|post| post.topic == topic)
                .map(|post| post.condition.clone())
                .unwrap()
        }

        fn peak_load(&self) -> usize {
            self.load.lock().unwrap().peak
        }

        fn open_gate(&self) {
            self.gate.send_replace(true);
        }

        async fn slow_reply(&self) {
            {
                let mut load = self.load.lock().unwrap();
                load.now += 1;
                load.peak = load.peak.max(load.now);
            }
            tokio::time::sleep(SLOW_REPLY).await;
            self.load.lock().unwrap().now -= 1;
        }
    }

    #[async_trait]
    impl HelixTransport for ScriptedHelix {
        async fn dispatch(
            &self,
            request: HelixRequest,
        ) -> Result<serde_json::Value, crate::helix::HelixFailure> {
            self.answer(request)
                .await
                .map_err(crate::test_support::scripted_failure)
        }
    }

    impl ScriptedHelix {
        async fn answer(&self, request: HelixRequest) -> Result<serde_json::Value, TwitchError> {
            let body = request.body.unwrap_or_default();
            let topic = body["type"].as_str().unwrap_or_default().to_owned();
            let mut answer = self.next_answer(&topic);
            self.posts.send_modify(|posts| {
                posts.push(Post {
                    topic: topic.clone(),
                    session_id: body["transport"]["session_id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    condition: body["condition"].clone(),
                    at: Instant::now(),
                });
            });
            loop {
                answer = match answer {
                    Answer::Slow(next) => {
                        self.slow_reply().await;
                        *next
                    }
                    Answer::Gated(next) => {
                        let mut gate = self.gate.subscribe();
                        gate.wait_for(|open| *open).await.unwrap();
                        *next
                    }
                    Answer::Created(id) => {
                        return Ok(serde_json::json!({
                            "data": [{ "id": id, "type": topic, "condition": {} }]
                        }));
                    }
                    Answer::NoData => return Ok(serde_json::json!({ "data": [] })),
                    Answer::Status(status) => {
                        return Err(TwitchError::Http {
                            status: status.as_u16(),
                            body: "rejected".to_owned(),
                        });
                    }
                    Answer::RateLimited => return Err(TwitchError::RateLimited),
                    Answer::Transport => {
                        return Err(TwitchError::Transport("connection refused".to_owned()));
                    }
                    Answer::Undecodable => {
                        return Err(TwitchError::UndecodableResponse(
                            "expected value at line 1 column 1".to_owned(),
                        ));
                    }
                    Answer::Reauth => return Err(TwitchError::ReauthRequired),
                };
            }
        }
    }

    struct Retrying {
        stub: Arc<ScriptedHelix>,
        tracker: SubscriptionTracker,
        bus: Arc<RecordingBus>,
        run: Option<TopicRetryRun>,
    }

    impl Retrying {
        async fn after_pass(stub: &Arc<ScriptedHelix>) -> Self {
            Self::after_pass_on(stub, SubscriptionTracker::default()).await
        }

        async fn after_pass_on(stub: &Arc<ScriptedHelix>, tracker: SubscriptionTracker) -> Self {
            let bus = Arc::new(RecordingBus::default());
            let publisher: Arc<dyn EventPublisher> = bus.clone();
            let helix: Arc<dyn HelixTransport> = stub.clone();
            let pass = subscribe_all(&helix, PASS_SESSION, "broadcaster", &publisher, &tracker)
                .await
                .expect("no topic rejects the token, so the pass must stand");
            Self {
                stub: Arc::clone(stub),
                tracker,
                bus,
                run: pass.into_retries().into_run(),
            }
        }

        fn run(&mut self) -> &mut TopicRetryRun {
            self.run
                .as_mut()
                .expect("a transient first-attempt failure must start a retry run")
        }

        async fn finish(&mut self) {
            self.run().finished().await;
        }

        async fn drive_until_posted(&mut self, topic: &str, times: usize) {
            let mut posts = self.stub.posts.subscribe();
            let run = self
                .run
                .as_mut()
                .expect("a transient first-attempt failure must start a retry run");
            let reached = tokio::select! {
                () = run.finished() => false,
                reached = posts.wait_for(|posts| posts.iter().filter(|post| post.topic == topic).count() >= times) => reached.is_ok(),
            };
            assert!(
                reached,
                "the retry run ended before {topic} was posted {times} times"
            );
        }

        fn record(&self, kind: &str) -> (SubStatus, Option<String>) {
            let records = self.tracker.snapshot();
            let rec = records.iter().find(|rec| rec.kind == kind).unwrap();
            (rec.status.clone(), rec.subscription_id.clone())
        }

        fn status_of(&self, kind: &str) -> SubStatus {
            self.record(kind).0
        }

        fn created_events_for(&self, kind: &str) -> Vec<serde_json::Value> {
            self.bus
                .of_kind(EVENTSUB_SUBSCRIPTION_CREATED)
                .into_iter()
                .map(|event| event.payload)
                .filter(|payload| payload["type"] == kind)
                .collect()
        }
    }

    fn retrying(reason: SubscriptionFailure) -> SubStatus {
        SubStatus::Retrying(reason)
    }

    fn failed(reason: SubscriptionFailure) -> SubStatus {
        SubStatus::Failed(reason)
    }

    fn then(answer: Answer) -> Box<Answer> {
        Box::new(answer)
    }

    mod recovery {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::server_error(
            Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
            SubscriptionFailure::Refused(500)
        )]
        #[case::unavailable(
            Answer::Status(StatusCode::SERVICE_UNAVAILABLE),
            SubscriptionFailure::Refused(503)
        )]
        #[case::rate_limited(Answer::RateLimited, SubscriptionFailure::RateLimited)]
        #[case::transport(Answer::Transport, SubscriptionFailure::Transport)]
        #[case::undecodable(Answer::Undecodable, SubscriptionFailure::UnreadableResponse)]
        #[case::no_data(Answer::NoData, SubscriptionFailure::UnreadableResponse)]
        #[tokio::test(start_paused = true)]
        async fn first_failure_marks_topic_retrying_with_its_class(
            #[case] first: Answer,
            #[case] reason: SubscriptionFailure,
        ) {
            let stub = ScriptedHelix::new([(PROBED, vec![first, Answer::Created(RECOVERED_ID)])]);

            let retry = Retrying::after_pass(&stub).await;

            assert_eq!(retry.status_of(PROBED), retrying(reason));
        }

        #[rstest]
        #[case::server_error(Answer::Status(StatusCode::INTERNAL_SERVER_ERROR))]
        #[case::unavailable(Answer::Status(StatusCode::SERVICE_UNAVAILABLE))]
        #[case::rate_limited(Answer::RateLimited)]
        #[case::transport(Answer::Transport)]
        #[case::undecodable(Answer::Undecodable)]
        #[case::no_data(Answer::NoData)]
        #[tokio::test(start_paused = true)]
        async fn transient_failure_recovers_into_active_row_announced_once(#[case] first: Answer) {
            let stub = ScriptedHelix::new([(PROBED, vec![first, Answer::Created(RECOVERED_ID)])]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.finish().await;

            let created = retry.created_events_for(PROBED);
            assert_eq!(
                (
                    retry.record(PROBED),
                    created
                        .iter()
                        .map(|event| event["subscription_id"].clone())
                        .collect::<Vec<_>>()
                ),
                (
                    (SubStatus::Active, Some(RECOVERED_ID.to_owned())),
                    vec![serde_json::json!(RECOVERED_ID)]
                )
            );
        }

        #[rstest]
        #[case::reauth(Answer::Reauth, SubscriptionFailure::Unauthorized)]
        #[case::forbidden(
            Answer::Status(StatusCode::FORBIDDEN),
            SubscriptionFailure::MissingScope
        )]
        #[case::bad_request(
            Answer::Status(StatusCode::BAD_REQUEST),
            SubscriptionFailure::Refused(400)
        )]
        #[tokio::test(start_paused = true)]
        async fn permanent_rejection_ends_topic_without_another_attempt(
            #[case] rejection: Answer,
            #[case] reason: SubscriptionFailure,
        ) {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    rejection,
                    Answer::Created(RECOVERED_ID),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.finish().await;

            assert_eq!(
                (stub.sessions_posted(PROBED).len(), retry.status_of(PROBED)),
                (2, failed(reason))
            );
        }
    }

    mod give_up {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn fails_topic_at_attempt_ceiling_with_last_reason() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![Answer::Status(StatusCode::SERVICE_UNAVAILABLE)],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.finish().await;

            assert_eq!(
                (stub.sessions_posted(PROBED).len(), retry.status_of(PROBED)),
                (
                    1 + ATTEMPT_CEILINGS.len(),
                    failed(SubscriptionFailure::Refused(503))
                )
            );
        }

        #[test]
        fn warns_once_naming_kind_with_attempts() {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::DEBUG, async {
                    tokio::time::pause();
                    let stub = ScriptedHelix::new([(
                        PROBED,
                        vec![Answer::Status(StatusCode::SERVICE_UNAVAILABLE)],
                    )]);
                    let mut retry = Retrying::after_pass(&stub).await;
                    retry.finish().await;
                });

            let warns: Vec<_> = forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .filter(|line| line.level == tracing::Level::WARN)
                .map(|line| {
                    (
                        line.message().to_owned(),
                        line.field("kind").unwrap_or_default().to_owned(),
                        line.field("attempts").unwrap_or_default().to_owned(),
                    )
                })
                .collect();
            assert_eq!(
                warns,
                vec![(
                    "eventsub subscription retries exhausted; giving up for this session"
                        .to_owned(),
                    PROBED.to_owned(),
                    ATTEMPT_CEILINGS.len().to_string(),
                )]
            );
        }
    }

    mod pacing {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn retry_delay_stays_under_doubling_ceiling() {
            for _ in 0..DELAY_SAMPLES {
                let stub = ScriptedHelix::new([(
                    PROBED,
                    vec![Answer::Status(StatusCode::SERVICE_UNAVAILABLE)],
                )]);
                let mut retry = Retrying::after_pass(&stub).await;

                retry.finish().await;

                let times = stub.post_times(PROBED);
                let gaps: Vec<Duration> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
                assert_eq!(gaps.len(), ATTEMPT_CEILINGS.len());
                for (attempt, (gap, ceiling)) in gaps.iter().zip(ATTEMPT_CEILINGS).enumerate() {
                    assert!(
                        *gap <= ceiling + TIMER_GRANULARITY,
                        "retry {}: waited {gap:?}, over its {ceiling:?} ceiling",
                        attempt + 1
                    );
                }
            }
        }

        #[tokio::test(start_paused = true)]
        async fn caps_concurrent_retries() {
            let slow_failure = || {
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Slow(then(Answer::Status(StatusCode::INTERNAL_SERVER_ERROR))),
                ]
            };
            let stub = ScriptedHelix::new([
                ("channel.follow", slow_failure()),
                ("channel.cheer", slow_failure()),
                ("channel.ban", slow_failure()),
                ("stream.offline", slow_failure()),
                (PROBED, slow_failure()),
            ]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.finish().await;

            assert_eq!(stub.peak_load(), CONCURRENT_RETRY_CEILING);
        }
    }

    mod session_swap {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn later_attempts_carry_successor_session_id() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Created(RECOVERED_ID),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.run().move_to_session(SUCCESSOR_SESSION);
            retry.finish().await;

            assert_eq!(
                stub.sessions_posted(PROBED),
                vec![PASS_SESSION, SUCCESSOR_SESSION, SUCCESSOR_SESSION]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn old_session_rejection_is_retried_on_successor() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Gated(then(Answer::Status(StatusCode::BAD_REQUEST))),
                    Answer::Created(RECOVERED_ID),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;
            retry.drive_until_posted(PROBED, 2).await;

            retry.run().move_to_session(SUCCESSOR_SESSION);
            stub.open_gate();
            retry.finish().await;

            assert_eq!(
                (stub.sessions_posted(PROBED), retry.status_of(PROBED)),
                (
                    vec![
                        PASS_SESSION.to_owned(),
                        PASS_SESSION.to_owned(),
                        SUCCESSOR_SESSION.to_owned()
                    ],
                    SubStatus::Active
                )
            );
        }

        #[tokio::test(start_paused = true)]
        async fn auth_rejection_during_swap_ends_topic() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Gated(then(Answer::Reauth)),
                    Answer::Created(RECOVERED_ID),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;
            retry.drive_until_posted(PROBED, 2).await;

            retry.run().move_to_session(SUCCESSOR_SESSION);
            stub.open_gate();
            retry.finish().await;

            assert_eq!(
                (stub.sessions_posted(PROBED).len(), retry.status_of(PROBED)),
                (2, failed(SubscriptionFailure::Unauthorized))
            );
        }
    }

    mod teardown {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn dropped_run_fails_topic_ignoring_late_answer() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Gated(then(Answer::Created(RECOVERED_ID))),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;
            retry.drive_until_posted(PROBED, 2).await;

            retry.run = None;
            stub.open_gate();
            tokio::time::sleep(ATTEMPT_CEILINGS.iter().sum::<Duration>()).await;

            assert_eq!(
                (
                    retry.status_of(PROBED),
                    retry.created_events_for(PROBED).len(),
                    stub.sessions_posted(PROBED).len()
                ),
                (failed(SubscriptionFailure::Refused(500)), 0, 2)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn stops_without_posting_when_newer_pass_rebuilt_row() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Created("sub-newer-pass"),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;
            let newer = Retrying::after_pass_on(&stub, retry.tracker.clone()).await;
            assert!(newer.run.is_none());

            retry.finish().await;

            assert_eq!(
                (stub.sessions_posted(PROBED).len(), retry.record(PROBED)),
                (2, (SubStatus::Active, Some("sub-newer-pass".to_owned())))
            );
        }

        #[tokio::test(start_paused = true)]
        async fn dropped_pass_leaves_no_topic_retrying() {
            let stub = ScriptedHelix::new([
                (
                    "channel.chat.message",
                    vec![Answer::Gated(then(Answer::Created(RECOVERED_ID)))],
                ),
                (
                    PROBED,
                    vec![Answer::Status(StatusCode::INTERNAL_SERVER_ERROR)],
                ),
            ]);
            let tracker = SubscriptionTracker::default();
            let helix: Arc<dyn HelixTransport> = stub.clone();
            let publisher: Arc<dyn EventPublisher> = Arc::new(RecordingBus::default());
            let mut pass = Box::pin(subscribe_all(
                &helix,
                PASS_SESSION,
                "broadcaster",
                &publisher,
                &tracker,
            ));
            let mut posts = stub.posts.subscribe();
            let every_topic_posted = tokio::select! {
                _ = &mut pass => false,
                every = posts.wait_for(|posts| posts.len() >= TOPICS.len()) => every.is_ok(),
            };
            assert!(
                every_topic_posted,
                "the gated topic must hold the pass open"
            );
            let status = |tracker: &SubscriptionTracker| {
                tracker
                    .snapshot()
                    .iter()
                    .find(|rec| rec.kind == PROBED)
                    .map(|rec| rec.status.clone())
                    .unwrap()
            };
            assert_eq!(
                status(&tracker),
                retrying(SubscriptionFailure::Refused(500))
            );

            drop(pass);

            assert_eq!(
                status(&tracker),
                failed(SubscriptionFailure::Refused(500)),
                "a pass torn down before it finished (session end, keepalive timeout, shutdown) \
                 leaves no retry behind its Retrying rows"
            );
        }
    }

    mod conflict {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn on_retry_recovers_without_subscription_id() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                    Answer::Status(StatusCode::CONFLICT),
                ],
            )]);
            let mut retry = Retrying::after_pass(&stub).await;

            retry.finish().await;

            assert_eq!(
                (retry.record(PROBED), retry.created_events_for(PROBED)),
                (
                    (SubStatus::Active, None),
                    vec![serde_json::json!({
                        "type": PROBED,
                        "subscription_id": null,
                        "condition": stub.condition_posted(PROBED),
                    })]
                )
            );
        }

        #[test]
        fn on_retry_logs_recovery_at_info_without_warning() {
            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::INFO, async {
                    tokio::time::pause();
                    let stub = ScriptedHelix::new([(
                        PROBED,
                        vec![
                            Answer::Status(StatusCode::INTERNAL_SERVER_ERROR),
                            Answer::Status(StatusCode::CONFLICT),
                        ],
                    )]);
                    let mut retry = Retrying::after_pass(&stub).await;
                    retry.finish().await;
                });

            let logged: Vec<_> = forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .map(|line| {
                    (
                        line.level,
                        line.message().to_owned(),
                        line.field("kind").unwrap_or_default().to_owned(),
                    )
                })
                .collect();
            assert_eq!(
                logged,
                vec![(
                    tracing::Level::INFO,
                    "eventsub subscription recovered after retry".to_owned(),
                    PROBED.to_owned(),
                )]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn on_first_attempt_stays_failed_without_retry() {
            let stub = ScriptedHelix::new([(
                PROBED,
                vec![
                    Answer::Status(StatusCode::CONFLICT),
                    Answer::Created(RECOVERED_ID),
                ],
            )]);

            let retry = Retrying::after_pass(&stub).await;

            assert_eq!(
                (retry.run.is_none(), retry.status_of(PROBED)),
                (true, failed(SubscriptionFailure::AlreadyExists))
            );
        }
    }
}
