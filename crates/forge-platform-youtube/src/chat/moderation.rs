use std::sync::Arc;

use forge_net::{ExpectedRefusal, GatewayFailure, GatewayRequest};
use forge_platform_core::PlatformError;
use forge_storage::{BanLedgerEntry, BanLedgerKey, BanLedgerRepo, BanOrigin, StorageError};
use forge_types::Secret;
use time::OffsetDateTime;

use crate::account::credentials::YouTubeBroadcaster;
use crate::api::data_api::{DataApiError, YouTubeDataApi, json_body, malformed};
use crate::broadcast::live_chat_id::LiveChatIdHandle;
use crate::chat::ban_ledger::{ban_ledger_key, expiry_after};

const BAN_COST: u32 = 200;
const MODERATOR_COST: u32 = 200;
const MODERATOR_LIST_COST: u32 = 50;
const MODERATOR_LIST_PAGE_SIZE: &str = "50";
const BANS_PATH: &str = "/liveChat/bans";
const BAN_ALREADY_LIFTED_STATUS: u16 = forge_net::status::NOT_FOUND;
const MODERATORS_PATH: &str = "/liveChat/moderators";
const MISSING_SCOPE: &str = "moderation scope missing";
const BANNED_OUTSIDE_FORGE: &str =
    "unban - this ban was issued outside forge, lift it in YouTube Studio";

use forge_platform_core::{PlatformFuture, TokenSource};
type BroadcasterSource = Arc<dyn Fn() -> PlatformFuture<YouTubeBroadcaster> + Send + Sync>;

pub struct YouTubeModeration {
    api: YouTubeDataApi,
    access_token_source: TokenSource,
    broadcaster_source: BroadcasterSource,
    live_chat_id: LiveChatIdHandle,
    ban_ledger: Arc<dyn BanLedgerRepo>,
}

impl YouTubeModeration {
    pub fn new(
        api: YouTubeDataApi,
        access_token_source: TokenSource,
        broadcaster_source: BroadcasterSource,
        live_chat_id: LiveChatIdHandle,
        ban_ledger: Arc<dyn BanLedgerRepo>,
    ) -> Self {
        Self {
            api,
            access_token_source,
            broadcaster_source,
            live_chat_id,
            ban_ledger,
        }
    }

    pub async fn ban(
        &self,
        channel_id: &str,
        display_name: Option<&str>,
    ) -> Result<(), PlatformError> {
        let ban_id = self.insert_ban(channel_id, None).await?;
        self.record_issued_ban(channel_id, display_name, ban_id, None)
            .await;
        Ok(())
    }

    pub async fn timeout(
        &self,
        channel_id: &str,
        duration_seconds: u32,
        display_name: Option<&str>,
    ) -> Result<(), PlatformError> {
        let ban_id = self.insert_ban(channel_id, Some(duration_seconds)).await?;
        self.record_issued_ban(channel_id, display_name, ban_id, Some(duration_seconds))
            .await;
        Ok(())
    }

    pub async fn unban(&self, channel_id: &str) -> Result<(), PlatformError> {
        let broadcaster = (self.broadcaster_source)().await?;
        let key = ban_ledger_key(&broadcaster.channel_id, channel_id);
        let ban_id = self
            .ban_ledger
            .get(&key, OffsetDateTime::now_utc())
            .await
            .map_err(ledger_failure)?
            .and_then(|entry| entry.platform_ban_id)
            .ok_or_else(|| PlatformError::Unsupported {
                feature: BANNED_OUTSIDE_FORGE.to_owned(),
            })?;

        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::delete(BANS_PATH)
            .label(BANS_PATH)
            .bearer(Secret::new(token))
            .query("id", ban_id)
            .expect_refusal(ExpectedRefusal::status(BAN_ALREADY_LIFTED_STATUS));

        match self.api.send(BAN_COST, request).await {
            Ok(_) | Err(DataApiError::Gateway(GatewayFailure::NotFound { .. })) => {
                self.forget_ban(&key).await;
                Ok(())
            }
            Err(e) => Err(e.into_platform_error(MISSING_SCOPE)),
        }
    }

