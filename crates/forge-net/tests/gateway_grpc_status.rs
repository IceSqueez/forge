#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures assert directly"
)]

use std::time::Duration;

use crate::gateway_grpc_support::{
    GRPC, GRPC_DETAILS, GRPC_MESSAGE, H2Server, Pairs, Seen, Step, details_bin, drain, end_of,
    error_info, failure_of, grpc_head, head_with, kind_of, padded_details_bin, retry_info,
    status_pairs, status_proto, trailers_only,
};
use crate::gateway_support::{Harness, PLATFORM_NO_HINT_WAIT, platform};
use forge_net::{
    BodyExcerpt, GatewayFailure, GrpcItem, GrpcRequest, MAX_REMOTE_COOLDOWN, ThrottleScope,
    TransportKind,
};
use forge_types::Secret;
use rstest::rstest;
use tokio_util::sync::CancellationToken;

const PATH: &str = "/forge.test.Feed/Stream";
const CAP: u64 = 1024;
const HANG_GUARD: Duration = Duration::from_secs(10);
const TOKEN: &str = "tok-grpc-7f3a";
const RESOURCE_EXHAUSTED: &str = "8";
const PERMISSION_DENIED: &str = "7";
const UNAVAILABLE: &str = "14";
const RETRY_AFTER: &str = "retry-after";
const TRAILERS: &str = "trailers";
const HEADERS: &str = "headers";

#[derive(Debug, PartialEq)]
enum Outcome {
    Clean,
    Failed(GatewayFailure),
    Transport(TransportKind),
}

fn outcome_of(end: Result<(), GatewayFailure>) -> Outcome {
    match end {
        Ok(()) => Outcome::Clean,
        Err(GatewayFailure::Transport(transport)) => Outcome::Transport(transport.kind()),
        Err(failure) => Outcome::Failed(failure),
    }
}

fn plain(status: u16) -> Outcome {
    let excerpt = BodyExcerpt::default();
    Outcome::Failed(match status {
        401 => GatewayFailure::Unauthorized { excerpt },
        403 => GatewayFailure::Forbidden { excerpt },
        404 => GatewayFailure::NotFound { excerpt },
        status if status < 500 => GatewayFailure::ClientRejected { status, excerpt },
        status => GatewayFailure::ServerError { status, excerpt },
    })
}

fn call() -> GrpcRequest {
    GrpcRequest::new(PATH, b"request".to_vec(), CAP).read_idle(HANG_GUARD)
}

async fn end_with(request: GrpcRequest, steps: Vec<Step>) -> (Harness, Vec<GrpcItem>) {
    let server = H2Server::serving(steps).await;
    let harness = Harness::new(&server.uri(), platform());
    let mut stream = harness
        .gateway
        .open_grpc_stream(request, CancellationToken::new())
        .await
        .unwrap();
    let items = drain(&mut stream).await;
    (harness, items)
}

async fn failure_with(request: GrpcRequest, trailers: Pairs) -> GatewayFailure {
    let (_harness, items) = end_with(request, vec![grpc_head(), Step::Trailers(trailers)]).await;
    failure_of(&items)
}

fn exhausted_with(extra: Pairs) -> Pairs {
    let mut pairs = status_pairs(RESOURCE_EXHAUSTED);
    pairs.extend(extra);
    pairs
}

fn rate_limited(failure: &GatewayFailure) -> (Duration, Option<String>) {
    match failure {
        GatewayFailure::RateLimited {
            status: 429,
            retry_after,
            scope: ThrottleScope::Bucket,
            excerpt,
        } => (*retry_after, excerpt.reason().map(str::to_owned)),
        other => panic!("expected a bucket rate limit, got {other:?}"),
    }
}

