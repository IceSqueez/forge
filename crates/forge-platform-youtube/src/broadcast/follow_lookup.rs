use async_trait::async_trait;
use forge_net::{ExpectedRefusal, GatewayFailure, GatewayRequest};
use forge_platform_core::{FollowLookup, FollowStatus};
use forge_types::Secret;
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::account::channel_id_handle::ChannelIdHandle;
use crate::api::data_api::{DataApiError, YouTubeDataApi};
use crate::builtin::YouTubeIntegrationBundle;

const SUBSCRIPTION_LIST_COST: u32 = 1;
const SUBSCRIPTIONS_PATH: &str = "/subscriptions";
const PART_PARAM: &str = "part";
const SNIPPET_PART: &str = "snippet";
const CHANNEL_ID_PARAM: &str = "channelId";
const FOR_CHANNEL_ID_PARAM: &str = "forChannelId";
const SUBSCRIPTION_FORBIDDEN_STATUS: u16 = forge_net::status::FORBIDDEN;
const SUBSCRIPTION_FORBIDDEN_MARKER: &str = "\"subscriptionForbidden\"";

use forge_platform_core::TokenSource;

#[derive(Deserialize)]
struct SubscriptionPage {
    #[serde(default)]
    items: Vec<SubscriptionItem>,
}

#[derive(Deserialize)]
struct SubscriptionItem {
    snippet: Option<SubscriptionSnippet>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionSnippet {
    published_at: Option<String>,
}

pub(crate) struct YouTubeFollowLookup {
    api: YouTubeDataApi,
    access_token_source: TokenSource,
    broadcaster_channel: ChannelIdHandle,
}

impl YouTubeFollowLookup {
    pub(crate) fn new(
        api: YouTubeDataApi,
        access_token_source: TokenSource,
        broadcaster_channel: impl Into<ChannelIdHandle>,
    ) -> Self {
        Self {
            api,
            access_token_source,
            broadcaster_channel: broadcaster_channel.into(),
        }
    }

    pub(crate) async fn status_of(&self, viewer_channel_id: &str) -> FollowStatus {
        let broadcaster_channel_id = self.broadcaster_channel.get();
        let broadcaster_channel_id = broadcaster_channel_id.as_str();
        if broadcaster_channel_id.is_empty() || viewer_channel_id.is_empty() {
            return FollowStatus::Unavailable;
        }
        if viewer_channel_id == broadcaster_channel_id {
            return FollowStatus::NotFollowing;
        }
        let Ok(token) = (self.access_token_source)().await else {
            return FollowStatus::Unavailable;
        };

        let request = GatewayRequest::get(SUBSCRIPTIONS_PATH)
            .label(SUBSCRIPTIONS_PATH)
            .bearer(Secret::new(token))
            .query(PART_PARAM, SNIPPET_PART)
            .query(CHANNEL_ID_PARAM, viewer_channel_id)
            .query(FOR_CHANNEL_ID_PARAM, broadcaster_channel_id)
            .expect_refusal(ExpectedRefusal::status_with_excerpt(
                SUBSCRIPTION_FORBIDDEN_STATUS,
                SUBSCRIPTION_FORBIDDEN_MARKER,
            ));
        match self.api.send(SUBSCRIPTION_LIST_COST, request).await {
            Ok(response) => response
                .json::<SubscriptionPage>()
                .map_or(FollowStatus::Unavailable, status_from_page),
            Err(failure) => status_from_failure(&failure),
        }
    }
}

fn status_from_failure(failure: &DataApiError) -> FollowStatus {
    if failure.forbidden_with_reason(SUBSCRIPTION_FORBIDDEN_MARKER) {
        return FollowStatus::Hidden;
    }
    match failure {
        DataApiError::Gateway(GatewayFailure::Transport(cause)) => {
            tracing::warn!(error = %cause, "youtube follow lookup request failed");
        }
        DataApiError::Gateway(refusal) => {
            tracing::debug!(status = refusal.status(), "youtube follow lookup refused");
        }
        DataApiError::QuotaExhausted => {}
    }
    FollowStatus::Unavailable
}

fn status_from_page(page: SubscriptionPage) -> FollowStatus {
    let Some(item) = page.items.into_iter().next() else {
        return FollowStatus::NotFollowing;
    };
    item.snippet
        .and_then(|snippet| snippet.published_at)
        .and_then(|raw| OffsetDateTime::parse(&raw, &Rfc3339).ok())
        .map_or(FollowStatus::Unavailable, FollowStatus::FollowedSince)
}

#[async_trait]
impl FollowLookup for YouTubeIntegrationBundle {
    async fn follow_status(&self, viewer_id: &str) -> FollowStatus {
        self.follow_lookup().status_of(viewer_id).await
    }
}

#[cfg(test)]
mod tests {

