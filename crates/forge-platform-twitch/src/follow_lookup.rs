use async_trait::async_trait;
use forge_platform_core::{FollowLookup, FollowStatus};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::builtin::TwitchIntegrationBundle;
use crate::helix::{HelixMethod, HelixRequest};
use crate::helix_envelope::first_row;

const CHANNEL_FOLLOWERS_PATH: &str = "/helix/channels/followers";
const BROADCASTER_ID_PARAM: &str = "broadcaster_id";
const USER_ID_PARAM: &str = "user_id";
const FIRST_PARAM: &str = "first";
const SINGLE_RESULT: u8 = 1;
const FOLLOWED_AT_KEY: &str = "followed_at";

fn channel_follower_request(broadcaster_id: &str, viewer_id: &str) -> HelixRequest {
    HelixRequest::new(HelixMethod::Get, CHANNEL_FOLLOWERS_PATH)
        .query(BROADCASTER_ID_PARAM, broadcaster_id)
        .query(USER_ID_PARAM, viewer_id)
        .query(FIRST_PARAM, SINGLE_RESULT.to_string())
}

fn status_from_response(response: &serde_json::Value) -> FollowStatus {
    let Some(row) = first_row(response) else {
        return FollowStatus::NotFollowing;
    };
    row[FOLLOWED_AT_KEY]
        .as_str()
        .and_then(|raw| OffsetDateTime::parse(raw, &Rfc3339).ok())
        .map_or(FollowStatus::Unavailable, FollowStatus::FollowedSince)
}

#[async_trait]
impl FollowLookup for TwitchIntegrationBundle {
    async fn follow_status(&self, viewer_id: &str) -> FollowStatus {
        let broadcaster_id = self.broadcaster_id();
        if viewer_id.is_empty() {
            return FollowStatus::Unavailable;
        }
        if viewer_id == broadcaster_id {
            return FollowStatus::NotFollowing;
        }
        match self
            .helix()
            .execute(channel_follower_request(broadcaster_id, viewer_id))
            .await
        {
            Ok(response) => status_from_response(&response),
            Err(error) => {
                tracing::debug!(%error, "follow lookup unavailable");
                FollowStatus::Unavailable
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_net::TokenBucketRateLimiter;
    use forge_platform_core::PlatformEndpoints;
    use forge_types::OAuthToken;
    use rstest::rstest;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::BroadcasterTier;
    use crate::chat::ChatSessionState;
    use crate::chat_platform::EVENT_CHANNEL_CAPACITY;
    use crate::config::{HELIX_BUDGET_CAPACITY, HELIX_BUDGET_WINDOW};
    use crate::error::TwitchError;
    use crate::helix::{HelixHttpTransport, HelixTokenRefresher, HelixTokenSource, HelixTransport};
    use crate::helix_gateway::helix_gateway;
    use crate::test_support::{
        MockCreds, MockTransport, endpoints_with, unreachable_twitch_endpoints,
    };
    use forge_events::EventChannel;

    const BROADCASTER: &str = "100000001";
    const VIEWER: &str = "200000042";
    const FOLLOWED_AT: &str = "2023-04-05T06:07:08Z";
    const FOLLOWED_AT_UNIX: i64 = 1_680_674_828;

    struct StaleToken;

    #[async_trait]
    impl HelixTokenSource for StaleToken {
        async fn access_token(&self) -> Result<OAuthToken, TwitchError> {
            Ok(OAuthToken::new("stale-token"))
        }
    }

    struct FreshTokenRefresher;

    #[async_trait]
    impl HelixTokenRefresher for FreshTokenRefresher {
        async fn refresh(&self, _failed_token: &OAuthToken) -> Result<OAuthToken, TwitchError> {
            Ok(OAuthToken::new("fresh-token"))
        }
    }

    fn followed_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(FOLLOWED_AT_UNIX).unwrap()
    }

    fn follower_page(followed_at: Value) -> Value {
        json!({
            "total": 1,
            "data": [{
                "user_id": VIEWER,
                "user_login": "alice",
                "user_name": "alice",
                "followed_at": followed_at,
            }],
            "pagination": {},
        })
    }

    fn bundle(
        transport: Arc<dyn HelixTransport>,
        broadcaster_id: &str,
    ) -> Arc<TwitchIntegrationBundle> {
        TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
            state: ChatSessionState::Connected,
            creds: Arc::new(MockCreds::with_identity()),
            tier: BroadcasterTier::Affiliate,
            transport,
            broadcaster_id: broadcaster_id.to_owned(),
            ..crate::test_support::TestBundle::default()
        })
    }

    fn answering(body: Value) -> (Arc<MockTransport>, Arc<TwitchIntegrationBundle>) {
        let transport = Arc::new(MockTransport::returning(Ok(body)));
        let bundle = bundle(
            Arc::clone(&transport) as Arc<dyn HelixTransport>,
            BROADCASTER,
        );
        (transport, bundle)
    }

