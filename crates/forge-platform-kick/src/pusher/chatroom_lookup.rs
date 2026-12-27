use forge_types::RecoverMutex;
use std::sync::Mutex;

use forge_net::{Gateway, GatewayFailure, GatewayRequest};
use serde::Deserialize;
use tokio::time::Instant;
use tracing::debug;

use crate::gateway::CHANNEL_INFO_REFRESH_INTERVAL;
use crate::pusher::error::KickError;

const CHANNELS_PATH: &str = "/channels";
const CHANNEL_LABEL: &str = "/channels/{slug}";
const ERROR_BODY_LIMIT: usize = 200;
pub(crate) const USER_AGENT_HEADER: &str = "User-Agent";
pub(crate) const USER_AGENT: &str = concat!(
    "forge/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/IceSqueez/forge)"
);

#[derive(Debug, Clone)]
pub struct KickChannelInfo {
    pub channel_id: u64,
    pub chatroom_id: u64,
}

struct CachedChannelInfo {
    slug: String,
    info: KickChannelInfo,
    fetched_at: Instant,
}

pub struct ChannelInfoFetcher {
    gateway: Gateway,
    cached: Mutex<Option<CachedChannelInfo>>,
}

impl ChannelInfoFetcher {
    pub fn new(gateway: Gateway) -> Self {
        Self {
            gateway,
            cached: Mutex::new(None),
        }
    }

    pub async fn fetch(&self, slug: &str) -> Result<KickChannelInfo, KickError> {
        if let Some(info) = self.fresh(slug) {
            return Ok(info);
        }
        let info = self.request(slug).await?;
        *self.cached.lock_recover() = Some(CachedChannelInfo {
            slug: slug.to_owned(),
            info: info.clone(),
            fetched_at: Instant::now(),
        });
        Ok(info)
    }

    fn fresh(&self, slug: &str) -> Option<KickChannelInfo> {
        let cached = self.cached.lock_recover();
        cached
            .as_ref()
            .filter(|entry| {
                entry.slug == slug && entry.fetched_at.elapsed() < CHANNEL_INFO_REFRESH_INTERVAL
            })
            .map(|entry| entry.info.clone())
    }

    async fn request(&self, slug: &str) -> Result<KickChannelInfo, KickError> {
        let request = GatewayRequest::get(format!("{CHANNELS_PATH}/{slug}"))
            .header(USER_AGENT_HEADER, USER_AGENT)
            .label(CHANNEL_LABEL);
        let response = self
            .gateway
            .send(request)
            .await
            .map_err(|failure| channel_info_error(slug, failure))?;

        let body: ChannelResponse =
            response
                .json()
                .map_err(|e| KickError::ChannelInfoUnavailable {
                    slug: slug.to_owned(),
                    reason: format!("failed to parse channel response: {e}"),
                })?;

        let chatroom_id = body.chatroom.as_ref().and_then(|c| c.id).ok_or_else(|| {
            KickError::ChatroomIdNotFound {
                slug: slug.to_owned(),
            }
        })?;

        let channel_id = body.id.ok_or_else(|| KickError::ChannelIdNotFound {
            slug: slug.to_owned(),
        })?;

        debug!(channel_id, chatroom_id, "channel info fetched");

        Ok(KickChannelInfo {
            channel_id,
            chatroom_id,
        })
    }
}

fn channel_info_error(slug: &str, failure: GatewayFailure) -> KickError {
    match (failure.status(), failure.excerpt()) {
        (Some(status), Some(excerpt)) => KickError::Http {
            status,
            body: bounded_body(excerpt.as_str()),
        },
        _ => KickError::ChannelInfoUnavailable {
            slug: slug.to_owned(),
            reason: failure.to_string(),
        },
    }
}

fn bounded_body(body: &str) -> String {
    match body.char_indices().nth(ERROR_BODY_LIMIT) {
        Some((end, _)) => body[..end].to_owned(),
        None => body.to_owned(),
    }
}

