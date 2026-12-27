#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use std::time::Duration;

use crate::gateway_grpc_support::{
    GRPC, H2Server, STATUS_OK, Step, drain, end_of, ending_with, failure_of, frame,
    frame_with_flag, grpc_head, head_with, kind_of, ok_trailers, status_pairs, trailers_only,
};
use crate::gateway_streaming_support::{StubServer, UNLIMITED, sized_body, stream};
use crate::gateway_support::{Harness, platform};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    ExpectedRefusal, GatewayFailure, GatewayRequest, GrpcItem, GrpcRequest, GrpcStream, Method,
    RateLimitOutcome, TransportKind,
};
use forge_types::Secret;
use http::Version;
use rstest::rstest;
use tokio_util::sync::CancellationToken;

const PATH: &str = "/forge.test.Feed/Stream";
const CAP: u64 = 1024;
const HANG_GUARD: Duration = Duration::from_secs(10);
const SHORT_IDLE: Duration = Duration::from_millis(100);
const MAX_IDLE_ATTEMPTS: u32 = 6;
const TOKEN: &str = "tok-grpc-7f3a";
const LABEL: &str = "feed.stream";
const STATUS_INTERNAL: &str = "13";
const STATUS_PERMISSION_DENIED: &str = "7";
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_TEMPORARY_REDIRECT: u16 = 307;

fn call() -> GrpcRequest {
    GrpcRequest::new(PATH, b"request".to_vec(), CAP).read_idle(HANG_GUARD)
}

async fn served(steps: Vec<Step>) -> (H2Server, Harness) {
    let server = H2Server::serving(steps).await;
    let harness = Harness::new(&server.uri(), platform());
    (server, harness)
}

async fn open(harness: &Harness, request: GrpcRequest) -> GrpcStream {
    harness
        .gateway
        .open_grpc_stream(request, CancellationToken::new())
        .await
        .unwrap()
}

async fn items_of(steps: Vec<Step>) -> Vec<GrpcItem> {
    let (_server, harness) = served(steps).await;
    drain(&mut open(&harness, call()).await).await
}

fn message(bytes: &[u8]) -> GrpcItem {
    GrpcItem::Message(bytes.to_vec())
}

mod messages {
    use super::*;

    #[tokio::test]
    async fn arrive_in_order_then_single_end() {
        let (_server, harness) = served(vec![
            grpc_head(),
            Step::Data(frame(b"alpha")),
            Step::Data(frame(b"beta")),
            ok_trailers(),
        ])
        .await;
        let mut stream = open(&harness, call()).await;

        let items = drain(&mut stream).await;

        assert_eq!(
            items,
            vec![message(b"alpha"), message(b"beta"), GrpcItem::End(Ok(()))]
        );
        assert_eq!(stream.next().await, None);
    }

    #[tokio::test]
    async fn split_out_of_packed_data_frame_in_order() {
        let mut packed = frame(b"one");
        packed.extend(frame(b""));
        packed.extend(frame(b"three"));

        let items = items_of(vec![grpc_head(), Step::Data(packed), ok_trailers()]).await;

        assert_eq!(
            items,
            vec![
                message(b"one"),
                message(b""),
                message(b"three"),
                GrpcItem::End(Ok(()))
            ]
        );
    }

    #[tokio::test]
    async fn reassembled_across_data_frames() {
        let whole = frame(b"split-message");

        let items = items_of(vec![
            grpc_head(),
            Step::Data(whole[..3].to_vec()),
            Step::Data(whole[3..9].to_vec()),
            Step::Data(whole[9..].to_vec()),
            ok_trailers(),
        ])
        .await;

        assert_eq!(
            items,
            vec![message(b"split-message"), GrpcItem::End(Ok(()))]
        );
    }

    #[tokio::test]
    async fn absent_when_trailers_only_ok() {
        let items = items_of(vec![trailers_only(status_pairs(STATUS_OK))]).await;

        assert_eq!(items, vec![GrpcItem::End(Ok(()))]);
    }

    #[tokio::test]
    async fn delivered_exactly_at_cap() {
        let at_cap = vec![b'x'; usize::try_from(CAP).unwrap()];

        let items = items_of(vec![grpc_head(), Step::Data(frame(&at_cap)), ok_trailers()]).await;

        assert_eq!(
            items,
            vec![GrpcItem::Message(at_cap), GrpcItem::End(Ok(()))]
        );
    }

