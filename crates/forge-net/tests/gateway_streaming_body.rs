use std::time::Duration;

use crate::gateway_streaming_support::{
    Gate, MemorySink, Pace, Step, StubServer, UNLIMITED, chunk_frame, chunked_end, chunked_head,
    sized_body, sized_head, spawn_stream, stream, stream_into, stream_with, transport_kind,
};
use crate::gateway_support::{Harness, platform};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    BodyProgress, CallClass, GatewayFailure, GatewayProfile, GatewayRequest, GatewayTimings,
    HeaderLookup, RateLimitOutcome, TransportKind,
};
use forge_test_support::settle_until;
use rstest::rstest;
use tokio_util::sync::CancellationToken;

const NEVER: Duration = Duration::from_secs(3600);
const SHORT_IDLE: Duration = Duration::from_millis(200);
const HANG_GUARD: Duration = Duration::from_secs(30);
const TOTAL_BUDGET: Duration = Duration::from_millis(1);
const PAST_TOTAL_BUDGET: Duration = Duration::from_millis(20);

fn idle_bounded() -> GatewayProfile {
    platform().with_timings(GatewayTimings {
        streaming_read_idle: SHORT_IDLE,
        ..GatewayTimings::DEFAULT
    })
}

fn progress(received: u64, declared_length: Option<u64>) -> BodyProgress {
    BodyProgress {
        received,
        declared_length,
    }
}

#[derive(Clone, Copy)]
enum Framing {
    Sized,
    Chunked,
}

fn paced_steps(pace: &Pace, framing: Framing, pieces: &[&[u8]]) -> Vec<Step> {
    match framing {
        Framing::Sized => pace.sized_body(pieces),
        Framing::Chunked => pace.chunked_body(pieces),
    }
}

const TEN: &[&[u8]] = &[b"01234", b"56789"];
const TWELVE: &[&[u8]] = &[b"aaaa", b"bbbb", b"cccc"];

#[derive(Clone, Copy)]
enum CancelVia {
    CallToken,
    RequestToken,
}

fn cancellable(via: CancelVia) -> (GatewayRequest, CancellationToken, CancellationToken) {
    let trigger = CancellationToken::new();
    match via {
        CancelVia::RequestToken => (
            GatewayRequest::get("asset").cancel_on(trigger.clone()),
            CancellationToken::new(),
            trigger,
        ),
        CancelVia::CallToken => (GatewayRequest::get("asset"), trigger.clone(), trigger),
    }
}

mod success {
    use super::*;

    #[tokio::test]
    async fn exposes_status_header_received_count_with_sink_bytes() {
        let pace = Pace::default();
        let server = StubServer::serving(pace.chunked_body(&[b"abc", b"defg", b"hi"])).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream_into(
            &harness.gateway,
            GatewayRequest::get("asset"),
            UNLIMITED,
            pace.sink(),
        )
        .await;

        let response = streamed.response();
        assert_eq!(
            (
                response.status(),
                response.header_value("X-Asset"),
                response.received(),
                streamed.sink.bytes(),
            ),
            (200, Some("build-7"), 9, b"abcdefghi".to_vec())
        );
    }
}

mod cap {
    use super::*;

    #[rstest]
    #[case::declared_one_over(Framing::Sized, TEN, 9, b"".as_slice())]
    #[case::chunked_crossing_at_third_chunk(Framing::Chunked, TWELVE, 8, b"aaaabbbb".as_slice())]
    #[case::chunked_one_over(Framing::Chunked, TWELVE, 11, b"aaaabbbb".as_slice())]
    #[tokio::test]
    async fn refuses_overrun_without_bytes_past_cap(
        #[case] framing: Framing,
        #[case] pieces: &[&[u8]],
        #[case] cap: u64,
        #[case] delivered: &[u8],
    ) {
        let pace = Pace::default();
        let server = StubServer::serving(paced_steps(&pace, framing, pieces)).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream_into(
            &harness.gateway,
            GatewayRequest::get("asset"),
            cap,
            pace.sink(),
        )
        .await;

        assert_eq!(streamed.sink.bytes(), delivered);
        assert_eq!(streamed.failure(), GatewayFailure::ResponseTooLarge { cap });
    }

