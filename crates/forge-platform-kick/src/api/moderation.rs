use std::sync::Arc;

use forge_net::{Gateway, GatewayRequest};
use forge_platform_core::PlatformError;
use forge_storage::{BanLedgerKey, BanLedgerRepo};
use time::{Duration, OffsetDateTime};

use crate::ban_ledger::{ban_ledger_key, issued_ban, timeout_term_minutes};
use crate::gateway::{RefusalReasons, authorized, json_body, platform_error};

const BANS_PATH: &str = "/moderation/bans";

const MODERATION_REFUSALS: RefusalReasons = RefusalReasons {
    unauthorized: "moderation token rejected (401)",
    forbidden: Some("moderation forbidden (403); check moderation:ban scope"),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BanSubject {
    pub target_user_id: u64,
    pub broadcaster_user_id: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BanNote<'a> {
    pub display_name: Option<&'a str>,
    pub reason: Option<&'a str>,
}

pub struct KickModeration {
    api: Gateway,
    ban_ledger: Arc<dyn BanLedgerRepo>,
}

impl KickModeration {
    pub fn new(api: Gateway, ban_ledger: Arc<dyn BanLedgerRepo>) -> Self {
        Self { api, ban_ledger }
    }

    pub async fn ban(
        &self,
        subject: BanSubject,
        note: BanNote<'_>,
        token: &str,
    ) -> Result<(), PlatformError> {
        self.post_ban(subject, None, note.reason, token).await?;
        self.record_issued_ban(subject, note, None).await;
        Ok(())
    }

    pub async fn timeout(
        &self,
        subject: BanSubject,
        duration_minutes: u32,
        note: BanNote<'_>,
        token: &str,
    ) -> Result<(), PlatformError> {
        self.post_ban(subject, Some(duration_minutes), note.reason, token)
            .await?;
        self.record_issued_ban(subject, note, Some(timeout_term_minutes(duration_minutes)))
            .await;
        Ok(())
    }

    pub async fn unban(&self, subject: BanSubject, token: &str) -> Result<(), PlatformError> {
        let body = serde_json::json!({
            "broadcaster_user_id": subject.broadcaster_user_id,
            "user_id": subject.target_user_id,
        });
        self.send_bans(GatewayRequest::delete(BANS_PATH), token, &body)
            .await?;
        self.forget_ban(&ban_ledger_key(
            subject.broadcaster_user_id,
            &subject.target_user_id.to_string(),
        ))
        .await;
        Ok(())
    }

    async fn post_ban(
        &self,
        subject: BanSubject,
        duration_minutes: Option<u32>,
        reason: Option<&str>,
        token: &str,
    ) -> Result<(), PlatformError> {
        let mut body = serde_json::json!({
            "broadcaster_user_id": subject.broadcaster_user_id,
            "user_id": subject.target_user_id,
        });
        if let Some(minutes) = duration_minutes {
            body["duration"] = serde_json::Value::from(minutes);
        }
        if let Some(reason) = reason {
            body["reason"] = serde_json::Value::from(reason);
        }

        self.send_bans(GatewayRequest::post(BANS_PATH), token, &body)
            .await
    }

    async fn send_bans(
        &self,
        request: GatewayRequest,
        token: &str,
        body: &serde_json::Value,
    ) -> Result<(), PlatformError> {
        let request = authorized(request, token, BANS_PATH).body(json_body(body)?);
        self.api
            .send(request)
            .await
            .map(drop)
            .map_err(|failure| platform_error(failure, MODERATION_REFUSALS))
    }

    async fn record_issued_ban(
        &self,
        subject: BanSubject,
        note: BanNote<'_>,
        term: Option<Duration>,
    ) {
        let viewer_id = subject.target_user_id.to_string();
        let key = ban_ledger_key(subject.broadcaster_user_id, &viewer_id);
        let banned_at = OffsetDateTime::now_utc();
        let known_name = match self.ban_ledger.get(&key, banned_at).await {
            Ok(stored) => stored.map(|entry| entry.viewer_name),
            Err(error) => {
                tracing::warn!(%error, "kick ban ledger lookup failed");
                None
            }
        };
        let entry = issued_ban(
            key,
            note.display_name
                .map(str::to_owned)
                .or(known_name)
                .unwrap_or(viewer_id),
            note.reason.map(str::to_owned),
            banned_at,
            term,
        );
        if let Err(error) = self.ban_ledger.upsert(&entry, banned_at).await {
            tracing::warn!(%error, "issued kick ban not recorded in the ban ledger");
        }
    }

    async fn forget_ban(&self, key: &BanLedgerKey) {
        if let Err(error) = self.ban_ledger.remove(key).await {
            tracing::warn!(%error, "lifted kick ban not removed from the ban ledger");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{LedgerOp, MemoryBanLedger};
    use forge_storage::{BanLedgerEntry, BanOrigin};
    use forge_types::PlatformId;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TARGET: u64 = 99;
    const BROADCASTER: u64 = 42;
    const SUBJECT: BanSubject = BanSubject {
        target_user_id: TARGET,
        broadcaster_user_id: BROADCASTER,
    };
    const BAN: Option<u32> = None;
    const TIMEOUT: Option<u32> = Some(10);

    fn moderation_on(server: &MockServer) -> KickModeration {
        KickModeration::new(
            crate::test_support::api_at(&server.uri()),
            crate::test_support::MemoryBanLedger::shared(),
        )
    }

    fn moderation_over(server: &MockServer, ledger: &Arc<MemoryBanLedger>) -> KickModeration {
        KickModeration::new(
            crate::test_support::api_at(&server.uri()),
            Arc::clone(ledger) as Arc<dyn BanLedgerRepo>,
        )
    }

    async fn last_body(server: &MockServer) -> serde_json::Value {
        let reqs = server.received_requests().await.unwrap();
        let body = reqs.last().unwrap().body.clone();
        serde_json::from_slice(&body).unwrap()
    }

    async fn server_answering(http_method: &str, status: u16) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method(http_method))
            .and(path("/moderation/bans"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        server
    }

    async fn issue_noted(
        moderation: &KickModeration,
        duration_minutes: Option<u32>,
        note: BanNote<'_>,
    ) -> Result<(), PlatformError> {
        match duration_minutes {
            None => moderation.ban(SUBJECT, note, "tok").await,
            Some(minutes) => moderation.timeout(SUBJECT, minutes, note, "tok").await,
        }
    }

    async fn issue(
        moderation: &KickModeration,
        duration_minutes: Option<u32>,
        reason: Option<&str>,
    ) -> Result<(), PlatformError> {
        issue_noted(
            moderation,
            duration_minutes,
            BanNote {
                display_name: None,
                reason,
            },
        )
        .await
    }

    mod ban {
        use super::*;

        #[tokio::test]
        async fn posts_ids_without_duration() {
            let server = server_answering("POST", 200).await;

            moderation_on(&server)
                .ban(SUBJECT, BanNote::default(), "tok")
                .await
                .unwrap();

            assert_eq!(
                last_body(&server).await,
                serde_json::json!({ "broadcaster_user_id": 42, "user_id": 99 })
            );
        }
    }

    mod timeout {
        use super::*;

        #[tokio::test]
        async fn posts_duration_minutes_with_ids() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/moderation/bans"))
                .and(body_string_contains("duration"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .expect(1)
                .mount(&server)
                .await;

            moderation_on(&server)
                .timeout(SUBJECT, 15, BanNote::default(), "tok")
                .await
                .unwrap();

            let body = last_body(&server).await;
            assert_eq!(
                (
                    &body["broadcaster_user_id"],
                    &body["user_id"],
                    &body["duration"]
                ),
                (
                    &serde_json::json!(42),
                    &serde_json::json!(99),
                    &serde_json::json!(15)
                )
            );
        }
    }

    mod unban {
        use super::*;

        #[tokio::test]
        async fn deletes_ban() {
            let server = MockServer::start().await;
            Mock::given(method("DELETE"))
                .and(path("/moderation/bans"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT))
                .expect(1)
                .mount(&server)
                .await;

            let result = moderation_on(&server).unban(SUBJECT, "tok").await;

            assert!(result.is_ok(), "{result:?}");
        }
    }

    mod body {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::given(Some("spam"))]
        #[case::omitted(None)]
        #[tokio::test]
        async fn carries_reason_only_when_given(
            #[case] reason: Option<&str>,
            #[values(BAN, TIMEOUT)] penalty: Option<u32>,
        ) {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::default());

            issue(&moderation_over(&server, &ledger), penalty, reason)
                .await
                .unwrap();

            let body = last_body(&server).await;
            assert_eq!(
                body.get("reason").and_then(serde_json::Value::as_str),
                reason
            );
        }
    }

    mod ledger {
        use rstest::rstest;

        use super::*;

        fn target_key() -> BanLedgerKey {
            BanLedgerKey {
                platform: PlatformId::Kick,
                channel_id: "42".to_owned(),
                viewer_id: "99".to_owned(),
            }
        }

        fn standing_row(viewer_name: &str, origin: BanOrigin) -> BanLedgerEntry {
            BanLedgerEntry {
                key: target_key(),
                viewer_name: viewer_name.to_owned(),
                reason: None,
                moderator: Some("ModAlice".to_owned()),
                banned_at: OffsetDateTime::now_utc() - time::Duration::minutes(1),
                expires_at: None,
                platform_ban_id: None,
                origin,
            }
        }

        #[tokio::test]
        async fn records_issued_ban() {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            let before = OffsetDateTime::now_utc();

            issue(&moderation_over(&server, &ledger), BAN, Some("spam"))
                .await
                .unwrap();

            let stored = ledger.stored(&target_key()).unwrap();
            assert!(stored.banned_at >= before);
            assert_eq!(
                stored,
                BanLedgerEntry {
                    key: target_key(),
                    viewer_name: "99".to_owned(),
                    reason: Some("spam".to_owned()),
                    moderator: None,
                    banned_at: stored.banned_at,
                    expires_at: None,
                    platform_ban_id: None,
                    origin: BanOrigin::IssuedByForge,
                }
            );
        }

        #[rstest]
        #[case::permanent(None, None)]
        #[case::one_minute(Some(1), Some(time::Duration::seconds(60)))]
        #[case::fifteen_minutes(Some(15), Some(time::Duration::seconds(900)))]
        #[case::one_week(Some(10080), Some(time::Duration::seconds(604_800)))]
        #[tokio::test]
        async fn term_matches_posted_duration(
            #[case] duration_minutes: Option<u32>,
            #[case] expected_term: Option<time::Duration>,
        ) {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::default());

            issue(&moderation_over(&server, &ledger), duration_minutes, None)
                .await
                .unwrap();

            let stored = ledger.stored(&target_key()).unwrap();
            assert_eq!(
                stored
                    .expires_at
                    .map(|expires_at| expires_at - stored.banned_at),
                expected_term
            );
        }

        #[rstest]
        #[case::display_name_only(None, Some("Alice"), "Alice")]
        #[case::no_name(None, None, "99")]
        #[case::stored_name_only(Some("Troll"), None, "Troll")]
        #[case::display_name_over_stored_name(Some("Troll"), Some("Alice"), "Alice")]
        #[tokio::test]
        async fn names_viewer_by_display_name_then_stored_name_then_id(
            #[case] stored_name: Option<&str>,
            #[case] display_name: Option<&str>,
            #[case] expected: &str,
            #[values(BAN, TIMEOUT)] penalty: Option<u32>,
        ) {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            if let Some(name) = stored_name {
                ledger.seed(standing_row(name, BanOrigin::Observed));
            }

            issue_noted(
                &moderation_over(&server, &ledger),
                penalty,
                BanNote {
                    display_name,
                    reason: None,
                },
            )
            .await
            .unwrap();

            let stored = ledger.stored(&target_key()).unwrap();
            assert_eq!(
                (stored.viewer_name.as_str(), stored.origin),
                (expected, BanOrigin::IssuedByForge)
            );
        }

        #[rstest]
        #[case::bad_request_ban(400, BAN)]
        #[case::unauthorized_ban(401, BAN)]
        #[case::forbidden_timeout(403, TIMEOUT)]
        #[case::throttled_ban(429, BAN)]
        #[case::server_error_timeout(500, TIMEOUT)]
        #[tokio::test]
        async fn skips_rejected_request(#[case] status: u16, #[case] penalty: Option<u32>) {
            let server = server_answering("POST", status).await;
            let ledger = Arc::new(MemoryBanLedger::default());

            let result = issue(&moderation_over(&server, &ledger), penalty, None).await;

            assert_eq!((result.is_err(), ledger.row_count()), (true, 0));
        }

        #[rstest]
        #[case::upsert_on_ban(LedgerOp::Upsert, BAN)]
        #[case::upsert_on_timeout(LedgerOp::Upsert, TIMEOUT)]
        #[case::lookup_on_ban(LedgerOp::Get, BAN)]
        #[tokio::test]
        async fn failure_never_fails_request(
            #[case] failing: LedgerOp,
            #[case] penalty: Option<u32>,
        ) {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(failing));

            let result = issue(&moderation_over(&server, &ledger), penalty, None).await;

            assert!(result.is_ok(), "{result:?}");
        }

        #[tokio::test]
        async fn records_numeric_id_when_name_lookup_fails() {
            let server = server_answering("POST", 200).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(LedgerOp::Get));

            issue(&moderation_over(&server, &ledger), BAN, None)
                .await
                .unwrap();

            assert_eq!(
                ledger.stored(&target_key()).map(|entry| entry.viewer_name),
                Some("99".to_owned())
            );
        }

        #[tokio::test]
        async fn unban_removes_row() {
            let server = server_answering("DELETE", 204).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            ledger.seed(standing_row("Troll", BanOrigin::IssuedByForge));

            moderation_over(&server, &ledger)
                .unban(SUBJECT, "tok")
                .await
                .unwrap();

            assert_eq!(ledger.stored(&target_key()), None);
        }

        #[rstest]
        #[case::bad_request(400)]
        #[case::unauthorized(401)]
        #[case::throttled(429)]
        #[case::server_error(500)]
        #[tokio::test]
        async fn rejected_unban_keeps_row(#[case] status: u16) {
            let server = server_answering("DELETE", status).await;
            let ledger = Arc::new(MemoryBanLedger::default());
            ledger.seed(standing_row("Troll", BanOrigin::IssuedByForge));

            let result = moderation_over(&server, &ledger)
                .unban(SUBJECT, "tok")
                .await;

            assert_eq!(
                (result.is_err(), ledger.stored(&target_key()).is_some()),
                (true, true)
            );
        }

        #[tokio::test]
        async fn unban_succeeds_when_row_removal_fails() {
            let server = server_answering("DELETE", 204).await;
            let ledger = Arc::new(MemoryBanLedger::failing_on(LedgerOp::Remove));

            let result = moderation_over(&server, &ledger)
                .unban(SUBJECT, "tok")
                .await;

            assert!(result.is_ok(), "{result:?}");
        }
    }
}