    use forge_platform_core::PlatformError;
    use std::sync::Arc;
    use std::time::Duration;

    use reqwest::StatusCode;
    use serde_json::{Value, json};
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use rstest::rstest;

    use super::*;
    use crate::endpoints_test_support::{CapturingPublisher, data_api_charging, data_api_with};

    const REQUEST_FAIL_KIND: &str = "request.fail";
    use crate::api::quota_state::{QuotaState, SharedQuota, today_pacific};

    const BROADCASTER: &str = "UCbroadcasterchannel0001";
    const VIEWER: &str = "UCviewerchannelid0000042";
    const ACCESS_TOKEN: &str = "yt-follow-secret-token";
    const SUBSCRIBED_AT: &str = "2023-04-05T06:07:08Z";
    const SUBSCRIBED_AT_UNIX: i64 = 1_680_674_828;
    const DAILY_LIMIT: u32 = 10_000;
    const UNREACHABLE_BASE: &str = "http://127.0.0.1:0";

    fn token_source() -> TokenSource {
        Arc::new(|| Box::pin(async { Ok(ACCESS_TOKEN.to_owned()) }))
    }

    fn fresh_quota() -> SharedQuota {
        SharedQuota::default()
    }

    fn exhausted_quota() -> SharedQuota {
        SharedQuota::new(QuotaState {
            used_today: DAILY_LIMIT,
            last_reset_date: today_pacific(),
        })
    }

    fn lookup_at(base: &str, quota: &SharedQuota, broadcaster: &str) -> YouTubeFollowLookup {
        YouTubeFollowLookup::new(
            data_api_charging(base, quota.clone()),
            token_source(),
            broadcaster.to_owned(),
        )
    }

    async fn used_units(quota: &SharedQuota) -> u32 {
        quota.lock().await.used_today
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    async fn server_answering(response: ResponseTemplate) -> MockServer {
        mount_subscriptions(MockServer::start().await, response).await
    }

    async fn unshared_server_answering(response: ResponseTemplate) -> MockServer {
        mount_subscriptions(MockServer::builder().start().await, response).await
    }

    async fn mount_subscriptions(server: MockServer, response: ResponseTemplate) -> MockServer {
        Mock::given(method("GET"))
            .and(path("/subscriptions"))
            .respond_with(response)
            .mount(&server)
            .await;
        server
    }

    fn ok_json(body: Value) -> ResponseTemplate {
        ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_json(body)
    }

    fn subscription_page(published_at: Value) -> Value {
        json!({
            "kind": "youtube#subscriptionListResponse",
            "pageInfo": { "totalResults": 1, "resultsPerPage": 5 },
            "items": [{
                "kind": "youtube#subscription",
                "id": "subscription-id",
                "snippet": {
                    "publishedAt": published_at,
                    "title": "Broadcaster",
                    "resourceId": { "kind": "youtube#channel", "channelId": BROADCASTER },
                    "channelId": VIEWER
                }
            }]
        })
    }

    fn google_error(status: StatusCode, reasons: &[&str]) -> ResponseTemplate {
        let errors: Vec<Value> = reasons
            .iter()
            .map(|reason| json!({ "domain": "youtube.subscription", "reason": reason, "message": "refused" }))
            .collect();
        ResponseTemplate::new(status.as_u16()).set_body_json(json!({
            "error": { "code": status.as_u16(), "message": "refused", "errors": errors }
        }))
    }

    fn subscribed_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(SUBSCRIBED_AT_UNIX).unwrap()
    }

