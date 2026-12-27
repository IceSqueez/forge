use crate::error::TwitchError;
use serde::{Deserialize, Serialize};
use tracing::debug;

use super::TwitchBotAccount;
use crate::chat::refusal_text;
use crate::credentials::load;
use crate::helix::{HelixMethod, HelixRequest};
use forge_net::status::BAD_REQUEST;

const MODERATORS_PATH: &str = "/helix/moderation/moderators";
const ALREADY_MODERATOR_MARKER: &str = "already";
const BOT_BANNED_MARKER: &str = "banned";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BotModerator {
    Unknown,
    Moderator,
    NotModerator,
}

impl TwitchBotAccount {
    pub(crate) async fn refresh_moderator_status(&self) {
        let transport = &self.broadcaster_transport;
        let Some(bot_id) = self.connected_user_id() else {
            return;
        };
        let generation = self.streamer_generation();
        let Ok(Some(broadcaster)) = load(self.repo.as_ref()).await else {
            return;
        };
        let request = HelixRequest::new(HelixMethod::Get, MODERATORS_PATH)
            .query("broadcaster_id", broadcaster.user_id)
            .query("user_id", bot_id);
        match transport.execute(request).await {
            Ok(body) => {
                let listed = body["data"].as_array().is_some_and(|data| !data.is_empty());
                let moderator = if listed {
                    BotModerator::Moderator
                } else {
                    BotModerator::NotModerator
                };
                self.set_moderator(moderator, generation);
            }
            Err(e) => debug!(error = %e, "bot moderator status could not be determined"),
        }
    }

    pub async fn make_moderator(&self) -> Result<(), TwitchError> {
        let transport = &self.broadcaster_transport;
        let bot_id = self
            .connected_user_id()
            .ok_or(TwitchError::BotNotSignedIn)?;
        let generation = self.streamer_generation();
        let broadcaster = load(self.repo.as_ref())
            .await
            .map_err(|e| TwitchError::ModeratorUnavailable(e.to_string()))?
            .ok_or(TwitchError::BroadcasterReauthRequired)?;
        let request = HelixRequest::new(HelixMethod::Post, MODERATORS_PATH)
            .query("broadcaster_id", broadcaster.user_id)
            .query("user_id", bot_id)
            .expect_status_with_excerpt(BAD_REQUEST, ALREADY_MODERATOR_MARKER);
        match transport.execute(request).await {
            Ok(_) => {
                self.set_moderator(BotModerator::Moderator, generation);
                Ok(())
            }
            Err(TwitchError::ReauthRequired) => Err(TwitchError::BroadcasterReauthRequired),
            Err(TwitchError::Http { status, body }) => {
                self.classify_rejection(status, &body, generation)
            }
            Err(TwitchError::RateLimited) => Err(TwitchError::ModeratorRefused(
                "Twitch is rate limiting moderator changes; try again shortly".to_owned(),
            )),
            Err(other) => Err(TwitchError::ModeratorUnavailable(other.to_string())),
        }
    }

    fn classify_rejection(
        &self,
        status: u16,
        body: &str,
        generation: u64,
    ) -> Result<(), TwitchError> {
        let reason = refusal_text(body);
        let lowered = reason.to_lowercase();
        if status == forge_net::status::UNPROCESSABLE_ENTITY {
            return Err(TwitchError::BotIsVip);
        }
        if status == BAD_REQUEST {
            if lowered.contains(ALREADY_MODERATOR_MARKER) {
                self.set_moderator(BotModerator::Moderator, generation);
                return Ok(());
            }
            if lowered.contains(BOT_BANNED_MARKER) {
                return Err(TwitchError::BotBanned);
            }
        }
        Err(TwitchError::ModeratorRefused(reason))
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use std::sync::Arc;

    use rstest::rstest;
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::test_support::bot_account::{BOT_LOGIN, BOT_USER_ID, BotHarness};
    use crate::test_support::{MockTransport, REQUEST_FAIL_KIND, SELF_USER_ID, observed_helix_at};
    use crate::vocabulary::event_kinds::BOT_STATUS_CHANGED as BOT_STATUS_CHANGED_KIND;

    type Reply = Result<serde_json::Value, TwitchError>;
    type Expectation = fn(&Result<(), TwitchError>) -> bool;

    fn listed() -> Reply {
        Ok(serde_json::json!({"data": [{"user_id": BOT_USER_ID, "user_login": BOT_LOGIN}]}))
    }

    fn unlisted() -> Reply {
        Ok(serde_json::json!({"data": []}))
    }

    fn http(status: u16, message: &str) -> Reply {
        Err(TwitchError::Http {
            status,
            body: serde_json::json!({"status": status, "message": message}).to_string(),
        })
    }

    async fn connected_with(broadcaster_responses: Vec<Reply>) -> (BotHarness, Arc<MockTransport>) {
        let harness = BotHarness::connected().await;
        let broadcaster = Arc::new(MockTransport::returning_sequence(broadcaster_responses));
        harness.broadcaster.route_to(Arc::clone(&broadcaster) as _);
        (harness, broadcaster)
    }

    mod moderator_lookup {
        use super::*;

        #[rstest]
        #[case::listed(listed(), BotModerator::Moderator)]
        #[case::unlisted(unlisted(), BotModerator::NotModerator)]
        #[case::server_error(
            Err(TwitchError::Http { status: 500, body: "boom".to_owned() }),
            BotModerator::Unknown
        )]
        #[tokio::test]
        async fn classifies_bot_from_moderator_list(
            #[case] response: Reply,
            #[case] expected: BotModerator,
        ) {
            let (harness, _) = connected_with(vec![response]).await;

            harness.bot.refresh_moderator_status().await;

            assert_eq!(harness.bot.moderator_status(), expected);
        }

