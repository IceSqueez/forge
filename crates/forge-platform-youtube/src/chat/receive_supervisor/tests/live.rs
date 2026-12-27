use forge_events::test_support::NullPublisher;
use forge_storage::test_support::MemoryCredentials;
use time::OffsetDateTime;

use super::*;
use crate::account::credentials::{YOUTUBE_CREDENTIAL_ID, YouTubeCredentials};
use crate::account::credentials_manager::YouTubeCredentialsManager;
use crate::api::quota_state::SharedQuota;
use crate::chat::chat_platform::token_source;
use crate::endpoints_test_support::{
    GrpcStep, GrpcStub, StubReply, StubServer, UNREACHABLE_HTTP, data_api_at, data_api_charging,
    data_api_streaming, exhaust_quota, grpc_head, grpc_status, grpc_trailers_only, oauth_client_at,
    wait_until,
};

const STALE_ACCESS: &str = "ya29.stale-access";
const FRESH_ACCESS: &str = "ya29.fresh-access";
const TOKEN_PATH: &str = "/token";
const MESSAGES_PATH: &str = "/liveChat/messages";
const UNAUTHENTICATED: &str = "16";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Polled {
    Page,
    Quota,
    Rate(Duration),
    LocalThrottle(Duration),
    Unauthorized,
    ChatEnded,
    Transport,
    Other,
}

fn polled(outcome: &Result<ChatMessagesResponse, StreamOutcome>) -> Polled {
    match outcome {
        Ok(_) => Polled::Page,
        Err(StreamOutcome::QuotaExhausted) => Polled::Quota,
        Err(StreamOutcome::RateLimited { retry_after }) => Polled::Rate(*retry_after),
        Err(StreamOutcome::LocallyThrottled { retry_after }) => Polled::LocalThrottle(*retry_after),
        Err(StreamOutcome::Unauthorized) => Polled::Unauthorized,
        Err(StreamOutcome::ChatEnded) => Polled::ChatEnded,
        Err(StreamOutcome::Transport(_)) => Polled::Transport,
        Err(_) => Polled::Other,
    }
}

fn fixed_token() -> TokenSource {
    Arc::new(|| Box::pin(async { Ok(STALE_ACCESS.to_owned()) }))
}

fn google_refusal(status: reqwest::StatusCode, reason: &str) -> StubReply {
    StubReply::json(
        status.as_u16(),
        &json!({ "error": { "code": status.as_u16(), "errors": [{ "reason": reason }] } }),
    )
}

async fn poll_through(api: YouTubeDataApi, tokens: TokenSource) -> Polled {
    let outcome = LiveTransports::new(api, tokens)
        .poll_page(CHAT, None, &CancellationToken::new())
        .await;
    polled(&outcome)
}

fn stored(access: &str) -> String {
    serde_json::to_string(&YouTubeCredentials {
        access_token: forge_types::OAuthToken::new(access),
        refresh_token: forge_types::OAuthToken::new("1//refresh"),
        client_id: "client".to_owned(),
        channel_id: "UCbroadcaster".to_owned(),
        channel_title: "Broadcaster".to_owned(),
        channel_handle: None,
        expires_at: OffsetDateTime::now_utc() + time::Duration::hours(1),
    })
    .unwrap()
}

