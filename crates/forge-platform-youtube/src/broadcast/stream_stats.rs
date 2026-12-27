use forge_net::GatewayRequest;
use forge_platform_core::PlatformError;
use forge_types::Secret;
use time::OffsetDateTime;

use crate::api::data_api::{YouTubeDataApi, malformed};
use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
use forge_platform_core::parse_timestamp_logged;

const FETCH_COST: u32 = 1;
const VIDEOS_PATH: &str = "/videos";
const MISSING_SCOPE: &str = "stream stats scope missing";

use forge_platform_core::TokenSource;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeStreamDetails {
    pub concurrent_viewers: i64,
    pub live_chat_id: String,
    pub(crate) actual_start: Option<OffsetDateTime>,
    pub(crate) scheduled_start: Option<OffsetDateTime>,
}

pub struct YouTubeStreamStats {
    api: YouTubeDataApi,
    access_token_source: TokenSource,
    active_broadcast_id: ActiveBroadcastIdHandle,
}

impl YouTubeStreamStats {
    pub fn new(
        api: YouTubeDataApi,
        access_token_source: TokenSource,
        active_broadcast_id: ActiveBroadcastIdHandle,
    ) -> Self {
        Self {
            api,
            access_token_source,
            active_broadcast_id,
        }
    }

    pub async fn fetch(&self) -> Result<YouTubeStreamDetails, PlatformError> {
        let broadcast_id = self.active_broadcast_id.resolve().await?.ok_or_else(|| {
            PlatformError::Unsupported {
                feature: "stream stats - no active YouTube broadcast".to_owned(),
            }
        })?;

        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::get(VIDEOS_PATH)
            .label(VIDEOS_PATH)
            .bearer(Secret::new(token))
            .query("part", "liveStreamingDetails")
            .query("id", broadcast_id);
        let body: serde_json::Value = self
            .api
            .send(FETCH_COST, request)
            .await
            .map_err(|e| e.into_platform_error(MISSING_SCOPE))?
            .json()
            .map_err(malformed)?;

        let details = body
            .get("items")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("liveStreamingDetails"))
            .ok_or_else(|| PlatformError::Unsupported {
                feature: "stream stats - active broadcast video not found".to_owned(),
            })?;

        let concurrent_viewers = details
            .get("concurrentViewers")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let actual_start_time = details
            .get("actualStartTime")
            .and_then(|v| v.as_str())
            .and_then(|text| parse_timestamp_logged("youtube", text));
        let scheduled_start_time = details
            .get("scheduledStartTime")
            .and_then(|v| v.as_str())
            .and_then(|text| parse_timestamp_logged("youtube", text));
        let active_live_chat_id = details
            .get("activeLiveChatId")
            .and_then(|v| v.as_str())
            .unwrap_or_default();

        Ok(YouTubeStreamDetails {
            concurrent_viewers,
            live_chat_id: active_live_chat_id.to_owned(),
            actual_start: actual_start_time,
            scheduled_start: scheduled_start_time,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rstest::rstest;
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
    use crate::endpoints_test_support::data_api_at;
    use forge_test_support::instant;

    const ACTUAL: &str = "2026-07-24T10:00:00Z";
    const SCHEDULED: &str = "2026-07-24T09:30:00Z";

    fn token_source() -> TokenSource {
        Arc::new(|| Box::pin(async { Ok("yt-stats-token".to_owned()) }))
    }

    fn stats_on(server: &MockServer, broadcast: Option<&str>) -> YouTubeStreamStats {
        let handle = ActiveBroadcastIdHandle::new();
        handle.set(broadcast.map(|s| s.to_owned()));
        YouTubeStreamStats::new(data_api_at(&server.uri()), token_source(), handle)
    }

    fn details_body(extra: serde_json::Value) -> serde_json::Value {
        json!({ "items": [{ "liveStreamingDetails": extra }] })
    }

    async fn server_answering(body: serde_json::Value) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/videos"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body))
            .mount(&server)
            .await;
        server
    }

    mod fetch {
        use super::*;

        #[tokio::test]
        async fn returns_unsupported_without_request_when_no_active_broadcast() {
            let server = MockServer::start().await;

            let err = stats_on(&server, None).fetch().await.unwrap_err();

            assert!(matches!(err, PlatformError::Unsupported { .. }), "{err}");
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[tokio::test]
        async fn returns_typed_details_from_live_streaming_details_query() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/videos"))
                .and(query_param("part", "liveStreamingDetails"))
                .and(query_param("id", "bc-live"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(details_body(
                        json!({
                            "concurrentViewers": "1234",
                            "actualStartTime": ACTUAL,
                            "scheduledStartTime": SCHEDULED,
                            "activeLiveChatId": "lc-abc"
                        }),
                    )),
                )
                .expect(1)
                .mount(&server)
                .await;

            let details = stats_on(&server, Some("bc-live")).fetch().await.unwrap();

            assert_eq!(
                details,
                YouTubeStreamDetails {
                    concurrent_viewers: 1234,
                    live_chat_id: "lc-abc".to_owned(),
                    actual_start: Some(instant(ACTUAL)),
                    scheduled_start: Some(instant(SCHEDULED)),
                }
            );
        }

        #[rstest]
        #[case::upcoming_without_actual(json!({ "scheduledStartTime": SCHEDULED }), None, Some(SCHEDULED))]
        #[case::unscheduled_without_scheduled(json!({ "actualStartTime": ACTUAL }), Some(ACTUAL), None)]
        #[case::both_absent(json!({}), None, None)]
        #[case::empty_and_garbage(
            json!({ "actualStartTime": "", "scheduledStartTime": "soon" }),
            None,
            None
        )]
        #[case::number_and_null(
            json!({ "actualStartTime": 1_784_887_200, "scheduledStartTime": null }),
            None,
            None
        )]
        #[tokio::test]
        async fn omits_unreadable_start_time(
            #[case] mut details: serde_json::Value,
            #[case] expected_actual: Option<&str>,
            #[case] expected_scheduled: Option<&str>,
        ) {
            details["activeLiveChatId"] = json!("lc-abc");
            details["concurrentViewers"] = json!("7");
            let server = server_answering(details_body(details)).await;

            let details = stats_on(&server, Some("bc")).fetch().await.unwrap();

            let expected: (Option<OffsetDateTime>, Option<OffsetDateTime>) = (
                expected_actual.map(instant),
                expected_scheduled.map(instant),
            );
            assert_eq!((details.actual_start, details.scheduled_start), expected);
        }

        #[tokio::test]
        async fn defaults_viewers_to_zero_and_chat_id_to_empty_when_absent() {
            let server = server_answering(details_body(json!({ "actualStartTime": ACTUAL }))).await;

            let details = stats_on(&server, Some("bc")).fetch().await.unwrap();

            assert_eq!(
                (details.concurrent_viewers, details.live_chat_id.as_str()),
                (0, "")
            );
        }

        #[tokio::test]
        async fn returns_unsupported_when_details_are_missing() {
            let server = server_answering(json!({ "items": [] })).await;

            let err = stats_on(&server, Some("bc")).fetch().await.unwrap_err();

            assert!(matches!(err, PlatformError::Unsupported { .. }), "{err}");
        }
    }
}