    #[tokio::test]
    async fn refused_before_payload_when_declared_one_over_cap() {
        let mut prefix = vec![0_u8];
        prefix.extend_from_slice(&u32::try_from(CAP + 1).unwrap().to_be_bytes());

        let items = items_of(vec![grpc_head(), Step::Data(prefix), Step::Hold]).await;

        assert_eq!(
            items,
            vec![GrpcItem::End(Err(GatewayFailure::ResponseTooLarge {
                cap: CAP
            }))]
        );
    }
}

mod protocol_failure {
    use super::*;

    #[rstest]
    #[case::compressed(1)]
    #[case::reserved(2)]
    #[case::high_bit(0x80)]
    #[tokio::test]
    async fn ends_stream_on_frame_flag(#[case] flag: u8) {
        let items = items_of(vec![
            grpc_head(),
            Step::Data(frame_with_flag(flag, b"payload")),
            ok_trailers(),
        ])
        .await;

        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(kind_of(&failure_of(&items)), TransportKind::Protocol);
    }

    #[rstest]
    #[case::finish(Step::Finish)]
    #[case::ok_trailers(ok_trailers())]
    #[tokio::test]
    async fn ends_stream_when_body_stops_inside_message(#[case] closing: Step) {
        let whole = frame(b"cut-short");

        let items = items_of(vec![grpc_head(), Step::Data(whole[..7].to_vec()), closing]).await;

        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(kind_of(&failure_of(&items)), TransportKind::Protocol);
    }

    #[rstest]
    #[case::finish(Step::Finish)]
    #[case::unrelated_trailers(Step::Trailers(vec![("x-trace", "1".to_owned())]))]
    #[tokio::test]
    async fn ends_stream_without_call_status(#[case] closing: Step) {
        let items = items_of(vec![grpc_head(), Step::Data(frame(b"kept")), closing]).await;

        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0], message(b"kept"));
        assert_eq!(kind_of(&failure_of(&items)), TransportKind::Protocol);
    }

    fn in_trailers(raw: &str) -> Vec<Step> {
        vec![grpc_head(), Step::Trailers(status_pairs(raw))]
    }

    fn in_headers(raw: &str) -> Vec<Step> {
        vec![trailers_only(status_pairs(raw))]
    }

    #[rstest]
    #[case::letters("abc")]
    #[case::negative("-1")]
    #[case::empty("")]
    #[case::u32_overflow("4294967296")]
    #[case::decimal("1.0")]
    #[tokio::test]
    async fn ends_stream_on_malformed_call_status(
        #[values(in_trailers, in_headers)] placement: fn(&str) -> Vec<Step>,
        #[case] raw: &str,
    ) {
        let items = items_of(placement(raw)).await;

        assert_eq!(kind_of(&failure_of(&items)), TransportKind::Protocol);
    }
}

mod read_idle {
    use super::*;

    #[tokio::test]
    async fn times_out_stalled_response_head() {
        let (_server, harness) = served(vec![Step::Hold]).await;

        let failure = harness
            .gateway
            .open_grpc_stream(call().read_idle(SHORT_IDLE), CancellationToken::new())
            .await
            .unwrap_err();

        assert_eq!(kind_of(&failure), TransportKind::Timeout);
    }

    #[tokio::test]
    async fn times_out_stalled_body() {
        let (_server, harness) = served(vec![grpc_head(), Step::Hold]).await;
        let mut budget = SHORT_IDLE;
        let mut attempts = 0;
        let mut stream = loop {
            attempts += 1;
            match harness
                .gateway
                .open_grpc_stream(call().read_idle(budget), CancellationToken::new())
                .await
            {
                Ok(stream) => break stream,
                Err(failure) if attempts < MAX_IDLE_ATTEMPTS => {
                    assert_eq!(kind_of(&failure), TransportKind::Timeout);
                    budget *= 2;
                }
                Err(failure) => panic!("the response head never arrived: {failure:?}"),
            }
        };

        let items = drain(&mut stream).await;

        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(kind_of(&failure_of(&items)), TransportKind::Timeout);
    }
}

mod cancel {
    use super::*;

