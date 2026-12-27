use forge_net::{Gateway, GatewayRequest};
use forge_platform_core::PlatformError;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::gateway::{RefusalReasons, authorized, json_body, malformed, platform_error};

const CHANNELS_PATH: &str = "/channels";

const CHANNEL_REFUSALS: RefusalReasons = RefusalReasons {
    unauthorized: "channel token rejected (401)",
    forbidden: Some("channel forbidden (403); check channel scope"),
};

pub struct KickChannel {
    api: Gateway,
}

pub struct ChannelSnapshot {
    pub broadcaster_user_id: u64,
    pub slug: String,
    pub is_live: bool,
    pub stream_title: String,
    pub category_id: Option<u64>,
    pub category_name: String,
    pub viewer_count: u64,
    pub started_at: Option<OffsetDateTime>,
}

#[derive(Serialize)]
struct UpdateBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ChannelsEnvelope {
    #[serde(default)]
    data: Vec<ChannelData>,
}

#[derive(Deserialize, Default)]
struct ChannelData {
    #[serde(default)]
    broadcaster_user_id: Option<u64>,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    stream_title: String,
    #[serde(default)]
    category: CategoryData,
    #[serde(default)]
    stream: StreamData,
}

#[derive(Deserialize, Default)]
struct CategoryData {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize, Default)]
struct StreamData {
    #[serde(default)]
    is_live: bool,
    #[serde(default)]
    viewer_count: u64,
    #[serde(default)]
    start_time: Option<String>,
}

impl KickChannel {
    pub fn new(api: Gateway) -> Self {
        Self { api }
    }

    pub(crate) async fn update_info(
        &self,
        token: &str,
        title: Option<String>,
        category_id: Option<u64>,
        tags: Option<Vec<String>>,
    ) -> Result<(), PlatformError> {
        let body = UpdateBody {
            stream_title: title,
            category_id,
            custom_tags: tags,
        };
        let request = authorized(GatewayRequest::patch(CHANNELS_PATH), token, CHANNELS_PATH)
            .body(json_body(&body)?);
        self.api
            .send(request)
            .await
            .map(drop)
            .map_err(|failure| platform_error(failure, CHANNEL_REFUSALS))
    }

    pub async fn get_channel(&self, token: &str) -> Result<ChannelSnapshot, PlatformError> {
        self.fetch(token, None).await
    }

    pub async fn get_channel_by_slug(
        &self,
        token: &str,
        slug: &str,
    ) -> Result<ChannelSnapshot, PlatformError> {
        self.fetch(token, Some(slug)).await
    }