fn steps_for(seen: &Seen) -> Vec<Step> {
    let mut parts = seen.path.rsplit('/');
    let code = parts.next().unwrap().to_owned();
    match parts.next() {
        Some(TRAILERS) => vec![grpc_head(), Step::Trailers(status_pairs(&code))],
        Some(HEADERS) => vec![trailers_only(status_pairs(&code))],
        other => panic!("unexpected placement {other:?}"),
    }
}

async fn open_failure(steps: Vec<Step>) -> GatewayFailure {
    let server = H2Server::serving(steps).await;
    let harness = Harness::new(&server.uri(), platform());
    harness
        .gateway
        .open_grpc_stream(call().bearer(Secret::new(TOKEN)), CancellationToken::new())
        .await
        .unwrap_err()
}

fn exhausted_outcome() -> Outcome {
    Outcome::Failed(GatewayFailure::RateLimited {
        status: 429,
        retry_after: PLATFORM_NO_HINT_WAIT,
        scope: ThrottleScope::Bucket,
        excerpt: BodyExcerpt::default(),
    })
}

fn unimplemented_outcome() -> Outcome {
    Outcome::Failed(GatewayFailure::ProtocolNotOffered {
        excerpt: BodyExcerpt::default(),
    })
}

#[rstest]
#[case::ok(0, Outcome::Clean)]
#[case::cancelled(1, Outcome::Transport(TransportKind::Other))]
#[case::unknown(2, plain(500))]
#[case::invalid_argument(3, plain(400))]
#[case::deadline_exceeded(4, Outcome::Transport(TransportKind::Timeout))]
#[case::not_found(5, plain(404))]
#[case::already_exists(6, plain(409))]
#[case::permission_denied(7, plain(403))]
#[case::resource_exhausted(8, exhausted_outcome())]
#[case::failed_precondition(9, plain(400))]
#[case::aborted(10, plain(409))]
#[case::out_of_range(11, plain(400))]
#[case::unimplemented(12, unimplemented_outcome())]
#[case::internal(13, plain(500))]
#[case::unavailable(14, Outcome::Transport(TransportKind::Other))]
#[case::data_loss(15, plain(500))]
#[case::unauthenticated(16, plain(401))]
#[case::undefined_17(17, plain(500))]
#[case::undefined_99(99, plain(500))]
#[tokio::test]
async fn maps_call_status(
    #[values(TRAILERS, HEADERS)] placement: &str,
    #[case] code: u32,
    #[case] expected: Outcome,
) {
    let server = H2Server::scripted(steps_for).await;
    let harness = Harness::new(&server.uri(), platform());
    let request = GrpcRequest::new(format!("/codes/{placement}/{code}"), Vec::new(), CAP)
        .read_idle(HANG_GUARD);
    let mut stream = harness
        .gateway
        .open_grpc_stream(request, CancellationToken::new())
        .await
        .unwrap();

    let items = drain(&mut stream).await;

    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(outcome_of(end_of(&items)), expected);
}

mod excerpt {
    use super::*;

    #[tokio::test]
    async fn percent_decodes_message_before_masking() {
        let request = call().bearer(Secret::new(TOKEN));
        let mut trailers = status_pairs(PERMISSION_DENIED);
        trailers.push((
            GRPC_MESSAGE,
            "token%20tok%2Dgrpc%2D7f3a%20refused%20%E2%9C%93".to_owned(),
        ));

        let failure = failure_with(request, trailers).await;

        assert_eq!(
            failure.excerpt().unwrap().as_str(),
            "token *** refused \u{2713}"
        );
    }

    #[rstest]
    #[case::grpc_message_preferred(Some("from%20header"), "from header")]
    #[case::details_message_fallback(None, "from details")]
    #[tokio::test]
    async fn reads_message_source(#[case] message: Option<&str>, #[case] expected: &str) {
        let details = details_bin(&status_proto(Some("from details"), &[]));
        let mut trailers = status_pairs(PERMISSION_DENIED);
        trailers.push((GRPC_DETAILS, details));
        if let Some(message) = message {
            trailers.push((GRPC_MESSAGE, message.to_owned()));
        }

        let failure = failure_with(call(), trailers).await;

        assert_eq!(failure.excerpt().unwrap().as_str(), expected);
    }