    #[tokio::test]
    async fn while_opening_yields_cancelled_unreported() {
        let (server, harness) = served(vec![Step::Hold]).await;
        let cancel = CancellationToken::new();

        let (opened, ()) = tokio::join!(
            harness.gateway.open_grpc_stream(call(), cancel.clone()),
            async {
                server.request_arrived().await;
                cancel.cancel();
            }
        );

        assert_eq!(opened.unwrap_err(), GatewayFailure::Cancelled);
        assert!(harness.observer.seen().is_empty());
    }

    #[tokio::test]
    async fn while_reading_yields_cancelled_unreported() {
        let (_server, harness) = served(vec![grpc_head(), Step::Hold]).await;
        let cancel = CancellationToken::new();
        let mut stream = harness
            .gateway
            .open_grpc_stream(call(), cancel.clone())
            .await
            .unwrap();

        let (item, ()) = tokio::join!(stream.next(), async {
            tokio::task::yield_now().await;
            cancel.cancel();
        });

        assert_eq!(item, Some(GrpcItem::End(Err(GatewayFailure::Cancelled))));
        assert!(harness.observer.seen().is_empty());
    }
}

mod observer {
    use super::*;

    #[tokio::test]
    async fn sees_failed_end_once_with_call_context() {
        let (_server, harness) = served(ending_with(STATUS_INTERNAL)).await;
        let mut stream = open(&harness, call().label(LABEL)).await;

        let items = drain(&mut stream).await;
        assert_eq!(stream.next().await, None);

        let seen = harness.observer.seen();
        assert_eq!(seen.len(), 1, "{seen:?}");
        let (failure, context) = &seen[0];
        assert_eq!(*failure, failure_of(&items));
        assert_eq!((context.method, context.label), (Method::Post, Some(LABEL)));
    }

    #[tokio::test]
    async fn stays_silent_on_successful_call() {
        let (_server, harness) =
            served(vec![grpc_head(), Step::Data(frame(b"fine")), ok_trailers()]).await;

        let items = drain(&mut open(&harness, call()).await).await;

        assert_eq!(end_of(&items), Ok(()));
        assert!(harness.observer.seen().is_empty());
    }

    #[tokio::test]
    async fn stays_silent_on_expected_refusal() {
        let (_server, harness) = served(ending_with(STATUS_PERMISSION_DENIED)).await;
        let request = call().expect_refusal(ExpectedRefusal::status(HTTP_FORBIDDEN));

        let items = drain(&mut open(&harness, request).await).await;

        assert!(matches!(
            failure_of(&items),
            GatewayFailure::Forbidden { .. }
        ));
        assert!(harness.observer.seen().is_empty());
    }
}

mod request_head {
    use super::*;

    async fn sent_head() -> crate::gateway_grpc_support::Seen {
        let (server, harness) = served(ending_with(STATUS_OK)).await;
        let request = call()
            .bearer(Secret::new(TOKEN))
            .metadata("x-goog-request-params", "chat=abc");

        drain(&mut open(&harness, request).await).await;

        let mut seen = server.seen();
        assert_eq!(seen.len(), 1);
        seen.remove(0)
    }

    #[tokio::test]
    async fn uses_http2_post_to_method_path() {
        let head = sent_head().await;

        assert_eq!(
            (head.version, head.method.clone(), head.path.as_str()),
            (Version::HTTP_2, http::Method::POST, PATH)
        );
    }

    #[rstest]
    #[case::content_type("content-type", GRPC.to_owned())]
    #[case::te("te", "trailers".to_owned())]
    #[case::bearer("authorization", format!("Bearer {TOKEN}"))]
    #[case::metadata("x-goog-request-params", "chat=abc".to_owned())]
    #[tokio::test]
    async fn carries_header(#[case] name: &str, #[case] expected: String) {
        let head = sent_head().await;

        assert_eq!(head.header(name), Some(expected.as_str()));
    }
}

#[tokio::test]
async fn request_body_is_one_uncompressed_length_prefixed_message() {
    let (server, harness) = served(ending_with(STATUS_OK)).await;

    drain(
        &mut open(
            &harness,
            GrpcRequest::new(PATH, b"\x0a\x03abc".to_vec(), CAP),
        )
        .await,
    )
    .await;

    assert_eq!(server.seen()[0].body, b"\x00\x00\x00\x00\x05\x0a\x03abc");
}