mod poll {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::page(StubReply::ok(&json!({ "items": [], "nextPageToken": "p-1" })), Polled::Page)]
    #[case::unauthorized(
        StubReply::status(reqwest::StatusCode::UNAUTHORIZED.as_u16()),
        Polled::Unauthorized
    )]
    #[case::throttled(
        StubReply::status(reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16()).header("retry-after", "7"),
        Polled::Rate(Duration::from_secs(7))
    )]
    #[case::chat_ended(
        google_refusal(reqwest::StatusCode::FORBIDDEN, "liveChatEnded"),
        Polled::ChatEnded
    )]
    #[case::server_error(
        StubReply::status(reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16()),
        Polled::Transport
    )]
    #[case::quota(
        google_refusal(reqwest::StatusCode::FORBIDDEN, "quotaExceeded"),
        Polled::Quota
    )]
    #[tokio::test]
    async fn maps_answer_to_receive_outcome(#[case] reply: StubReply, #[case] expected: Polled) {
        let server = StubServer::start().await;
        server.reply_always(MESSAGES_PATH, reply);

        let outcome = poll_through(data_api_at(&server.uri()), fixed_token()).await;

        assert_eq!(outcome, expected);
    }

    #[rstest]
    #[case::within_gateway_wait_budget(2, Duration::ZERO)]
    #[case::beyond_gateway_wait_budget(3_600, DEFAULT_RETRY_AFTER)]
    #[tokio::test]
    async fn refuses_locally_with_remaining_cooldown(
        #[case] cooldown_secs: u64,
        #[case] at_least: Duration,
    ) {
        let cooldown = Duration::from_secs(cooldown_secs);
        let server = StubServer::start().await;
        server.reply_times(
            MESSAGES_PATH,
            StubReply::status(reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16())
                .header("retry-after", &cooldown_secs.to_string()),
            1,
        );
        server.reply_always(
            MESSAGES_PATH,
            StubReply::ok(&json!({ "items": [], "nextPageToken": "p-1" })),
        );
        let transports = LiveTransports::new(data_api_at(&server.uri()), fixed_token());
        let cancel = CancellationToken::new();
        let throttled = polled(&transports.poll_page(CHAT, None, &cancel).await);
        assert_eq!(throttled, Polled::Rate(cooldown));

        let refused = polled(&transports.poll_page(CHAT, None, &cancel).await);

        assert!(
            matches!(refused, Polled::LocalThrottle(wait) if wait > at_least && wait <= cooldown),
            "{refused:?}"
        );
        assert_eq!(server.request_count(MESSAGES_PATH), 1);
    }

    #[tokio::test]
    async fn waits_for_limiter_when_token_is_refused() {
        let budget_refused: TokenSource =
            Arc::new(|| Box::pin(async { Err(PlatformError::RateLimitExhausted) }));

        let outcome = poll_through(data_api_at(UNREACHABLE_HTTP), budget_refused).await;

        assert_eq!(outcome, Polled::LocalThrottle(DEFAULT_RETRY_AFTER));
    }

    #[tokio::test]
    async fn sends_nothing_without_access_token() {
        let refusing: TokenSource = Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::ReauthRequired {
                    platform: "youtube".to_owned(),
                })
            })
        });
        let server = StubServer::start().await;
        server.reply_always(MESSAGES_PATH, StubReply::ok(&json!({ "items": [] })));

        let outcome = poll_through(
            data_api_charging(&server.uri(), SharedQuota::default()),
            refusing,
        )
        .await;

        assert_eq!(
            (outcome, server.request_count(MESSAGES_PATH)),
            (Polled::Transport, 0)
        );
    }

    #[tokio::test]
    async fn sends_nothing_without_quota() {
        let spent = SharedQuota::default();
        exhaust_quota(&spent).await;
        let server = StubServer::start().await;
        server.reply_always(MESSAGES_PATH, StubReply::ok(&json!({ "items": [] })));

        let outcome = poll_through(data_api_charging(&server.uri(), spent), fixed_token()).await;

        assert_eq!(
            (outcome, server.request_count(MESSAGES_PATH)),
            (Polled::Quota, 0)
        );
    }
}

mod stream {
    use super::*;

    #[tokio::test]
    async fn reopens_with_refreshed_token_when_unauthorized() {
        let oauth = StubServer::start().await;
        oauth.reply_always(
            TOKEN_PATH,
            StubReply::ok(&json!({
                "access_token": FRESH_ACCESS,
                "expires_in": 3599,
                "token_type": "Bearer"
            })),
        );
        let stale_bearer = format!("Bearer {STALE_ACCESS}");
        let grpc = GrpcStub::scripted(move |seen| {
            if seen.header("authorization") == Some(stale_bearer.as_str()) {
                vec![grpc_trailers_only(grpc_status(UNAUTHENTICATED))]
            } else {
                vec![grpc_head(), GrpcStep::Hold]
            }
        })
        .await;
        let manager = Arc::new(YouTubeCredentialsManager::new(
            Arc::new(MemoryCredentials::holding(
                YOUTUBE_CREDENTIAL_ID,
                &stored(STALE_ACCESS),
            )),
            oauth_client_at(&oauth.uri()),
            unreachable_data_api(),
        ));
        let api = data_api_streaming(
            UNREACHABLE_HTTP,
            &grpc.uri(),
            SharedQuota::default(),
            Arc::new(NullPublisher),
        );
        let mut supervisor = ReceiveSupervisor::new(
            LiveTransports::new(api, token_source(manager)),
            ReceiveTimings::DEFAULT,
            TransportModeSink::new(watch::channel(ChatTransportMode::Streaming).0),
        );
        let mut rig = rig();
        let cancel = rig.cancel.clone();
        let opens = grpc.seen_counter();

        let (_, reopened) = tokio::join!(rig.receive(&mut supervisor), async {
            let reopened = wait_until(|| opens() >= 2).await;
            cancel.cancel();
            reopened
        });

        let seen = grpc.seen();
        assert!(reopened);
        assert_eq!(
            seen[1].header("authorization"),
            Some(format!("Bearer {FRESH_ACCESS}").as_str())
        );
    }
}