    #[tokio::test]
    async fn masks_bearer_in_details_message() {
        let details = details_bin(&status_proto(Some("bad token tok-grpc-7f3a"), &[]));
        let mut trailers = status_pairs(PERMISSION_DENIED);
        trailers.push((GRPC_DETAILS, details));

        let failure = failure_with(call().bearer(Secret::new(TOKEN)), trailers).await;

        assert_eq!(failure.excerpt().unwrap().as_str(), "bad token ***");
    }

    #[rstest]
    fn padded_fixture_carries_base64_padding(
        #[values("quotaExceeded", "rateLimitExceeded")] reason: &str,
    ) {
        let padded = padded_details_bin(&status_proto(Some("quota"), &[error_info(reason)]));
        assert!(padded.ends_with('='), "{padded}");
    }

    #[rstest]
    #[tokio::test]
    async fn carries_quota_reason(
        #[values("quotaExceeded", "rateLimitExceeded")] reason: &str,
        #[values(padded_details_bin, details_bin)] encode: fn(&[u8]) -> String,
    ) {
        let status = status_proto(Some("quota"), &[error_info(reason)]);

        let failure = failure_with(
            call(),
            exhausted_with(vec![(GRPC_DETAILS, encode(&status))]),
        )
        .await;

        assert_eq!(rate_limited(&failure).1.as_deref(), Some(reason));
    }

    #[rstest]
    #[case::invalid_characters("quota exceeded")]
    #[case::carries_secret("quota.tokgrpc7f3a")]
    #[tokio::test]
    async fn drops_unusable_reason(#[case] reason: &str) {
        let details = details_bin(&status_proto(None, &[error_info(reason)]));
        let request = call().bearer(Secret::new("tokgrpc7f3a"));

        let failure = failure_with(request, exhausted_with(vec![(GRPC_DETAILS, details)])).await;

        assert_eq!(rate_limited(&failure).1, None);
    }
}

mod retry_hint {
    use super::*;

    fn retry_details() -> String {
        details_bin(&status_proto(None, &[retry_info(7, 500_000_000)]))
    }

    #[rstest]
    #[case::retry_info_first(
        vec![(GRPC_DETAILS, retry_details()), (RETRY_AFTER, "30".to_owned())],
        Duration::from_millis(7_500)
    )]
    #[case::retry_after_second(vec![(RETRY_AFTER, "30".to_owned())], Duration::from_secs(30))]
    #[case::profile_default_last(Vec::new(), PLATFORM_NO_HINT_WAIT)]
    #[tokio::test]
    async fn follows_precedence(#[case] extra: Pairs, #[case] expected: Duration) {
        let failure = failure_with(call(), exhausted_with(extra)).await;

        assert_eq!(rate_limited(&failure).0, expected);
    }

    #[tokio::test]
    async fn caps_retry_info_at_cooldown_ceiling() {
        let details = details_bin(&status_proto(None, &[retry_info(10_000_000, 0)]));

        let failure = failure_with(call(), exhausted_with(vec![(GRPC_DETAILS, details)])).await;

        assert_eq!(rate_limited(&failure).0, MAX_REMOTE_COOLDOWN);
    }

    fn truncated_status() -> String {
        let whole = status_proto(None, &[error_info("quotaExceeded"), retry_info(9, 0)]);
        details_bin(&whole[..whole.len() - 3])
    }

    #[rstest]
    #[case::not_base64("%%not-base64%%".to_owned())]
    #[case::truncated_status(truncated_status())]
    #[case::group_wire_type(details_bin(&[0x0b, 0x01]))]
    #[tokio::test]
    async fn ignores_unreadable_details(#[case] encoded: String) {
        let extra = vec![
            (GRPC_DETAILS, encoded),
            (GRPC_MESSAGE, "slow down".to_owned()),
        ];

        let failure = failure_with(call(), exhausted_with(extra)).await;

        assert_eq!(rate_limited(&failure), (PLATFORM_NO_HINT_WAIT, None));
        assert_eq!(failure.excerpt().unwrap().as_str(), "slow down");
    }
}