    #[rstest]
    #[case::declared_at_cap(Framing::Sized, TEN, 10)]
    #[case::empty_at_zero_cap(Framing::Sized, &[], 0)]
    #[case::chunked_at_cap(Framing::Chunked, TWELVE, 12)]
    #[tokio::test]
    async fn accepts_body_at_cap(
        #[case] framing: Framing,
        #[case] pieces: &[&[u8]],
        #[case] cap: u64,
    ) {
        let pace = Pace::default();
        let server = StubServer::serving(paced_steps(&pace, framing, pieces)).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream_into(
            &harness.gateway,
            GatewayRequest::get("asset"),
            cap,
            pace.sink(),
        )
        .await;

        assert_eq!(streamed.sink.bytes(), pieces.concat());
        assert_eq!(streamed.response().received(), streamed.sink.len());
    }

    #[tokio::test]
    async fn declared_overrun_reports_no_progress() {
        let server = StubServer::serving(sized_body(&[b"0123456789"])).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(&harness.gateway, GatewayRequest::get("asset"), 9).await;

        assert!(streamed.progress.is_empty(), "{:?}", streamed.progress);
    }
}

mod progress {
    use super::*;

    #[rstest]
    #[case::sized(
        Framing::Sized,
        &[b"ab".as_slice(), b"cdef"],
        vec![progress(0, Some(6)), progress(2, Some(6)), progress(6, Some(6))]
    )]
    #[case::chunked(
        Framing::Chunked,
        &[b"abc".as_slice(), b"d"],
        vec![progress(0, None), progress(3, None), progress(4, None)]
    )]
    #[case::empty_sized(Framing::Sized, &[], vec![progress(0, Some(0))])]
    #[tokio::test]
    async fn fires_at_zero_then_after_every_delivered_chunk(
        #[case] framing: Framing,
        #[case] pieces: &[&[u8]],
        #[case] expected: Vec<BodyProgress>,
    ) {
        let pace = Pace::default();
        let server = StubServer::serving(paced_steps(&pace, framing, pieces)).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream_into(
            &harness.gateway,
            GatewayRequest::get("asset"),
            UNLIMITED,
            pace.sink(),
        )
        .await;

        assert_eq!(streamed.progress, expected);
    }
}

mod read_idle {
    use super::*;

    #[tokio::test]
    async fn bounds_wait_for_response_headers() {
        let server = StubServer::serving(vec![Step::Hold]).await;
        let harness = Harness::new(&server.uri(), idle_bounded());
        let started = tokio::time::Instant::now();

        let streamed = tokio::time::timeout(
            HANG_GUARD,
            stream(&harness.gateway, GatewayRequest::get("asset"), UNLIMITED),
        )
        .await
        .expect("the read-idle budget never fired");

        assert_eq!(
            (
                transport_kind(&streamed.failure()),
                started.elapsed() >= SHORT_IDLE
            ),
            (TransportKind::Timeout, true)
        );
    }

    #[tokio::test]
    async fn header_timeout_reaches_observer() {
        let server = StubServer::serving(vec![Step::Hold]).await;
        let harness = Harness::new(&server.uri(), idle_bounded());

        let streamed = tokio::time::timeout(
            HANG_GUARD,
            stream(&harness.gateway, GatewayRequest::get("asset"), UNLIMITED),
        )
        .await
        .expect("the read-idle budget never fired");

        let failure = streamed.failure();
        assert_eq!(transport_kind(&failure), TransportKind::Timeout);
        assert_eq!(
            harness
                .observer
                .seen()
                .into_iter()
                .map(|(seen, _)| seen)
                .collect::<Vec<_>>(),
            vec![failure]
        );
    }

    #[tokio::test]
    async fn bounds_gap_between_body_chunks() {
        let server =
            StubServer::serving(vec![chunked_head(200), chunk_frame(b"first"), Step::Hold]).await;
        let harness = Harness::new(&server.uri(), idle_bounded());

        let streamed = tokio::time::timeout(
            HANG_GUARD,
            stream(&harness.gateway, GatewayRequest::get("asset"), UNLIMITED),
        )
        .await
        .expect("the read-idle budget never fired");
        let failed_at = tokio::time::Instant::now();

        let last_chunk_at = streamed.sink.last_accepted_at().unwrap();
        assert_eq!(
            (
                transport_kind(&streamed.failure()),
                streamed.sink.bytes(),
                failed_at - last_chunk_at >= SHORT_IDLE
            ),
            (TransportKind::Timeout, b"first".to_vec(), true)
        );
    }
}

mod total_budget {
    use super::*;