    async fn record_issued_ban(
        &self,
        viewer_channel_id: &str,
        display_name: Option<&str>,
        ban_id: Option<String>,
        duration_seconds: Option<u32>,
    ) {
        let broadcaster = match (self.broadcaster_source)().await {
            Ok(broadcaster) => broadcaster,
            Err(error) => {
                tracing::warn!(
                    error = %crate::api::error_shape::redact_platform_error(&error),
                    "issued youtube ban not recorded in the ban ledger"
                );
                return;
            }
        };
        let key = ban_ledger_key(&broadcaster.channel_id, viewer_channel_id);
        let banned_at = OffsetDateTime::now_utc();
        let known_name = match self.ban_ledger.get(&key, banned_at).await {
            Ok(stored) => stored.map(|entry| entry.viewer_name),
            Err(error) => {
                tracing::warn!(%error, "youtube ban ledger lookup failed");
                None
            }
        };
        let entry = BanLedgerEntry {
            key,
            viewer_name: display_name
                .map(str::to_owned)
                .or(known_name)
                .unwrap_or_else(|| viewer_channel_id.to_owned()),
            reason: None,
            moderator: Some(broadcaster.channel_title).filter(|title| !title.is_empty()),
            banned_at,
            expires_at: duration_seconds
                .and_then(|seconds| expiry_after(banned_at, u64::from(seconds))),
            platform_ban_id: ban_id,
            origin: BanOrigin::IssuedByForge,
        };
        if let Err(error) = self.ban_ledger.upsert(&entry, banned_at).await {
            tracing::warn!(%error, "issued youtube ban not recorded in the ban ledger");
        }
    }

    async fn forget_ban(&self, key: &BanLedgerKey) {
        if let Err(error) = self.ban_ledger.remove(key).await {
            tracing::warn!(%error, "lifted youtube ban not removed from the ban ledger");
        }
    }

    pub async fn add_moderator(&self, channel_id: &str) -> Result<(), PlatformError> {
        let live_chat_id =
            self.live_chat_id
                .resolve()
                .await?
                .ok_or_else(|| PlatformError::Unsupported {
                    feature: "moderation - no active YouTube broadcast".to_owned(),
                })?;

        let payload = serde_json::json!({
            "snippet": {
                "liveChatId": live_chat_id,
                "moderatorDetails": { "channelId": channel_id },
            }
        });
        let body = json_body(&payload)?;
        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::post(MODERATORS_PATH)
            .label(MODERATORS_PATH)
            .bearer(Secret::new(token))
            .query("part", "snippet")
            .body(body);

        self.api
            .send(MODERATOR_COST, request)
            .await
            .map(drop)
            .map_err(|e| e.into_platform_error(MISSING_SCOPE))
    }

    pub async fn remove_moderator(&self, channel_id: &str) -> Result<(), PlatformError> {
        let moderator_id = self.resolve_moderator_id(channel_id).await?;

        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::delete(MODERATORS_PATH)
            .label(MODERATORS_PATH)
            .bearer(Secret::new(token))
            .query("id", moderator_id);

        self.api
            .send(MODERATOR_COST, request)
            .await
            .map(drop)
            .map_err(|e| e.into_platform_error(MISSING_SCOPE))
    }