#[tokio::test]
async fn resource_exhausted_leaves_limiter_to_caller() {
    let details = details_bin(&status_proto(None, &[retry_info(12, 0)]));
    let (harness, items) = end_with(
        call(),
        vec![
            grpc_head(),
            Step::Trailers(exhausted_with(vec![(GRPC_DETAILS, details)])),
        ],
    )
    .await;

    assert_eq!(rate_limited(&failure_of(&items)).0, Duration::from_secs(12));
    assert_eq!(harness.limiter.observed_throttles(), Vec::<Duration>::new());
}

mod protocol_not_offered {
    use super::*;

    #[rstest]
    #[case::html(200, "text/html")]
    #[case::grpc_web(200, "application/grpc-web")]
    #[case::grpcx(200, "application/grpcx")]
    #[case::not_found_plain(404, "text/plain")]
    #[case::not_found_grpc(404, GRPC)]
    #[tokio::test]
    async fn detected_from_answer(#[case] status: u16, #[case] content_type: &str) {
        let failure = open_failure(vec![
            head_with(status, content_type, Vec::new(), false),
            Step::Data(b"<html>not here</html>".to_vec()),
            Step::Finish,
        ])
        .await;

        assert!(
            matches!(failure, GatewayFailure::ProtocolNotOffered { .. }),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn excerpt_masks_bearer() {
        let failure = open_failure(vec![
            head_with(200, "text/html", Vec::new(), false),
            Step::Data(format!("<p>sign in {TOKEN}</p>").into_bytes()),
            Step::Finish,
        ])
        .await;

        assert_eq!(failure.excerpt().unwrap().as_str(), "<p>sign in ***</p>");
    }
}

#[rstest]
#[case::proto_suffix("application/grpc+proto")]
#[case::charset_param("application/grpc;charset=utf-8")]
#[case::mixed_case("Application/GRPC")]
#[tokio::test]
async fn accepts_content_type_variant(#[case] content_type: &str) {
    let (_harness, items) = end_with(
        call(),
        vec![
            head_with(200, content_type, Vec::new(), false),
            Step::Trailers(status_pairs("0")),
        ],
    )
    .await;

    assert_eq!(end_of(&items), Ok(()));
}

mod non_grpc_refusal {
    use super::*;

    #[rstest]
    #[case::unauthorized(401)]
    #[case::forbidden(403)]
    #[case::unavailable(503)]
    #[tokio::test]
    async fn maps_like_plain_http(#[case] status: u16) {
        let failure = open_failure(vec![head_with(status, "text/plain", Vec::new(), true)]).await;

        assert_eq!(Outcome::Failed(failure), plain(status));
    }

    #[tokio::test]
    async fn throttle_maps_to_rate_limited() {
        let throttled = open_failure(vec![head_with(
            429,
            "text/plain",
            vec![(RETRY_AFTER, "4".to_owned())],
            true,
        )])
        .await;

        assert!(
            matches!(
                throttled,
                GatewayFailure::RateLimited {
                    status: 429,
                    retry_after,
                    ..
                } if retry_after == Duration::from_secs(4)
            ),
            "{throttled:?}"
        );
    }
}

#[tokio::test]
async fn reads_grpc_status_on_non_ok_http() {
    let (_harness, items) = end_with(
        call(),
        vec![head_with(503, GRPC, status_pairs(UNAVAILABLE), true)],
    )
    .await;

    assert_eq!(kind_of(&failure_of(&items)), TransportKind::Other);
}