    #[tokio::test]
    async fn body_still_flowing_past_it_completes() {
        let gate = Gate::default();
        let server = StubServer::serving(vec![
            chunked_head(200),
            chunk_frame(b"part-1"),
            gate.step(),
            chunk_frame(b"part-2"),
            chunked_end(),
        ])
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let sink = MemorySink::default();
        let task = spawn_stream(
            &harness.gateway,
            GatewayRequest::get("asset")
                .class(CallClass::Media)
                .total_budget(TOTAL_BUDGET),
            sink.clone(),
            CancellationToken::new(),
        );
        settle_until("the first chunk arrived", || sink.len() > 0).await;
        tokio::time::sleep(PAST_TOTAL_BUDGET).await;

        gate.open();
        let streamed = task.await.unwrap();

        assert_eq!(streamed.response().received(), 12);
    }
}

mod cancellation {
    use super::*;

    #[rstest]
    #[case::call_token(CancelVia::CallToken)]
    #[case::request_token(CancelVia::RequestToken)]
    #[tokio::test]
    async fn pre_cancelled_stream_reaches_neither_limiter_nor_network_nor_observer(
        #[case] via: CancelVia,
    ) {
        let server = StubServer::serving(sized_body(&[b"payload"])).await;
        let harness = Harness::new(&server.uri(), platform());
        let (request, cancel, trigger) = cancellable(via);
        trigger.cancel();

        let streamed = stream_with(
            &harness.gateway,
            request,
            UNLIMITED,
            MemorySink::default(),
            &cancel,
        )
        .await;

        assert_eq!(streamed.failure(), GatewayFailure::Cancelled);
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(harness.observer.seen().is_empty());
        assert!(server.heads().is_empty());
    }

    #[rstest]
    #[case::call_token(CancelVia::CallToken)]
    #[case::request_token(CancelVia::RequestToken)]
    #[tokio::test]
    async fn limiter_wait_yields_cancelled_without_sending(#[case] via: CancelVia) {
        let server = StubServer::serving(sized_body(&[b"payload"])).await;
        let limiter =
            RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled { wait_for: NEVER }));
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let (request, cancel, trigger) = cancellable(via);
        let task = spawn_stream(&harness.gateway, request, MemorySink::default(), cancel);
        settle_until("the limiter was asked", || {
            harness.limiter.acquire_count() > 0
        })
        .await;

        trigger.cancel();
        let streamed = task.await.unwrap();

        assert_eq!(streamed.failure(), GatewayFailure::Cancelled);
        assert!(harness.observer.seen().is_empty());
        assert!(server.heads().is_empty());
    }

    #[rstest]
    #[case::call_token(CancelVia::CallToken)]
    #[case::request_token(CancelVia::RequestToken)]
    #[tokio::test]
    async fn pending_headers_yield_cancelled_without_observer(#[case] via: CancelVia) {
        let server = StubServer::serving(vec![Step::Hold]).await;
        let harness = Harness::new(&server.uri(), platform());
        let (request, cancel, trigger) = cancellable(via);
        let task = spawn_stream(&harness.gateway, request, MemorySink::default(), cancel);
        settle_until("the request arrived", || !server.heads().is_empty()).await;

        trigger.cancel();
        let streamed = task.await.unwrap();

        assert_eq!(streamed.failure(), GatewayFailure::Cancelled);
        assert!(harness.observer.seen().is_empty());
    }

    #[rstest]
    #[case::call_token(CancelVia::CallToken)]
    #[case::request_token(CancelVia::RequestToken)]
    #[tokio::test]
    async fn mid_body_keeps_only_delivered_bytes(#[case] via: CancelVia) {
        let server =
            StubServer::serving(vec![chunked_head(200), chunk_frame(b"first"), Step::Hold]).await;
        let harness = Harness::new(&server.uri(), platform());
        let (request, cancel, trigger) = cancellable(via);
        let sink = MemorySink::default();
        let task = spawn_stream(&harness.gateway, request, sink.clone(), cancel);
        settle_until("the first chunk arrived", || sink.len() > 0).await;

        trigger.cancel();
        let streamed = task.await.unwrap();

        assert_eq!(streamed.failure(), GatewayFailure::Cancelled);
        assert_eq!(sink.bytes(), b"first");
        assert!(harness.observer.seen().is_empty());
    }
}

mod truncated_body {
    use super::*;

    #[rstest]
    #[case::chunked_without_end(vec![chunked_head(200), chunk_frame(b"first")])]
    #[case::sized_short(vec![sized_head(10), Step::Send(b"short".to_vec())])]
    #[tokio::test]
    async fn is_observed_transport_failure(#[case] steps: Vec<Step>) {
        let server = StubServer::serving(steps).await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(&harness.gateway, GatewayRequest::get("asset"), UNLIMITED).await;

        let failure = streamed.failure();
        assert!(
            matches!(failure, GatewayFailure::Transport(_)),
            "{failure:?}"
        );
        assert_eq!(harness.observer.seen().len(), 1);
    }
}