    async fn resolve_moderator_id(&self, channel_id: &str) -> Result<String, PlatformError> {
        let live_chat_id =
            self.live_chat_id
                .resolve()
                .await?
                .ok_or_else(|| PlatformError::Unsupported {
                    feature: "moderation - no active YouTube broadcast".to_owned(),
                })?;

        let mut page_token: Option<String> = None;

        loop {
            let token = (self.access_token_source)().await?;
            let mut request = GatewayRequest::get(MODERATORS_PATH)
                .label(MODERATORS_PATH)
                .bearer(Secret::new(token))
                .query("part", "snippet")
                .query("liveChatId", live_chat_id.as_str())
                .query("maxResults", MODERATOR_LIST_PAGE_SIZE);
            if let Some(ref pt) = page_token {
                request = request.query("pageToken", pt.as_str());
            }

            let body: serde_json::Value = self
                .api
                .send(MODERATOR_LIST_COST, request)
                .await
                .map_err(|e| e.into_platform_error(MISSING_SCOPE))?
                .json()
                .map_err(malformed)?;

            if let Some(items) = body.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    let matches = item
                        .pointer("/snippet/moderatorDetails/channelId")
                        .and_then(|v| v.as_str())
                        == Some(channel_id);
                    if matches {
                        return item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .filter(|id| !id.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(|| malformed("moderator entry without an id"));
                    }
                }
            }

            page_token = body
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .map(str::to_owned);
            if page_token.is_none() {
                return Err(PlatformError::Unsupported {
                    feature: "remove moderator - target channel is not a moderator of this chat"
                        .to_owned(),
                });
            }
        }
    }

    async fn insert_ban(
        &self,
        channel_id: &str,
        duration_seconds: Option<u32>,
    ) -> Result<Option<String>, PlatformError> {
        let live_chat_id =
            self.live_chat_id
                .resolve()
                .await?
                .ok_or_else(|| PlatformError::Unsupported {
                    feature: "moderation - no active YouTube broadcast".to_owned(),
                })?;

        let mut ban_details = serde_json::json!({
            "liveChatId": live_chat_id,
            "type": if duration_seconds.is_some() { "temporary" } else { "permanent" },
            "bannedUserDetails": { "channelId": channel_id },
        });
        if let Some(secs) = duration_seconds {
            ban_details["banDurationSeconds"] = serde_json::json!(secs.to_string());
        }
        let payload = serde_json::json!({ "snippet": ban_details });
        let body = json_body(&payload)?;
        let token = (self.access_token_source)().await?;
        let request = GatewayRequest::post(BANS_PATH)
            .label(BANS_PATH)
            .bearer(Secret::new(token))
            .query("part", "snippet")
            .body(body);

        let created: serde_json::Value = self
            .api
            .send(BAN_COST, request)
            .await
            .map_err(|e| e.into_platform_error(MISSING_SCOPE))?
            .json()
            .map_err(malformed)?;
        Ok(created
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|id| !id.is_empty())
            .map(str::to_owned))
    }
}