#[derive(Deserialize)]
struct ChannelResponse {
    id: Option<u64>,
    chatroom: Option<ChatroomField>,
}

#[derive(Deserialize)]
struct ChatroomField {
    id: Option<u64>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_net::{RateLimiter, TokenBucketRateLimiter};
    use rstest::rstest;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::gateway::{KICK_CHANNEL_INFO_BUDGET_CAPACITY, KICK_CHANNEL_INFO_BUDGET_WINDOW};
    use crate::test_support::{channel_info_at, gateway_waiting_at_most};

    const SLUG: &str = "streamer_slug";
    const SLUG_PATH: &str = "/channels/streamer_slug";
    const SHORT_THROTTLE_WAIT: Duration = Duration::from_millis(50);

    fn live_channel() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
            "id": 678,
            "chatroom": { "id": 12345 },
            "livestream": { "viewer_count": 500, "session_title": "Playing games" }
        }))
    }

    async fn server_replying(template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(SLUG_PATH))
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    mod fetch {
        use super::*;

        #[tokio::test]
        async fn reads_channel_id_with_chatroom_id() {
            let server = server_replying(live_channel()).await;

            let info = channel_info_at(&server.uri()).fetch(SLUG).await.unwrap();

            assert_eq!((info.channel_id, info.chatroom_id), (678, 12345));
        }

        #[rstest]
        #[case::missing_channel_id(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                "chatroom": { "id": 12345 },
                "livestream": null
            })),
            |err: &KickError| matches!(err, KickError::ChannelIdNotFound { slug } if slug == SLUG)
        )]
        #[case::missing_chatroom(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                "chatroom": null,
                "livestream": null
            })),
            |err: &KickError| matches!(err, KickError::ChatroomIdNotFound { .. })
        )]
        #[case::undecodable(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("<html>"),
            |err: &KickError| matches!(err, KickError::ChannelInfoUnavailable { slug, .. } if slug == SLUG)
        )]
        #[tokio::test]
        async fn maps_success_body_to_error(
            #[case] reply: ResponseTemplate,
            #[case] expected: fn(&KickError) -> bool,
        ) {
            let server = server_replying(reply).await;

            let err = channel_info_at(&server.uri())
                .fetch(SLUG)
                .await
                .unwrap_err();

            assert!(expected(&err), "{err:?}");
        }

        #[tokio::test]
        async fn sends_project_user_agent() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path(SLUG_PATH))
                .and(header("user-agent", USER_AGENT))
                .respond_with(live_channel())
                .expect(1)
                .mount(&server)
                .await;

            let result = channel_info_at(&server.uri()).fetch(SLUG).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn maps_error_status_to_http() {
            let server = server_replying(
                ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND).set_body_string("not found"),
            )
            .await;

            let err = channel_info_at(&server.uri())
                .fetch(SLUG)
                .await
                .unwrap_err();

            assert!(
                matches!(err, KickError::Http { status: 404, .. }),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn bounds_error_body() {
            let server = server_replying(
                ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
                    .set_body_string(format!("<html>{}</html>", "x".repeat(5_000))),
            )
            .await;

            let err = channel_info_at(&server.uri())
                .fetch(SLUG)
                .await
                .unwrap_err();

            let KickError::Http { status, body } = err else {
                panic!("expected an Http error, got {err:?}");
            };
            assert_eq!((status, body.chars().count()), (403, ERROR_BODY_LIMIT));
        }

        #[tokio::test]
        async fn maps_transport_failure_to_unavailable_without_url() {
            let err = channel_info_at("http://127.0.0.1:0")
                .fetch(SLUG)
                .await
                .unwrap_err();

            let KickError::ChannelInfoUnavailable { reason, .. } = err else {
                panic!("expected ChannelInfoUnavailable, got {err:?}");
            };
            assert!(!reason.contains("127.0.0.1"), "url leaked into {reason:?}");
        }
    }

    mod bounded_body {
        use super::*;

        #[rstest]
        #[case::short("short".to_owned())]
        #[case::at_limit("a".repeat(ERROR_BODY_LIMIT))]
        #[case::over_limit("a".repeat(ERROR_BODY_LIMIT + 1))]
        #[case::four_byte_chars("\u{1f600}".repeat(ERROR_BODY_LIMIT * 2))]
        #[case::two_byte_chars("\u{456}".repeat(ERROR_BODY_LIMIT - 1))]
        fn cuts_at_char_limit_without_splitting_char(#[case] body: String) {
            let bounded = super::super::bounded_body(&body);
            assert_eq!(
                (bounded.chars().count(), body.starts_with(&bounded)),
                (body.chars().count().min(ERROR_BODY_LIMIT), true)
            );
        }
    }

    mod cache {
        use super::*;

        #[tokio::test]
        async fn serves_success_until_refresh_interval() {
            let server = server_replying(live_channel()).await;
            let fetcher = channel_info_at(&server.uri());
            fetcher.fetch(SLUG).await.unwrap();
            let cached = fetcher.fetch(SLUG).await.unwrap();
            let after_cached = request_count(&server).await;
            age_the_cached_entry_by(&fetcher, CHANNEL_INFO_REFRESH_INTERVAL);

            fetcher.fetch(SLUG).await.unwrap();

            assert_eq!(
                (
                    cached.chatroom_id,
                    after_cached,
                    request_count(&server).await
                ),
                (12345, 1, 2)
            );
        }

        fn age_the_cached_entry_by(fetcher: &ChannelInfoFetcher, age: Duration) {
            let mut cached = fetcher.cached.lock().unwrap();
            let entry = cached.as_mut().unwrap();
            entry.fetched_at = entry.fetched_at.checked_sub(age).unwrap();
        }

        #[tokio::test]
        async fn is_keyed_by_slug() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(live_channel())
                .mount(&server)
                .await;
            let fetcher = channel_info_at(&server.uri());

            fetcher.fetch(SLUG).await.unwrap();
            fetcher.fetch("other_slug").await.unwrap();

            let paths: Vec<String> = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|request| request.url.path().to_owned())
                .collect();
            assert_eq!(paths, vec![SLUG_PATH, "/channels/other_slug"]);
        }

        #[tokio::test]
        async fn skips_failures() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path(SLUG_PATH))
                .respond_with(ResponseTemplate::new(
                    reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                ))
                .up_to_n_times(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path(SLUG_PATH))
                .respond_with(live_channel())
                .mount(&server)
                .await;
            let fetcher = channel_info_at(&server.uri());

            let first = fetcher.fetch(SLUG).await;
            let second = fetcher.fetch(SLUG).await;

            assert!(
                matches!(first, Err(KickError::Http { status: 500, .. })),
                "{first:?}"
            );
            assert_eq!(second.unwrap().chatroom_id, 12345);
        }
    }

    mod budget {
        use super::*;

        #[tokio::test]
        async fn retry_inside_window_waits_then_is_unavailable_without_request() {
            let server = server_replying(ResponseTemplate::new(
                reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            ))
            .await;
            let limiter: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(
                KICK_CHANNEL_INFO_BUDGET_CAPACITY,
                KICK_CHANNEL_INFO_BUDGET_WINDOW,
            ));
            let fetcher = ChannelInfoFetcher::new(gateway_waiting_at_most(
                &server.uri(),
                limiter,
                SHORT_THROTTLE_WAIT,
            ));
            fetcher.fetch(SLUG).await.unwrap_err();
            let started = Instant::now();

            let retry = fetcher.fetch(SLUG).await;

            assert!(
                matches!(&retry, Err(KickError::ChannelInfoUnavailable { slug, .. }) if slug == SLUG),
                "{retry:?}"
            );
            let waited = started.elapsed();
            assert!(waited >= SHORT_THROTTLE_WAIT, "waited {waited:?}");
            assert_eq!(request_count(&server).await, 1);
        }
    }
}