#[tokio::test]
async fn redirect_answer_is_not_followed() {
    let server = H2Server::serving(vec![head_with(
        HTTP_TEMPORARY_REDIRECT,
        "text/plain",
        vec![("location", "/elsewhere".to_owned())],
        true,
    )])
    .await;
    let harness = Harness::new(&server.uri(), platform());

    let failure = harness
        .gateway
        .open_grpc_stream(call(), CancellationToken::new())
        .await
        .unwrap_err();

    assert!(
        matches!(
            failure,
            GatewayFailure::UnexpectedStatus {
                status: HTTP_TEMPORARY_REDIRECT,
                ..
            }
        ),
        "{failure:?}"
    );
    let paths: Vec<String> = server.seen().into_iter().map(|seen| seen.path).collect();
    assert_eq!(paths, vec![PATH.to_owned()]);
}

mod limiter {
    use super::*;

    #[tokio::test]
    async fn acquires_once_per_call_regardless_of_message_count() {
        let (_server, harness) = served(vec![
            grpc_head(),
            Step::Data(frame(b"1")),
            Step::Data(frame(b"2")),
            Step::Data(frame(b"3")),
            ok_trailers(),
        ])
        .await;

        let items = drain(&mut open(&harness, call()).await).await;

        assert_eq!(items.len(), 4);
        assert_eq!(harness.limiter.acquire_count(), 1);
    }

    const THROTTLED: Duration = Duration::from_secs(3);

    #[rstest]
    #[case::exhausted(RecordingRateLimiter::exhausted(), call(), None)]
    #[case::no_wait_throttled(
        RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled { wait_for: THROTTLED })),
        call().without_limiter_wait(),
        Some(THROTTLED)
    )]
    #[tokio::test]
    async fn denied_budget_fails_before_request_is_sent(
        #[case] limiter: RecordingRateLimiter,
        #[case] request: GrpcRequest,
        #[case] expected: Option<Duration>,
    ) {
        let server = H2Server::serving(ending_with(STATUS_OK)).await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);

        let failure = harness
            .gateway
            .open_grpc_stream(request, CancellationToken::new())
            .await
            .unwrap_err();

        assert_eq!(
            failure,
            GatewayFailure::BudgetExhausted {
                retry_after: expected
            }
        );
        assert!(server.seen().is_empty());
    }
}

mod debug_output {
    use super::*;

    const PAYLOAD: &str = "payload-SENSITIVE";

    fn sensitive_call() -> GrpcRequest {
        GrpcRequest::new(PATH, PAYLOAD.as_bytes().to_vec(), CAP)
            .bearer(Secret::new(TOKEN))
            .read_idle(HANG_GUARD)
    }

    #[rstest]
    #[case::bearer(TOKEN)]
    #[case::message_bytes(PAYLOAD)]
    fn request_omits_secret(#[case] secret: &str) {
        let shown = format!("{:?}", sensitive_call());

        assert!(!shown.contains(secret), "{shown}");
    }

    #[rstest]
    #[case::bearer(TOKEN)]
    #[case::message_bytes(PAYLOAD)]
    #[tokio::test]
    async fn stream_omits_secret(#[case] secret: &str) {
        let (_server, harness) = served(vec![grpc_head(), Step::Hold]).await;

        let stream = open(&harness, sensitive_call()).await;
        let shown = format!("{stream:?}");

        assert!(!shown.contains(secret), "{shown}");
    }
}

#[tokio::test]
async fn plain_calls_stay_on_http1_after_grpc_call_on_same_gateway() {
    let server = StubServer::serving(sized_body(&[b"plain"])).await;
    let harness = Harness::new(&server.uri(), platform());
    let grpc = harness
        .gateway
        .open_grpc_stream(call(), CancellationToken::new())
        .await;
    assert!(grpc.is_err());

    harness.ok(GatewayRequest::get("plain")).await;
    stream(&harness.gateway, GatewayRequest::get("plain"), UNLIMITED)
        .await
        .response();

    let heads = server.heads();
    assert!(heads.iter().any(|head| head.starts_with("PRI * HTTP/2.0")));
    let plain: Vec<&String> = heads
        .iter()
        .filter(|head| !head.starts_with("PRI "))
        .collect();
    assert_eq!(plain.len(), 2, "{heads:?}");
    for head in plain {
        assert!(head.starts_with("GET /plain HTTP/1.1\r\n"), "{head}");
    }
}