    mod status_of {
        use super::*;

        #[tokio::test]
        async fn queries_viewer_subscription_to_broadcaster() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/subscriptions"))
                .and(query_param("part", "snippet"))
                .and(query_param("channelId", VIEWER))
                .and(query_param("forChannelId", BROADCASTER))
                .and(header("authorization", format!("Bearer {ACCESS_TOKEN}")))
                .respond_with(ok_json(subscription_page(json!(SUBSCRIBED_AT))))
                .mount(&server)
                .await;
            let lookup = lookup_at(&server.uri(), &fresh_quota(), BROADCASTER);

            assert_eq!(
                lookup.status_of(VIEWER).await,
                FollowStatus::FollowedSince(subscribed_at())
            );
        }

        #[tokio::test]
        async fn charges_one_quota_unit_on_success() {
            let server = server_answering(ok_json(subscription_page(json!(SUBSCRIBED_AT)))).await;
            let quota = fresh_quota();
            let lookup = lookup_at(&server.uri(), &quota, BROADCASTER);

            lookup.status_of(VIEWER).await;

            assert_eq!(used_units(&quota).await, 1);
        }
        #[rstest]
        #[case::offset_instant(
            ok_json(subscription_page(json!("2023-04-05T09:07:08+03:00"))),
            FollowStatus::FollowedSince(subscribed_at())
        )]
        #[case::fractional_seconds(
            ok_json(subscription_page(json!("2023-04-05T06:07:08.5Z"))),
            FollowStatus::FollowedSince(subscribed_at() + time::Duration::milliseconds(500))
        )]
        #[case::empty_items(
            ok_json(json!({ "pageInfo": { "totalResults": 0 }, "items": [] })),
            FollowStatus::NotFollowing
        )]
        #[case::missing_items(
            ok_json(json!({ "pageInfo": { "totalResults": 0 } })),
            FollowStatus::NotFollowing
        )]
        #[case::item_without_snippet(
            ok_json(json!({ "items": [{ "id": "subscription-id" }] })),
            FollowStatus::Unavailable
        )]
        #[case::snippet_without_published_at(
            ok_json(json!({ "items": [{ "snippet": { "title": "Broadcaster" } }] })),
            FollowStatus::Unavailable
        )]
        #[case::null_published_at(
            ok_json(subscription_page(Value::Null)),
            FollowStatus::Unavailable
        )]
        #[case::empty_published_at(ok_json(subscription_page(json!(""))), FollowStatus::Unavailable)]
        #[case::malformed_published_at(
            ok_json(subscription_page(json!("yesterday"))),
            FollowStatus::Unavailable
        )]
        #[case::date_without_time(
            ok_json(subscription_page(json!("2023-04-05"))),
            FollowStatus::Unavailable
        )]
        #[case::numeric_published_at(
            ok_json(subscription_page(json!(SUBSCRIBED_AT_UNIX))),
            FollowStatus::Unavailable
        )]
        #[case::non_json_body(
            ResponseTemplate::new(StatusCode::OK.as_u16()).set_body_string("<html>"),
            FollowStatus::Unavailable
        )]
        #[case::items_not_list(ok_json(json!({ "items": "none" })), FollowStatus::Unavailable)]
        #[tokio::test]
        async fn maps_subscription_page(
            #[case] response: ResponseTemplate,
            #[case] expected: FollowStatus,
        ) {
            let server = server_answering(response).await;
            let lookup = lookup_at(&server.uri(), &fresh_quota(), BROADCASTER);

            assert_eq!(lookup.status_of(VIEWER).await, expected);
        }
        #[rstest]
        #[case::forbidden_subscription_forbidden(
            google_error(StatusCode::FORBIDDEN, &["subscriptionForbidden"]),
            FollowStatus::Hidden
        )]
        #[case::forbidden_quota_then_subscription_forbidden(
            google_error(StatusCode::FORBIDDEN, &["quotaExceeded", "subscriptionForbidden"]),
            FollowStatus::Hidden
        )]
        #[case::forbidden_subscription_forbidden_then_quota(
            google_error(StatusCode::FORBIDDEN, &["subscriptionForbidden", "quotaExceeded"]),
            FollowStatus::Hidden
        )]
        #[case::forbidden_quota_exceeded(
            google_error(StatusCode::FORBIDDEN, &["quotaExceeded"]),
            FollowStatus::Unavailable
        )]
        #[case::forbidden_reason_with_subscription_forbidden_prefix(
            google_error(StatusCode::FORBIDDEN, &["subscriptionForbiddenByOwner"]),
            FollowStatus::Unavailable
        )]
        #[case::forbidden_without_errors(
            google_error(StatusCode::FORBIDDEN, &[]),
            FollowStatus::Unavailable
        )]
        #[case::forbidden_non_json_body(
            ResponseTemplate::new(StatusCode::FORBIDDEN.as_u16()).set_body_string("denied"),
            FollowStatus::Unavailable
        )]
        #[case::unauthorized_subscription_forbidden(
            google_error(StatusCode::UNAUTHORIZED, &["subscriptionForbidden"]),
            FollowStatus::Unavailable
        )]
        #[case::unauthorized_auth_error(
            google_error(StatusCode::UNAUTHORIZED, &["authError"]),
            FollowStatus::Unavailable
        )]
        #[case::not_found_subscriber(
            google_error(StatusCode::NOT_FOUND, &["subscriberNotFound"]),
            FollowStatus::Unavailable
        )]
        #[case::not_found_subscription_forbidden(
            google_error(StatusCode::NOT_FOUND, &["subscriptionForbidden"]),
            FollowStatus::Unavailable
        )]
        #[case::server_error(
            google_error(StatusCode::INTERNAL_SERVER_ERROR, &["backendError"]),
            FollowStatus::Unavailable
        )]
        #[case::unavailable_without_body(
            ResponseTemplate::new(StatusCode::SERVICE_UNAVAILABLE.as_u16()),
            FollowStatus::Unavailable
        )]
        #[tokio::test]
        async fn maps_refusal(#[case] response: ResponseTemplate, #[case] expected: FollowStatus) {
            let server = server_answering(response).await;
            let lookup = lookup_at(&server.uri(), &fresh_quota(), BROADCASTER);

            assert_eq!(lookup.status_of(VIEWER).await, expected);
        }

        #[tokio::test]
        async fn is_unavailable_when_host_is_unreachable() {
            let lookup = lookup_at(UNREACHABLE_BASE, &fresh_quota(), BROADCASTER);

            assert_eq!(lookup.status_of(VIEWER).await, FollowStatus::Unavailable);
        }

        #[tokio::test]
        async fn is_unavailable_when_api_never_answers() {
            let server = server_answering(
                ok_json(subscription_page(json!(SUBSCRIBED_AT)))
                    .set_delay(Duration::from_secs(600)),
            )
            .await;
            let lookup = lookup_at(&server.uri(), &fresh_quota(), BROADCASTER);

            let status = tokio::time::timeout(Duration::from_secs(120), lookup.status_of(VIEWER))
                .await
                .expect("the lookup must give up on its own");

            assert_eq!(
                (status, request_count(&server).await),
                (FollowStatus::Unavailable, 1)
            );
        }

        #[tokio::test]
        async fn is_unavailable_without_request_when_token_fails() {
            let server =
                unshared_server_answering(ok_json(subscription_page(json!(SUBSCRIBED_AT)))).await;
            let failing: TokenSource = Arc::new(|| {
                Box::pin(async {
                    Err(PlatformError::ReauthRequired {
                        platform: "youtube".to_owned(),
                    })
                })
            });
            let lookup = YouTubeFollowLookup::new(
                data_api_charging(&server.uri(), fresh_quota()),
                failing,
                BROADCASTER.to_owned(),
            );

            assert_eq!(
                (lookup.status_of(VIEWER).await, request_count(&server).await),
                (FollowStatus::Unavailable, 0)
            );
        }
        #[rstest]
        #[case::no_broadcaster("", VIEWER)]
        #[case::no_viewer(BROADCASTER, "")]
        #[case::neither("", "")]
        #[tokio::test]
        async fn is_unavailable_without_request_when_id_is_missing(
            #[case] broadcaster: &str,
            #[case] viewer: &str,
        ) {
            let server =
                unshared_server_answering(ok_json(subscription_page(json!(SUBSCRIBED_AT)))).await;
            let quota = fresh_quota();
            let lookup = lookup_at(&server.uri(), &quota, broadcaster);

            let status = lookup.status_of(viewer).await;

            assert_eq!(
                (
                    status,
                    request_count(&server).await,
                    used_units(&quota).await
                ),
                (FollowStatus::Unavailable, 0, 0)
            );
        }

        #[tokio::test]
        async fn is_not_following_without_request_for_broadcaster_self() {
            let server =
                unshared_server_answering(ok_json(subscription_page(json!(SUBSCRIBED_AT)))).await;
            let quota = fresh_quota();
            let lookup = lookup_at(&server.uri(), &quota, BROADCASTER);

            let status = lookup.status_of(BROADCASTER).await;

            assert_eq!(
                (
                    status,
                    request_count(&server).await,
                    used_units(&quota).await
                ),
                (FollowStatus::NotFollowing, 0, 0)
            );
        }

        #[tokio::test]
        async fn is_unavailable_without_request_when_quota_is_exhausted() {
            let server =
                unshared_server_answering(ok_json(subscription_page(json!(SUBSCRIBED_AT)))).await;
            let quota = exhausted_quota();
            let lookup = lookup_at(&server.uri(), &quota, BROADCASTER);

            let status = lookup.status_of(VIEWER).await;

            assert_eq!(
                (
                    status,
                    request_count(&server).await,
                    used_units(&quota).await
                ),
                (FollowStatus::Unavailable, 0, DAILY_LIMIT)
            );
        }
    }

    mod request_fail {
        use super::*;

        #[rstest]
        #[case::forbidden_subscription_forbidden(
            google_error(StatusCode::FORBIDDEN, &["subscriptionForbidden"]),
            0
        )]
        #[case::forbidden_prefix_only(
            google_error(StatusCode::FORBIDDEN, &["subscriptionForbiddenByOwner"]),
            1
        )]
        #[case::not_found(google_error(StatusCode::NOT_FOUND, &["subscriptionForbidden"]), 1)]
        #[tokio::test]
        async fn is_suppressed_only_for_forbidden_subscription_forbidden(
            #[case] response: ResponseTemplate,
            #[case] request_fails: usize,
        ) {
            let server = server_answering(response).await;
            let bus = Arc::new(CapturingPublisher::default());
            let lookup = YouTubeFollowLookup::new(
                data_api_with(
                    &server.uri(),
                    fresh_quota(),
                    Arc::clone(&bus) as Arc<dyn forge_events::EventPublisher>,
                ),
                token_source(),
                BROADCASTER.to_owned(),
            );

            lookup.status_of(VIEWER).await;

            assert_eq!(bus.of_kind(REQUEST_FAIL_KIND).len(), request_fails);
        }
    }
}
