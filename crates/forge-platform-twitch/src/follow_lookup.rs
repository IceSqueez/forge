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

    use rstest::rstest;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_support::{LiveSetup, ScriptedHelix, live_bundle};

    const BROADCASTER: &str = "100000001";
    const VIEWER: &str = "200000042";
    const FOLLOWED_AT: &str = "2023-04-05T06:07:08Z";
    const FOLLOWED_AT_UNIX: i64 = 1_680_674_828;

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

    fn setup() -> LiveSetup {
        LiveSetup {
            broadcaster_id: BROADCASTER.to_owned(),
            ..LiveSetup::default()
        }
    }

    async fn answering(body: Value) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
        live_bundle(setup().answering(vec![Ok(body)])).await
    }

    async fn serving(response: ResponseTemplate) -> (ScriptedHelix, Arc<TwitchIntegrationBundle>) {
        let (helix, bundle) = live_bundle(setup()).await;
        Mock::given(method("GET"))
            .and(path("/helix/channels/followers"))
            .and(query_param("broadcaster_id", BROADCASTER))
            .and(query_param("user_id", VIEWER))
            .and(query_param("first", "1"))
            .respond_with(response)
            .mount(helix.server())
            .await;
        (helix, bundle)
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
            let (_helix, bundle) = serving(
                status(reqwest::StatusCode::OK).set_body_json(follower_page(json!(FOLLOWED_AT))),
            )
            .await;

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
            let (_helix, bundle) = answering(body).await;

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
            let (_helix, bundle) = serving(response).await;

            assert_eq!(
                bundle.follow_status(VIEWER).await,
                FollowStatus::Unavailable
            );
        }

        #[tokio::test]
        async fn is_unavailable_when_api_host_unreachable() {
            let (_helix, bundle) = live_bundle(LiveSetup {
                api_reachable: false,
                ..setup()
            })
            .await;

            assert_eq!(
                bundle.follow_status(VIEWER).await,
                FollowStatus::Unavailable
            );
        }

        #[tokio::test]
        async fn is_not_following_without_request_for_broadcaster_self() {
            let (helix, bundle) = answering(follower_page(json!(FOLLOWED_AT))).await;

            let status = bundle.follow_status(BROADCASTER).await;

            assert_eq!(
                (status, helix.call_count().await),
                (FollowStatus::NotFollowing, 0)
            );
        }

        #[tokio::test]
        async fn is_unavailable_without_request_for_empty_viewer_id() {
            let (helix, bundle) = answering(follower_page(json!(FOLLOWED_AT))).await;

            let status = bundle.follow_status("").await;

            assert_eq!(
                (status, helix.call_count().await),
                (FollowStatus::Unavailable, 0)
            );
        }
    }
}