    async fn fetch(
        &self,
        token: &str,
        slug: Option<&str>,
    ) -> Result<ChannelSnapshot, PlatformError> {
        let mut request = authorized(GatewayRequest::get(CHANNELS_PATH), token, CHANNELS_PATH);
        if let Some(slug) = slug {
            request = request.query("slug", slug);
        }
        let response = self
            .api
            .send(request)
            .await
            .map_err(|failure| platform_error(failure, CHANNEL_REFUSALS))?;
        let envelope: ChannelsEnvelope = response.json().map_err(malformed)?;

        let channel =
            envelope
                .data
                .into_iter()
                .next()
                .ok_or_else(|| PlatformError::MalformedResponse {
                    reason: "channels GET returned no data".to_owned(),
                })?;

        let broadcaster_user_id =
            channel
                .broadcaster_user_id
                .ok_or_else(|| PlatformError::MalformedResponse {
                    reason: "channels GET returned no broadcaster id".to_owned(),
                })?;

        Ok(ChannelSnapshot {
            broadcaster_user_id,
            slug: channel.slug,
            is_live: channel.stream.is_live,
            stream_title: channel.stream_title,
            category_id: channel.category.id,
            category_name: channel.category.name,
            viewer_count: channel.stream.viewer_count,
            started_at: channel
                .stream
                .start_time
                .as_deref()
                .and_then(|text| forge_platform_core::parse_timestamp_logged("kick", text)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn channel_on(server: &MockServer) -> KickChannel {
        KickChannel::new(crate::test_support::api_at(&server.uri()))
    }

    mod update_info {
        use super::*;

        async fn patched_body(
            title: Option<&str>,
            category_id: Option<u64>,
            tags: Option<Vec<String>>,
        ) -> serde_json::Value {
            let server = MockServer::start().await;
            Mock::given(method("PATCH"))
                .and(path("/channels"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .expect(1)
                .mount(&server)
                .await;

            channel_on(&server)
                .update_info("tok", title.map(str::to_owned), category_id, tags)
                .await
                .unwrap();

            let reqs = server.received_requests().await.unwrap();
            serde_json::from_slice(&reqs.last().unwrap().body).unwrap()
        }

        #[tokio::test]
        async fn body_omits_unset_fields() {
            let body = patched_body(Some("New Title"), None, None).await;

            assert_eq!(body, serde_json::json!({ "stream_title": "New Title" }));
        }

        #[tokio::test]
        async fn body_carries_every_set_field() {
            let body = patched_body(
                Some("Title"),
                Some(42),
                Some(vec!["speedrun".to_owned(), "rust".to_owned()]),
            )
            .await;

            assert_eq!(
                body,
                serde_json::json!({
                    "stream_title": "Title",
                    "category_id": 42,
                    "custom_tags": ["speedrun", "rust"],
                })
            );
        }
    }

    mod get_channel {
        use rstest::rstest;

        use super::*;

        async fn serving(template: ResponseTemplate) -> MockServer {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/channels"))
                .respond_with(template)
                .mount(&server)
                .await;
            server
        }

        async fn snapshot_of(data: serde_json::Value) -> ChannelSnapshot {
            let server = serving(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({ "data": data })),
            )
            .await;
            channel_on(&server).get_channel("tok").await.unwrap()
        }

        #[tokio::test]
        async fn reads_snapshot_fields() {
            let snapshot = snapshot_of(serde_json::json!([{
                "broadcaster_user_id": 42,
                "slug": "a-streamer",
                "stream_title": "Speedrun Night",
                "category": { "id": 77, "name": "Just Chatting" },
                "stream": { "is_live": true, "viewer_count": 1234, "start_time": "2026-07-24T10:00:00Z" }
            }]))
            .await;

            assert_eq!(
                (
                    snapshot.broadcaster_user_id,
                    snapshot.slug.as_str(),
                    snapshot.is_live,
                    snapshot.stream_title.as_str(),
                    snapshot.category_id,
                    snapshot.category_name.as_str(),
                    snapshot.viewer_count,
                ),
                (
                    42,
                    "a-streamer",
                    true,
                    "Speedrun Night",
                    Some(77),
                    "Just Chatting",
                    1234
                )
            );
        }

        #[rstest]
        #[case::null(
            serde_json::json!({ "is_live": true, "viewer_count": 31, "start_time": null }),
            None,
        )]
        #[case::missing_key(serde_json::json!({ "is_live": true, "viewer_count": 31 }), None)]
        #[case::empty_text(
            serde_json::json!({ "is_live": true, "viewer_count": 31, "start_time": "" }),
            None,
        )]
        #[case::rfc3339_with_offset(
            serde_json::json!({
                "is_live": true,
                "viewer_count": 31,
                "start_time": "2026-07-24T10:00:00+02:00"
            }),
            Some(forge_test_support::instant("2026-07-24T08:00:00Z")),
        )]
        #[tokio::test]
        async fn reads_started_at_keeping_live_stats(
            #[case] stream: serde_json::Value,
            #[case] expected: Option<OffsetDateTime>,
        ) {
            let snapshot = snapshot_of(serde_json::json!([{
                "broadcaster_user_id": 1,
                "stream_title": "t",
                "stream": stream
            }]))
            .await;

            assert_eq!(
                (snapshot.started_at, snapshot.is_live, snapshot.viewer_count),
                (expected, true, 31)
            );
        }

        #[rstest]
        #[case::empty_data(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({ "data": [] }))
        )]
        #[case::no_broadcaster_id(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({ "data": [{ "slug": "a-streamer" }] }))
        )]
        #[case::null_broadcaster_id(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                "data": [{ "broadcaster_user_id": null, "slug": "a-streamer" }]
            }))
        )]
        #[case::undecodable_body(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json")
        )]
        #[tokio::test]
        async fn reports_malformed_response(#[case] template: ResponseTemplate) {
            let server = serving(template).await;

            let result = channel_on(&server).get_channel("tok").await;

            assert!(
                matches!(result, Err(PlatformError::MalformedResponse { .. })),
                "{:?}",
                result.map(|snapshot| snapshot.slug)
            );
        }

        #[tokio::test]
        async fn defaults_missing_optional_objects() {
            let snapshot = snapshot_of(serde_json::json!([{
                "broadcaster_user_id": 1,
                "stream_title": "Offline"
            }]))
            .await;

            assert_eq!(
                (
                    snapshot.category_id,
                    snapshot.category_name.as_str(),
                    snapshot.viewer_count,
                    snapshot.is_live,
                    snapshot.started_at,
                ),
                (None, "", 0, false, None)
            );
        }

        #[tokio::test]
        async fn reads_live_flag_only_from_stream_object() {
            let snapshot = snapshot_of(serde_json::json!([{
                "broadcaster_user_id": 1,
                "is_live": true,
                "stream": { "is_live": false, "viewer_count": 0 }
            }]))
            .await;

            assert!(!snapshot.is_live);
        }
    }

    mod get_channel_by_slug {
        use super::*;

        #[tokio::test]
        async fn queries_requested_slug() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/channels"))
                .and(query_param("slug", "other-streamer"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                        serde_json::json!({
                            "data": [{ "broadcaster_user_id": 1, "slug": "other-streamer" }]
                        }),
                    ),
                )
                .expect(1)
                .mount(&server)
                .await;

            let snapshot = channel_on(&server)
                .get_channel_by_slug("tok", "other-streamer")
                .await
                .unwrap();

            assert_eq!(snapshot.slug, "other-streamer");
        }
    }
}