fn ledger_failure(error: StorageError) -> PlatformError {
    PlatformError::Storage {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {

    use serde_json::json;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use rstest::rstest;

    use super::*;
    use crate::api::quota_state::{QuotaState, SharedQuota, today_pacific};
    use crate::chat::ban_ledger_test_support::{
        BroadcasterSource, LedgerOp, MemoryBanLedger, TEST_BROADCASTER_CHANNEL_ID,
        TEST_BROADCASTER_TITLE, broadcaster_source, signed_out_broadcaster_source,
        switchable_broadcaster_source, test_broadcaster,
    };

    const TOKEN_SENTINEL: &str = "yt-secret-token";
    const BAN_RESOURCE_ID: &str = "ban-resource-7";
    const MODERATOR_RESOURCE_ID: &str = "mod-resource-9";
    const TARGET_CHANNEL: &str = "UC-target";

    fn token_source() -> TokenSource {
        Arc::new(|| Box::pin(async { Ok(TOKEN_SENTINEL.to_owned()) }))
    }

    fn moderation_on(server: &MockServer) -> (YouTubeModeration, SharedQuota) {
        moderation_with(
            server,
            Arc::new(MemoryBanLedger::default()),
            broadcaster_source(),
        )
    }

    fn moderation_with(
        server: &MockServer,
        ledger: Arc<MemoryBanLedger>,
        broadcaster: BroadcasterSource,
    ) -> (YouTubeModeration, SharedQuota) {
        let handle = LiveChatIdHandle::new();
        handle.set(Some("lc-test".to_owned()));
        let quota = SharedQuota::new(QuotaState {
            last_reset_date: today_pacific(),
            ..QuotaState::default()
        });
        let moderation = YouTubeModeration::new(
            crate::endpoints_test_support::data_api_charging(&server.uri(), quota.clone()),
            token_source(),
            broadcaster,
            handle,
            ledger,
        );
        (moderation, quota)
    }

    fn target_key() -> BanLedgerKey {
        ban_ledger_key(TEST_BROADCASTER_CHANNEL_ID, TARGET_CHANNEL)
    }

    fn stored_ban(platform_ban_id: Option<&str>, origin: BanOrigin) -> BanLedgerEntry {
        BanLedgerEntry {
            key: target_key(),
            viewer_name: "Troll".to_owned(),
            reason: None,
            moderator: None,
            banned_at: OffsetDateTime::now_utc(),
            expires_at: None,
            platform_ban_id: platform_ban_id.map(str::to_owned),
            origin,
        }
    }

    fn seeded_ledger(entry: BanLedgerEntry) -> Arc<MemoryBanLedger> {
        let ledger = Arc::new(MemoryBanLedger::default());
        ledger.seed(entry);
        ledger
    }

    async fn mount_insert_returning(server: &MockServer, body: serde_json::Value) {
        Mock::given(method("POST"))
            .and(path("/liveChat/bans"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body))
            .mount(server)
            .await;
    }

    async fn mount_delete_status(server: &MockServer, status: u16) {
        Mock::given(method("DELETE"))
            .and(path("/liveChat/bans"))
            .respond_with(ResponseTemplate::new(status))
            .mount(server)
            .await;
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    fn mount_insert_ok(server: &MockServer) -> impl std::future::Future<Output = ()> + '_ {
        Mock::given(method("POST"))
            .and(path("/liveChat/bans"))
            .and(query_param("part", "snippet"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({"id": BAN_RESOURCE_ID})),
            )
            .mount(server)
    }

    async fn mount_list_single_page(server: &MockServer, channel_id: &str, resource_id: &str) {
        Mock::given(method("GET"))
            .and(path("/liveChat/moderators"))
            .respond_with(
                ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                    "items": [{
                        "id": resource_id,
                        "snippet": { "moderatorDetails": { "channelId": channel_id } },
                    }],
                })),
            )
            .mount(server)
            .await;
    }

    enum Issue {
        Ban,
        Timeout(u32),
    }

    async fn issue(
        moderation: &YouTubeModeration,
        issue: &Issue,
        display_name: Option<&str>,
    ) -> Result<(), PlatformError> {
        match issue {
            Issue::Ban => moderation.ban(TARGET_CHANNEL, display_name).await,
            Issue::Timeout(seconds) => {
                moderation
                    .timeout(TARGET_CHANNEL, *seconds, display_name)
                    .await
            }
        }
    }

    mod ban {
        use super::*;

        #[tokio::test]
        async fn posts_permanent_ban_for_target_channel() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.ban(TARGET_CHANNEL, None).await.unwrap();

            let req = &server.received_requests().await.unwrap()[0];
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["snippet"]["type"], "permanent");
            assert_eq!(
                body["snippet"]["bannedUserDetails"]["channelId"],
                TARGET_CHANNEL
            );
            assert!(
                body["snippet"].get("banDurationSeconds").is_none(),
                "permanent ban must not carry a duration"
            );
        }

        #[tokio::test]
        async fn charges_ban_cost() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let (moderation, quota) = moderation_on(&server);

            moderation.ban(TARGET_CHANNEL, None).await.unwrap();

            assert_eq!(
                quota.lock().await.used_today,
                BAN_COST,
                "a successful insert must charge the documented ban cost"
            );
        }
    }

    mod timeout {
        use super::*;

        #[tokio::test]
        async fn posts_temporary_ban_with_duration() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.timeout(TARGET_CHANNEL, 600, None).await.unwrap();

            let req = &server.received_requests().await.unwrap()[0];
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["snippet"]["type"], "temporary");
            assert_eq!(body["snippet"]["banDurationSeconds"], "600");
        }
    }

    mod add_moderator {
        use super::*;

        #[tokio::test]
        async fn inserts_target_channel_id() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveChat/moderators"))
                .and(query_param("part", "snippet"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({"id": MODERATOR_RESOURCE_ID})),
                )
                .expect(1)
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.add_moderator(TARGET_CHANNEL).await.unwrap();

            let req = &server.received_requests().await.unwrap()[0];
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(
                body["snippet"]["moderatorDetails"]["channelId"],
                TARGET_CHANNEL
            );
        }

        #[tokio::test]
        async fn charges_moderator_cost() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveChat/moderators"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({"id": MODERATOR_RESOURCE_ID})),
                )
                .mount(&server)
                .await;
            let (moderation, quota) = moderation_on(&server);

            moderation.add_moderator(TARGET_CHANNEL).await.unwrap();

            assert_eq!(quota.lock().await.used_today, MODERATOR_COST);
        }
    }

    mod remove_moderator {
        use super::*;

        #[tokio::test]
        async fn deletes_resolved_resource_id() {
            let server = MockServer::start().await;
            mount_list_single_page(&server, TARGET_CHANNEL, MODERATOR_RESOURCE_ID).await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/moderators"))
                .and(query_param("id", MODERATOR_RESOURCE_ID))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.remove_moderator(TARGET_CHANNEL).await.unwrap();

            let delete = server
                .received_requests()
                .await
                .unwrap()
                .into_iter()
                .find(|r| r.method == wiremock::http::Method::DELETE)
                .expect("a DELETE must reach the server");
            assert!(
                delete
                    .url
                    .query_pairs()
                    .any(|(k, v)| k == "id" && v == MODERATOR_RESOURCE_ID),
                "delete must target the resolved moderator resource id"
            );
        }
        #[rstest]
        #[case::id_absent(json!({ "snippet": { "moderatorDetails": { "channelId": TARGET_CHANNEL } } }))]
        #[case::id_empty(json!({
            "id": "",
            "snippet": { "moderatorDetails": { "channelId": TARGET_CHANNEL } },
        }))]
        #[tokio::test]
        async fn is_malformed_without_delete_when_entry_lacks_id(#[case] entry: serde_json::Value) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/liveChat/moderators"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({ "items": [entry] })),
                )
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            let err = moderation
                .remove_moderator(TARGET_CHANNEL)
                .await
                .unwrap_err();

            assert!(
                matches!(err, PlatformError::MalformedResponse { .. }),
                "{err:?}"
            );
            assert!(
                server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .all(|r| r.method != wiremock::http::Method::DELETE)
            );
        }

        #[tokio::test]
        async fn follows_page_token_to_second_page() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/liveChat/moderators"))
                .and(query_param_is_missing("pageToken"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "items": [{
                            "id": "mod-other",
                            "snippet": { "moderatorDetails": { "channelId": "UC-someone-else" } },
                        }],
                        "nextPageToken": "PAGE2",
                    })),
                )
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/liveChat/moderators"))
                .and(query_param("pageToken", "PAGE2"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "items": [{
                            "id": MODERATOR_RESOURCE_ID,
                            "snippet": { "moderatorDetails": { "channelId": TARGET_CHANNEL } },
                        }],
                    })),
                )
                .mount(&server)
                .await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/moderators"))
                .and(query_param("id", MODERATOR_RESOURCE_ID))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.remove_moderator(TARGET_CHANNEL).await.unwrap();

            let delete = server
                .received_requests()
                .await
                .unwrap()
                .into_iter()
                .find(|r| r.method == wiremock::http::Method::DELETE)
                .expect("a DELETE must reach the server");
            assert!(
                delete
                    .url
                    .query_pairs()
                    .any(|(k, v)| k == "id" && v == MODERATOR_RESOURCE_ID),
                "delete must target the id resolved on the paged-to second page"
            );
        }

        #[tokio::test]
        async fn is_unsupported_without_delete_when_target_is_not_moderator() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/liveChat/moderators"))
                .and(query_param_is_missing("pageToken"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "items": [{
                            "id": "mod-a",
                            "snippet": { "moderatorDetails": { "channelId": "UC-a" } },
                        }],
                        "nextPageToken": "PAGE2",
                    })),
                )
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/liveChat/moderators"))
                .and(query_param("pageToken", "PAGE2"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
                        "items": [{
                            "id": "mod-b",
                            "snippet": { "moderatorDetails": { "channelId": "UC-b" } },
                        }],
                    })),
                )
                .mount(&server)
                .await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/moderators"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            let err = moderation
                .remove_moderator(TARGET_CHANNEL)
                .await
                .unwrap_err();

            assert!(
                matches!(err, PlatformError::Unsupported { .. }),
                "expected Unsupported, got {err:?}"
            );
            assert!(
                server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .all(|r| r.method != wiremock::http::Method::DELETE),
                "a non-moderator must not trigger a DELETE"
            );
        }

        #[tokio::test]
        async fn charges_list_and_delete_cost() {
            let server = MockServer::start().await;
            mount_list_single_page(&server, TARGET_CHANNEL, MODERATOR_RESOURCE_ID).await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/moderators"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .mount(&server)
                .await;
            let (moderation, quota) = moderation_on(&server);

            moderation.remove_moderator(TARGET_CHANNEL).await.unwrap();

            assert_eq!(
                quota.lock().await.used_today,
                MODERATOR_LIST_COST + MODERATOR_COST,
            );
        }
    }

    mod issued_ban {
        use super::*;

        #[rstest]
        #[case::ban(Issue::Ban, json!({"id": BAN_RESOURCE_ID}), Some(BAN_RESOURCE_ID), None)]
        #[case::timeout(
            Issue::Timeout(600),
            json!({"id": BAN_RESOURCE_ID}),
            Some(BAN_RESOURCE_ID),
            Some(time::Duration::seconds(600))
        )]
        #[case::ban_without_id(Issue::Ban, json!({"id": ""}), None, None)]
        #[case::timeout_without_id(Issue::Timeout(1), json!({}), None, Some(time::Duration::SECOND))]
        #[tokio::test]
        async fn records_ban_id_term_and_moderator(
            #[case] issued: Issue,
            #[case] insert_body: serde_json::Value,
            #[case] expected_ban_id: Option<&str>,
            #[case] expected_term: Option<time::Duration>,
        ) {
            let server = MockServer::start().await;
            mount_insert_returning(&server, insert_body).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            let (moderation, _quota) =
                moderation_with(&server, Arc::clone(&ledger), broadcaster_source());

            let before = OffsetDateTime::now_utc();
            issue(&moderation, &issued, None).await.unwrap();
            let after = OffsetDateTime::now_utc();

            let row = ledger
                .stored(&target_key())
                .expect("the ban must be recorded");
            assert_eq!(row.origin, BanOrigin::IssuedByForge);
            assert_eq!(row.platform_ban_id.as_deref(), expected_ban_id);
            assert!(row.banned_at >= before && row.banned_at <= after);
            assert_eq!(
                row.expires_at.map(|expires_at| expires_at - row.banned_at),
                expected_term
            );
            assert_eq!(row.moderator.as_deref(), Some(TEST_BROADCASTER_TITLE));
            assert_eq!(row.viewer_name, TARGET_CHANNEL);
            assert_eq!(row.reason, None);
        }
        #[rstest]
        #[case::display_name(false, Some("Alice"), "Alice")]
        #[case::channel_id_fallback(false, None, TARGET_CHANNEL)]
        #[case::stored_name(true, None, "Troll")]
        #[case::display_over_stored(true, Some("Alice"), "Alice")]
        #[tokio::test]
        async fn names_viewer(
            #[values(Issue::Ban, Issue::Timeout(600))] issued: Issue,
            #[case] stored: bool,
            #[case] display_name: Option<&str>,
            #[case] expected: &str,
        ) {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            if stored {
                ledger.seed(stored_ban(None, BanOrigin::Observed));
            }
            let (moderation, _quota) =
                moderation_with(&server, Arc::clone(&ledger), broadcaster_source());

            issue(&moderation, &issued, display_name).await.unwrap();

            let row = ledger.stored(&target_key()).unwrap();
            assert_eq!(
                (row.viewer_name.as_str(), row.origin),
                (expected, BanOrigin::IssuedByForge)
            );
        }
        #[rstest]
        #[case::upsert_fails(Some(LedgerOp::Upsert), broadcaster_source())]
        #[case::get_fails(Some(LedgerOp::Get), broadcaster_source())]
        #[case::signed_out(None, signed_out_broadcaster_source())]
        #[tokio::test]
        async fn succeeds_when_recording_fails(
            #[values(Issue::Ban, Issue::Timeout(60))] issued: Issue,
            #[case] ledger_failure: Option<LedgerOp>,
            #[case] broadcaster: BroadcasterSource,
        ) {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let ledger = Arc::new(
                ledger_failure.map_or_else(MemoryBanLedger::default, MemoryBanLedger::failing_on),
            );
            let (moderation, _quota) = moderation_with(&server, ledger, broadcaster);

            let outcome = issue(&moderation, &issued, None).await;

            assert!(outcome.is_ok(), "{outcome:?}");
        }

        #[tokio::test]
        async fn is_recorded_when_name_lookup_fails() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(LedgerOp::Get));
            let (moderation, _quota) =
                moderation_with(&server, Arc::clone(&ledger), broadcaster_source());

            moderation.ban(TARGET_CHANNEL, None).await.unwrap();

            assert_eq!(
                ledger
                    .stored(&target_key())
                    .and_then(|row| row.platform_ban_id),
                Some(BAN_RESOURCE_ID.to_owned())
            );
        }
    }

    mod unban {
        use super::*;

        #[tokio::test]
        async fn deletes_ban_resource_recorded_by_prior_ban() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            Mock::given(method("DELETE"))
                .and(path("/liveChat/bans"))
                .and(query_param("id", BAN_RESOURCE_ID))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;
            let (moderation, _quota) = moderation_on(&server);

            moderation.ban(TARGET_CHANNEL, None).await.unwrap();
            moderation.unban(TARGET_CHANNEL).await.unwrap();

            let delete = server
                .received_requests()
                .await
                .unwrap()
                .into_iter()
                .find(|r| r.method == wiremock::http::Method::DELETE)
                .expect("a DELETE must reach the server");
            assert!(
                delete
                    .url
                    .query_pairs()
                    .any(|(k, v)| k == "id" && v == BAN_RESOURCE_ID),
                "unban must target the recorded ban resource id"
            );
        }
        #[rstest]
        #[case::no_row(None)]
        #[case::observed_row(Some(stored_ban(None, BanOrigin::Observed)))]
        #[tokio::test]
        async fn is_refused_without_request_when_ban_id_is_missing(
            #[case] seeded: Option<BanLedgerEntry>,
        ) {
            let server = MockServer::start().await;
            mount_delete_status(&server, reqwest::StatusCode::NO_CONTENT.as_u16()).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            if let Some(entry) = seeded {
                ledger.seed(entry);
            }
            let (moderation, quota) = moderation_with(&server, ledger, broadcaster_source());

            let err = moderation.unban(TARGET_CHANNEL).await.unwrap_err();

            assert!(
                matches!(&err, PlatformError::Unsupported { feature } if feature.contains("outside forge")),
                "{err:?}"
            );
            assert_eq!(
                (request_count(&server).await, quota.lock().await.used_today),
                (0, 0)
            );
        }
        #[rstest]
        #[case::ok(reqwest::StatusCode::OK)]
        #[case::no_content(reqwest::StatusCode::NO_CONTENT)]
        #[case::not_found(reqwest::StatusCode::NOT_FOUND)]
        #[tokio::test]
        async fn removes_ledger_row_when_ban_is_lifted_or_gone(
            #[case] status: reqwest::StatusCode,
        ) {
            let server = MockServer::start().await;
            mount_delete_status(&server, status.as_u16()).await;
            let ledger = seeded_ledger(stored_ban(Some(BAN_RESOURCE_ID), BanOrigin::IssuedByForge));
            let (moderation, _quota) =
                moderation_with(&server, Arc::clone(&ledger), broadcaster_source());

            let outcome = moderation.unban(TARGET_CHANNEL).await;

            assert!(outcome.is_ok(), "{outcome:?}");
            assert!(ledger.stored(&target_key()).is_none());
        }
        #[rstest]
        #[case::internal(reqwest::StatusCode::INTERNAL_SERVER_ERROR)]
        #[case::unavailable(reqwest::StatusCode::SERVICE_UNAVAILABLE)]
        #[tokio::test]
        async fn keeps_row_and_fails_on_server_error(#[case] status: reqwest::StatusCode) {
            let server = MockServer::start().await;
            mount_delete_status(&server, status.as_u16()).await;
            let ledger = seeded_ledger(stored_ban(Some(BAN_RESOURCE_ID), BanOrigin::IssuedByForge));
            let (moderation, _quota) =
                moderation_with(&server, Arc::clone(&ledger), broadcaster_source());

            let err = moderation.unban(TARGET_CHANNEL).await.unwrap_err();

            assert!(
                matches!(err, PlatformError::Http { status: got, .. } if got == status.as_u16()),
                "{err:?}"
            );
            assert!(ledger.stored(&target_key()).is_some());
        }

        #[tokio::test]
        async fn succeeds_when_row_removal_fails() {
            let server = MockServer::start().await;
            mount_delete_status(&server, reqwest::StatusCode::NO_CONTENT.as_u16()).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(LedgerOp::Remove));
            ledger.seed(stored_ban(Some(BAN_RESOURCE_ID), BanOrigin::IssuedByForge));
            let (moderation, _quota) = moderation_with(&server, ledger, broadcaster_source());

            let outcome = moderation.unban(TARGET_CHANNEL).await;

            assert!(outcome.is_ok(), "{outcome:?}");
        }

        #[tokio::test]
        async fn returns_storage_error_without_request_when_ledger_lookup_fails() {
            let server = MockServer::start().await;
            mount_delete_status(&server, reqwest::StatusCode::NO_CONTENT.as_u16()).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(LedgerOp::Get));
            let (moderation, quota) = moderation_with(&server, ledger, broadcaster_source());

            let err = moderation.unban(TARGET_CHANNEL).await.unwrap_err();

            assert!(matches!(err, PlatformError::Storage { .. }), "{err:?}");
            assert_eq!(request_count(&server).await, 0);
            assert_eq!(quota.lock().await.used_today, 0);
        }

        #[tokio::test]
        async fn requires_reauth_without_request_when_signed_out() {
            let server = MockServer::start().await;
            mount_delete_status(&server, reqwest::StatusCode::NO_CONTENT.as_u16()).await;
            let ledger = seeded_ledger(stored_ban(Some(BAN_RESOURCE_ID), BanOrigin::IssuedByForge));
            let (moderation, _quota) =
                moderation_with(&server, ledger, signed_out_broadcaster_source());

            let err = moderation.unban(TARGET_CHANNEL).await.unwrap_err();

            assert!(
                matches!(err, PlatformError::ReauthRequired { .. }),
                "{err:?}"
            );
            assert_eq!(request_count(&server).await, 0);
        }

        #[tokio::test]
        async fn ignores_previous_account_rows_after_switch() {
            let server = MockServer::start().await;
            mount_insert_ok(&server).await;
            mount_delete_status(&server, reqwest::StatusCode::NO_CONTENT.as_u16()).await;
            let account = Arc::new(std::sync::Mutex::new(test_broadcaster()));
            let ledger = Arc::new(MemoryBanLedger::default());
            let (moderation, _quota) = moderation_with(
                &server,
                Arc::clone(&ledger),
                switchable_broadcaster_source(Arc::clone(&account)),
            );
            moderation.ban(TARGET_CHANNEL, None).await.unwrap();
            *account.lock().unwrap() = YouTubeBroadcaster {
                channel_id: "UCsecond".to_owned(),
                channel_title: "Second".to_owned(),
            };

            let err = moderation.unban(TARGET_CHANNEL).await.unwrap_err();

            assert!(matches!(err, PlatformError::Unsupported { .. }), "{err:?}");
            assert!(
                server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .all(|r| r.method != wiremock::http::Method::DELETE),
                "the first account's ban id must not be deleted from the second account"
            );
            assert!(ledger.stored(&target_key()).is_some());
        }
        #[rstest]
        #[case::not_found(reqwest::StatusCode::NOT_FOUND, true, 0)]
        #[case::forbidden(reqwest::StatusCode::FORBIDDEN, false, 1)]
        #[tokio::test]
        async fn request_fail_is_suppressed_only_when_ban_is_already_gone(
            #[case] status: reqwest::StatusCode,
            #[case] lifted: bool,
            #[case] request_fails: usize,
        ) {
            let server = MockServer::start().await;
            mount_delete_status(&server, status.as_u16()).await;
            let bus = Arc::new(crate::endpoints_test_support::CapturingPublisher::default());
            let moderation = YouTubeModeration::new(
                crate::endpoints_test_support::data_api_with(
                    &server.uri(),
                    SharedQuota::default(),
                    Arc::clone(&bus) as Arc<dyn forge_events::EventPublisher>,
                ),
                token_source(),
                broadcaster_source(),
                LiveChatIdHandle::new(),
                seeded_ledger(stored_ban(Some(BAN_RESOURCE_ID), BanOrigin::IssuedByForge)),
            );

            let outcome = moderation.unban(TARGET_CHANNEL).await;

            assert_eq!(
                (outcome.is_ok(), bus.of_kind("request.fail").len()),
                (lifted, request_fails)
            );
        }
    }
}