        #[tokio::test]
        async fn queries_moderators_of_broadcaster_for_bot() {
            let (harness, broadcaster) = connected_with(vec![listed()]).await;

            harness.bot.refresh_moderator_status().await;

            let lookup = broadcaster.last_request();
            assert_eq!(
                (
                    lookup.method,
                    lookup.path,
                    lookup
                        .query
                        .contains(&("broadcaster_id".to_owned(), SELF_USER_ID.to_owned())),
                    lookup
                        .query
                        .contains(&("user_id".to_owned(), BOT_USER_ID.to_owned()))
                ),
                (HelixMethod::Get, MODERATORS_PATH, true, true)
            );
        }
    }

    mod sync_status {
        use super::*;

        #[rstest]
        #[case::valid_token(200, 1)]
        #[case::rejected_token(401, 0)]
        #[tokio::test]
        async fn looks_up_moderator_only_for_usable_bot(
            #[case] validate_status: u16,
            #[case] expected_lookups: usize,
        ) {
            let harness = BotHarness::with_bot_row().await;
            let broadcaster = Arc::new(MockTransport::returning(listed()));
            harness.broadcaster.route_to(Arc::clone(&broadcaster) as _);
            harness
                .mount_validate(
                    validate_status,
                    crate::auth::TWITCH_BOT_SCOPES,
                    crate::test_support::bot_account::CLIENT_ID,
                )
                .await;

            harness.bot.sync_status().await;

            assert_eq!(broadcaster.call_count(), expected_lookups);
        }
    }

    mod status_event {
        use super::*;

        #[tokio::test]
        async fn publishes_moderator_only_change() {
            let (harness, _broadcaster) = connected_with(vec![listed(), listed()]).await;

            harness.bot.refresh_moderator_status().await;
            harness.bot.refresh_moderator_status().await;

            let payloads: Vec<serde_json::Value> = harness
                .bus
                .of_kind(BOT_STATUS_CHANGED_KIND)
                .into_iter()
                .map(|event| event.payload)
                .collect();
            assert_eq!(
                payloads,
                vec![
                    serde_json::json!({"status": "connected", "login": BOT_LOGIN, "moderator": "unknown"}),
                    serde_json::json!({"status": "connected", "login": BOT_LOGIN, "moderator": "moderator"}),
                ]
            );
        }
    }

    mod adopt_grant {
        use super::*;

        #[tokio::test]
        async fn looks_up_moderator_status() {
            let harness = BotHarness::without_bot_row().await;
            harness
                .broadcaster
                .route_to(Arc::new(MockTransport::returning(listed())));
            let bundle = crate::auth::TwitchAuthBundle {
                access_token: forge_types::OAuthToken::new("grant_access"),
                refresh_token: None,
                user_info: crate::auth::UserInfo {
                    id: BOT_USER_ID.to_owned(),
                    login: BOT_LOGIN.to_owned(),
                },
                expires_at: None,
            };

            harness.bot.adopt_grant(bundle).await.unwrap();

            assert_eq!(harness.bot.moderator_status(), BotModerator::Moderator);
        }
    }

    mod logout {
        use super::*;

        #[tokio::test]
        async fn resets_moderator_status_to_unknown() {
            let (harness, _broadcaster) = connected_with(vec![listed()]).await;
            harness.bot.refresh_moderator_status().await;
            harness
                .mount("POST", "/revoke", ResponseTemplate::new(StatusCode::OK))
                .await;

            harness.bot.logout().await.unwrap();

            assert_eq!(harness.bot.moderator_status(), BotModerator::Unknown);
        }
    }

    mod make_moderator {
        use super::*;

        #[rstest]
        #[case::added(Ok(serde_json::Value::Null), |r: &Result<(), TwitchError>| r.is_ok(), BotModerator::Moderator)]
        #[case::already_moderator(http(400, "user is already a mod"), |r: &Result<(), TwitchError>| r.is_ok(), BotModerator::Moderator)]
        #[case::already_moderator_any_case(
            http(400, "The user is ALREADY a moderator"),
            |r: &Result<(), TwitchError>| r.is_ok(),
            BotModerator::Moderator
        )]
        #[case::bot_banned(
            http(400, "The user is banned from this channel"),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::BotBanned)),
            BotModerator::Unknown
        )]
        #[case::target_refused(
            http(400, "Invalid urban_bot target"),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::ModeratorRefused(_))),
            BotModerator::Unknown
        )]
        #[case::bot_vip(
            http(422, "user is a vip"),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::BotIsVip)),
            BotModerator::Unknown
        )]
        #[case::streamer_reauth(
            Err(TwitchError::ReauthRequired),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::BroadcasterReauthRequired)),
            BotModerator::Unknown
        )]
        #[case::missing_user_id(
            http(400, "Missing user_id"),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::ModeratorRefused(m)) if m == "Missing user_id"),
            BotModerator::Unknown
        )]
        #[case::rate_limited(
            Err(TwitchError::RateLimited),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::ModeratorRefused(_))),
            BotModerator::Unknown
        )]
        #[case::transport(
            Err(TwitchError::Transport("offline".to_owned())),
            |r: &Result<(), TwitchError>| matches!(r, Err(TwitchError::ModeratorUnavailable(_))),
            BotModerator::Unknown
        )]
        #[tokio::test]
        async fn maps_twitch_answer_to_outcome(
            #[case] response: Reply,
            #[case] expected: Expectation,
            #[case] status_after: BotModerator,
        ) {
            let (harness, _) = connected_with(vec![response]).await;

            let result = harness.bot.make_moderator().await;

            assert!(
                expected(&result) && harness.bot.moderator_status() == status_after,
                "{result:?}, moderator {:?}",
                harness.bot.moderator_status()
            );
        }

        #[tokio::test]
        async fn posts_bot_user_id() {
            let (harness, broadcaster) = connected_with(vec![Ok(serde_json::Value::Null)]).await;

            harness.bot.make_moderator().await.unwrap();

            let request = broadcaster.last_request();
            assert_eq!(
                (
                    request.method,
                    request
                        .query
                        .contains(&("user_id".to_owned(), BOT_USER_ID.to_owned()))
                ),
                (HelixMethod::Post, true)
            );
        }

        #[tokio::test]
        async fn fails_without_helix_call_when_bot_not_signed_in() {
            let harness = BotHarness::without_bot_row().await;
            let broadcaster = Arc::new(MockTransport::returning(Ok(serde_json::Value::Null)));
            harness.broadcaster.route_to(Arc::clone(&broadcaster) as _);

            let without_bot = harness.bot.make_moderator().await;

            assert!(
                matches!(without_bot, Err(TwitchError::BotNotSignedIn))
                    && broadcaster.call_count() == 0,
                "{without_bot:?}"
            );
        }

        fn refusal(status: StatusCode, message: &str) -> ResponseTemplate {
            ResponseTemplate::new(status.as_u16()).set_body_json(
                serde_json::json!({"error": "x", "status": status.as_u16(), "message": message}),
            )
        }

        #[rstest]
        #[case::already_moderator(refusal(StatusCode::BAD_REQUEST, "user is already a mod"), 0)]
        #[case::already_moderator_any_case(
            refusal(StatusCode::BAD_REQUEST, "The user is ALREADY a moderator"),
            0
        )]
        #[case::bot_banned(
            refusal(StatusCode::BAD_REQUEST, "The user is banned from this channel"),
            1
        )]
        #[case::bot_vip(refusal(StatusCode::UNPROCESSABLE_ENTITY, "user is already a vip"), 1)]
        #[tokio::test]
        async fn publishes_request_fail_unless_already_moderator(
            #[case] reply: ResponseTemplate,
            #[case] request_fails: usize,
        ) {
            let harness = BotHarness::connected().await;
            harness.mount("POST", MODERATORS_PATH, reply).await;
            let (transport, bus) = observed_helix_at(&harness.server.uri());
            harness.broadcaster.route_to(transport);

            let _outcome = harness.bot.make_moderator().await;

            assert_eq!(bus.of_kind(REQUEST_FAIL_KIND).len(), request_fails);
        }
    }
}