    fn over_http(endpoints: &PlatformEndpoints) -> Arc<TwitchIntegrationBundle> {
        let transport = HelixHttpTransport::new(
            helix_gateway(
                endpoints,
                Arc::new(TokenBucketRateLimiter::new(
                    HELIX_BUDGET_CAPACITY,
                    HELIX_BUDGET_WINDOW,
                )),
                Arc::new(EventChannel::new(EVENT_CHANNEL_CAPACITY)),
            )
            .unwrap(),
            "test-client".to_owned(),
            Arc::new(StaleToken),
        )
        .with_refresher(Arc::new(FreshTokenRefresher));
        bundle(Arc::new(transport), BROADCASTER)
    }

    fn api_override(server: &MockServer) -> PlatformEndpoints {
        endpoints_with(&[(crate::endpoint_surfaces::TWITCH_API, &server.uri())])
    }

    mod follow_status {
        use super::*;

        fn half_second_later() -> OffsetDateTime {
            followed_at() + time::Duration::milliseconds(500)
        }

        fn status(code: reqwest::StatusCode) -> ResponseTemplate {
            ResponseTemplate::new(code.as_u16())
        }

        #[tokio::test]
        async fn queries_one_row_for_viewer() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/helix/channels/followers"))
                .and(query_param("broadcaster_id", BROADCASTER))
                .and(query_param("user_id", VIEWER))
                .and(query_param("first", "1"))
                .respond_with(
                    status(reqwest::StatusCode::OK)
                        .set_body_json(follower_page(json!(FOLLOWED_AT))),
                )
                .mount(&server)
                .await;
            let bundle = over_http(&api_override(&server));

            let status = bundle.follow_status(VIEWER).await;

            assert_eq!(status, FollowStatus::FollowedSince(followed_at()));
        }

        #[rstest]
        #[case::utc_instant(follower_page(json!(FOLLOWED_AT)), FollowStatus::FollowedSince(followed_at()))]
        #[case::offset_instant(
            follower_page(json!("2023-04-05T09:07:08+03:00")),
            FollowStatus::FollowedSince(followed_at())
        )]
        #[case::fractional_seconds(
            follower_page(json!("2023-04-05T06:07:08.5Z")),
            FollowStatus::FollowedSince(half_second_later())
        )]
        #[case::empty_data(json!({ "total": 7, "data": [], "pagination": {} }), FollowStatus::NotFollowing)]
        #[case::missing_followed_at(
            json!({ "total": 1, "data": [{ "user_id": VIEWER }], "pagination": {} }),
            FollowStatus::Unavailable
        )]
        #[case::null_followed_at(follower_page(Value::Null), FollowStatus::Unavailable)]
        #[case::numeric_followed_at(follower_page(json!(FOLLOWED_AT_UNIX)), FollowStatus::Unavailable)]
        #[case::empty_followed_at(follower_page(json!("")), FollowStatus::Unavailable)]
        #[case::malformed_followed_at(follower_page(json!("yesterday")), FollowStatus::Unavailable)]
        #[case::date_without_time(follower_page(json!("2023-04-05")), FollowStatus::Unavailable)]
        #[tokio::test]
        async fn maps_follower_page(#[case] body: Value, #[case] expected: FollowStatus) {
            let (_transport, bundle) = answering(body);

            assert_eq!(bundle.follow_status(VIEWER).await, expected);
        }

        #[rstest]
        #[case::forbidden(status(reqwest::StatusCode::FORBIDDEN))]
        #[case::rate_limited(
            status(reqwest::StatusCode::TOO_MANY_REQUESTS).insert_header("Retry-After", "1")
        )]
        #[case::server_error(status(reqwest::StatusCode::INTERNAL_SERVER_ERROR))]
        #[case::service_unavailable(status(reqwest::StatusCode::SERVICE_UNAVAILABLE))]
        #[case::non_json_body(status(reqwest::StatusCode::OK).set_body_string("<html>"))]
        #[case::unauthorized_after_refresh(status(reqwest::StatusCode::UNAUTHORIZED))]
        #[tokio::test]
        async fn is_unavailable_when_api_fails(#[case] response: ResponseTemplate) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/helix/channels/followers"))
                .respond_with(response)
                .mount(&server)
                .await;
            let bundle = over_http(&api_override(&server));

            assert_eq!(
                bundle.follow_status(VIEWER).await,
                FollowStatus::Unavailable
            );
        }

        #[tokio::test]
        async fn is_unavailable_when_api_host_unreachable() {
            let bundle = over_http(&unreachable_twitch_endpoints());

            assert_eq!(
                bundle.follow_status(VIEWER).await,
                FollowStatus::Unavailable
            );
        }

        #[tokio::test]
        async fn is_not_following_without_request_for_broadcaster_self() {
            let (transport, bundle) = answering(follower_page(json!(FOLLOWED_AT)));

            let status = bundle.follow_status(BROADCASTER).await;

            assert_eq!(
                (status, transport.call_count()),
                (FollowStatus::NotFollowing, 0)
            );
        }

        #[tokio::test]
        async fn is_unavailable_without_request_for_empty_viewer_id() {
            let (transport, bundle) = answering(follower_page(json!(FOLLOWED_AT)));

            let status = bundle.follow_status("").await;

            assert_eq!(
                (status, transport.call_count()),
                (FollowStatus::Unavailable, 0)
            );
        }
    }
}
