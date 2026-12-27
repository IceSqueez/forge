mod login;
mod moderator;
mod role_port;
mod role_snapshot;
mod sign_in_port;
mod validate;

use forge_types::RecoverRwLock;
use std::sync::{Arc, RwLock};

use forge_events::{EventPublisher, EventSource, TypedEvent};
use forge_net::Gateway;
use forge_platform_core::AccountRolesSignal;
use forge_storage::CredentialsRepo;
use tracing::{info, warn};

use crate::credentials::{TWITCH_BOT_CREDENTIAL_ID, load, load_at};
use crate::credentials_manager::{StoredLoginFollower, TwitchCredentialsManager};
use crate::helix::{HelixHttpTransport, HelixTokenRefresher, HelixTokenSource, HelixTransport};
use crate::oauth_client::TwitchOAuthClient;
use crate::vocabulary::BotStatusChanged;
use validate::{TokenValidator, TokenVerdict};

pub(crate) use moderator::BotModerator;
pub(crate) use role_port::TwitchAccountRoles;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BotStatus {
    NotConnected,
    Connected { login: String },
    ReauthRequired { login: String },
}

impl BotStatus {
    pub(crate) fn login(&self) -> Option<&str> {
        match self {
            Self::NotConnected => None,
            Self::Connected { login } | Self::ReauthRequired { login } => Some(login),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotUnavailable {
    NotConnected,
    ReauthRequired,
    StorageFailure,
}

impl std::fmt::Display for BotUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotConnected => "no bot account signed in",
            Self::ReauthRequired => "bot account needs to sign in again",
            Self::StorageFailure => "bot credentials could not be read",
        })
    }
}

pub(crate) struct BotIdentity {
    pub(crate) user_id: String,
    pub(crate) login: String,
    pub(crate) transport: Arc<dyn HelixTransport>,
}

struct BotState {
    status: BotStatus,
    user_id: Option<String>,
    token_rejected: bool,
    moderator: BotModerator,
    streamer_login: Option<String>,
    streamer_generation: u64,
}

pub struct TwitchBotAccount {
    repo: Arc<dyn CredentialsRepo>,
    manager: Arc<TwitchCredentialsManager>,
    transport: Arc<dyn HelixTransport>,
    validator: TokenValidator,
    oauth: TwitchOAuthClient,
    helix: Gateway,
    bus: Arc<dyn EventPublisher>,
    state: RwLock<BotState>,
    broadcaster_transport: Arc<dyn HelixTransport>,
    roles: AccountRolesSignal,
}

impl TwitchBotAccount {
    pub fn new(
        repo: Arc<dyn CredentialsRepo>,
        oauth: TwitchOAuthClient,
        bus: Arc<dyn EventPublisher>,
        helix: Gateway,
        broadcaster_transport: Arc<dyn HelixTransport>,
    ) -> Arc<Self> {
        let client_id = oauth.client_id().to_owned();
        let manager = Arc::new(TwitchCredentialsManager::for_bot(
            oauth.clone(),
            Arc::clone(&repo),
        ));
        let transport: Arc<dyn HelixTransport> = Arc::new(
            HelixHttpTransport::new(
                helix.clone(),
                client_id.clone(),
                Arc::clone(&manager) as Arc<dyn HelixTokenSource>,
            )
            .with_refresher(Arc::clone(&manager) as Arc<dyn HelixTokenRefresher>),
        );
        Arc::new(Self {
            repo,
            manager,
            transport,
            validator: TokenValidator::new(oauth.clone()),
            oauth,
            helix,
            bus,
            state: RwLock::new(BotState {
                status: BotStatus::NotConnected,
                user_id: None,
                token_rejected: false,
                moderator: BotModerator::Unknown,
                streamer_login: None,
                streamer_generation: 0,
            }),
            broadcaster_transport,
            roles: AccountRolesSignal::new(role_snapshot::roles_snapshot(
                &BotStatus::NotConnected,
                BotModerator::Unknown,
                None,
            )),
        })
    }

    pub(crate) fn moderator_status(&self) -> BotModerator {
        self.state.read_recover().moderator
    }

    pub(crate) fn connected_user_id(&self) -> Option<String> {
        self.state.read_recover().user_id.clone()
    }

    pub async fn sync_status(&self) {
        self.refresh_streamer_login().await;
        let stored = match load_at(self.repo.as_ref(), TWITCH_BOT_CREDENTIAL_ID).await {
            Ok(stored) => stored,
            Err(e) => {
                warn!(error = %e, "bot credential unreadable");
                return;
            }
        };
        let Some(stored) = stored else {
            self.set_state(BotStatus::NotConnected, None);
            return;
        };
        let usable = match self.manager.get_valid_access_token().await {
            Ok(token) => self.validator.check(&token).await != TokenVerdict::Invalid,
            Err(forge_platform_core::PlatformError::ReauthRequired { .. }) => false,
            Err(_) => true,
        };
        let status = if usable {
            BotStatus::Connected {
                login: stored.login,
            }
        } else {
            BotStatus::ReauthRequired {
                login: stored.login,
            }
        };
        let connected = matches!(status, BotStatus::Connected { .. });
        self.set_state(status, Some(stored.user_id));
        if connected {
            self.refresh_moderator_status().await;
        }
    }

    pub(crate) async fn identity(&self) -> Result<BotIdentity, BotUnavailable> {
        let stored = match load_at(self.repo.as_ref(), TWITCH_BOT_CREDENTIAL_ID).await {
            Ok(Some(stored)) => stored,
            Ok(None) => return Err(BotUnavailable::NotConnected),
            Err(e) => {
                warn!(error = %e, "bot credential unreadable");
                return Err(BotUnavailable::StorageFailure);
            }
        };
        if self.token_known_rejected() {
            return Err(BotUnavailable::ReauthRequired);
        }
        Ok(BotIdentity {
            user_id: stored.user_id,
            login: stored.login,
            transport: Arc::clone(&self.transport),
        })
    }

    fn token_known_rejected(&self) -> bool {
        let guard = self.state.read_recover();
        guard.token_rejected || matches!(guard.status, BotStatus::ReauthRequired { .. })
    }

    pub(crate) fn mark_reauth_required(&self) {
        let changed = {
            let mut guard = self.state.write_recover();
            guard.token_rejected = true;
            let Some(login) = guard.status.login().map(str::to_owned) else {
                return;
            };
            let status = BotStatus::ReauthRequired { login };
            let changed = guard.status != status;
            guard.status = status;
            changed
        };
        if changed {
            self.publish_status();
        }
    }

    pub(crate) async fn token_confirmed_invalid(&self) -> bool {
        match self.manager.get_valid_access_token().await {
            Ok(token) => self.validator.check(&token).await == TokenVerdict::Invalid,
            Err(forge_platform_core::PlatformError::ReauthRequired { .. }) => true,
            Err(_) => false,
        }
    }

    fn set_state(&self, status: BotStatus, user_id: Option<String>) {
        let changed = {
            let mut guard = self.state.write_recover();
            let changed = guard.status != status;
            if status == BotStatus::NotConnected {
                guard.moderator = BotModerator::Unknown;
            }
            guard.status = status;
            guard.user_id = user_id;
            guard.token_rejected = false;
            changed
        };
        if changed {
            self.publish_status();
        }
    }

    fn streamer_generation(&self) -> u64 {
        self.state.read_recover().streamer_generation
    }

    fn set_moderator(&self, moderator: BotModerator, checked_generation: u64) {
        let changed = {
            let mut guard = self.state.write_recover();
            if guard.streamer_generation != checked_generation {
                return;
            }
            let changed = guard.moderator != moderator;
            guard.moderator = moderator;
            changed
        };
        if changed {
            self.publish_status();
        }
    }

    async fn refresh_streamer_login(&self) {
        let streamer_login = match load(self.repo.as_ref()).await {
            Ok(stored) => stored.map(|stored| stored.login),
            Err(e) => {
                warn!(error = %e, "streamer credential unreadable");
                return;
            }
        };
        self.set_streamer_login(streamer_login);
    }

    fn set_streamer_login(&self, streamer_login: Option<String>) -> bool {
        let streamer_login = streamer_login.filter(|login| !login.is_empty());
        let moderator_forgotten = {
            let mut guard = self.state.write_recover();
            if guard.streamer_login == streamer_login {
                return false;
            }
            guard.streamer_login = streamer_login;
            guard.streamer_generation += 1;
            let forgotten = guard.moderator != BotModerator::Unknown;
            guard.moderator = BotModerator::Unknown;
            forgotten
        };
        if moderator_forgotten {
            self.publish_status();
        } else {
            self.publish_roles();
        }
        true
    }

    fn publish_roles(&self) {
        let snapshot = {
            let guard = self.state.read_recover();
            role_snapshot::roles_snapshot(
                &guard.status,
                guard.moderator,
                guard.streamer_login.as_deref(),
            )
        };
        self.roles.update(|current| *current = snapshot);
    }

    fn publish_status(&self) {
        self.publish_roles();
        let (status, moderator) = {
            let guard = self.state.read_recover();
            (guard.status.clone(), guard.moderator)
        };
        let changed = BotStatusChanged::new(&status, moderator);
        info!(
            status = ?changed.status,
            moderator = ?changed.moderator,
            "twitch bot account status changed"
        );
        changed.publish(self.bus.as_ref(), EventSource::Twitch, None);
    }
}

impl StoredLoginFollower for TwitchBotAccount {
    fn stored_login_changed(self: Arc<Self>, login: Option<String>) {
        let recheck = self.set_streamer_login(login) && {
            let guard = self.state.read_recover();
            guard.streamer_login.is_some() && matches!(guard.status, BotStatus::Connected { .. })
        };
        if recheck {
            tokio::spawn(async move { self.refresh_moderator_status().await });
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::auth::TWITCH_BOT_SCOPES;
    use crate::test_support::bot_account::{BOT_LOGIN, BotHarness, CLIENT_ID};

    impl TwitchBotAccount {
        pub(crate) fn current_status(&self) -> BotStatus {
            self.state.read_recover().status.clone()
        }
    }

    fn connected() -> BotStatus {
        BotStatus::Connected {
            login: BOT_LOGIN.to_owned(),
        }
    }

    fn reauth() -> BotStatus {
        BotStatus::ReauthRequired {
            login: BOT_LOGIN.to_owned(),
        }
    }

    #[rstest]
    #[case::valid(200, connected())]
    #[case::invalid(401, reauth())]
    #[case::inconclusive(503, connected())]
    #[tokio::test]
    async fn sync_status_maps_validation_verdict_to_bot_status(
        #[case] validate_status: u16,
        #[case] expected: BotStatus,
    ) {
        let harness = BotHarness::with_bot_row().await;
        harness
            .mount_validate(validate_status, TWITCH_BOT_SCOPES, CLIENT_ID)
            .await;

        harness.bot.sync_status().await;

        assert_eq!(harness.bot.current_status(), expected);
    }

    #[tokio::test]
    async fn sync_status_marks_reauth_when_the_expired_bot_token_cannot_be_refreshed() {
        let harness = BotHarness::without_bot_row().await;
        harness.repo.put(
            TWITCH_BOT_CREDENTIAL_ID,
            serde_json::json!({
                "access_token": "expired_bot_access",
                "refresh_token": "revoked_bot_refresh",
                "user_id": crate::test_support::bot_account::BOT_USER_ID,
                "login": BOT_LOGIN,
                "expires_at_unix": 1,
            })
            .to_string(),
        );
        harness
            .mount(
                "POST",
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST).set_body_json(
                    serde_json::json!({
                        "status": 400,
                        "message": "Invalid refresh token",
                    }),
                ),
            )
            .await;

        harness.bot.sync_status().await;

        assert_eq!(harness.bot.current_status(), reauth());
        assert!(
            harness.requests_to("/validate").await.is_empty(),
            "a token that cannot be refreshed must not be validated"
        );
    }

    #[tokio::test]
    async fn sync_status_without_a_bot_row_stays_not_connected_and_publishes_nothing() {
        let harness = BotHarness::without_bot_row().await;

        harness.bot.sync_status().await;

        assert_eq!(harness.bot.current_status(), BotStatus::NotConnected);
        assert!(harness.bot.connected_user_id().is_none());
        assert!(
            harness
                .bus
                .of_kind(crate::vocabulary::event_kinds::BOT_STATUS_CHANGED)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn status_event_is_published_once_per_change_with_the_wire_status_and_login() {
        let harness = BotHarness::connected().await;
        harness
            .mount_validate(200, TWITCH_BOT_SCOPES, CLIENT_ID)
            .await;
        harness.bot.sync_status().await;

        harness.bot.mark_reauth_required();

        let payloads: Vec<serde_json::Value> = harness
            .bus
            .of_kind(crate::vocabulary::event_kinds::BOT_STATUS_CHANGED)
            .into_iter()
            .map(|event| event.payload)
            .collect();
        assert_eq!(
            payloads,
            vec![
                serde_json::json!({"status": "connected", "login": BOT_LOGIN, "moderator": "unknown"}),
                serde_json::json!({"status": "reauth_required", "login": BOT_LOGIN, "moderator": "unknown"}),
            ]
        );
    }

    #[tokio::test]
    async fn mark_reauth_required_makes_the_bot_identity_unavailable() {
        let harness = BotHarness::connected().await;
        assert!(harness.bot.identity().await.is_ok());

        harness.bot.mark_reauth_required();

        assert!(matches!(
            harness.bot.identity().await,
            Err(BotUnavailable::ReauthRequired)
        ));
    }

    mod streamer_change {
        use std::sync::Weak;
        use std::time::Duration;

        use async_trait::async_trait;
        use forge_platform_core::AccountRoleId;
        use forge_types::OAuthToken;
        use tokio::sync::Notify;

        use super::*;
        use crate::auth::{TwitchAuthBundle, UserInfo};
        use crate::error::TwitchError;
        use crate::helix::{HelixFailure, HelixRequest};
        use crate::test_support::MockTransport;
        use crate::test_support::bot_account::BOT_USER_ID;
        use crate::test_support::oauth_client_at;

        const HANG_GUARD: Duration = Duration::from_secs(30);
        const NEXT_STREAMER_ID: &str = "5150";
        const NEXT_STREAMER_LOGIN: &str = "next_streamer";

        fn listed() -> Result<serde_json::Value, TwitchError> {
            Ok(serde_json::json!({"data": [{"user_id": BOT_USER_ID, "user_login": BOT_LOGIN}]}))
        }

        fn unlisted() -> Result<serde_json::Value, TwitchError> {
            Ok(serde_json::json!({"data": []}))
        }

        fn next_streamer_grant() -> TwitchAuthBundle {
            TwitchAuthBundle {
                access_token: OAuthToken::new("NEXT_STREAMER_ACCESS_SENTINEL_w7"),
                refresh_token: Some(OAuthToken::new("NEXT_STREAMER_REFRESH_SENTINEL_w7")),
                user_info: UserInfo {
                    id: NEXT_STREAMER_ID.to_owned(),
                    login: NEXT_STREAMER_LOGIN.to_owned(),
                },
                expires_at: None,
            }
        }

        fn streamer_manager(harness: &BotHarness) -> TwitchCredentialsManager {
            let manager = TwitchCredentialsManager::new(
                oauth_client_at(&harness.server.uri(), CLIENT_ID),
                Arc::clone(&harness.repo) as Arc<dyn CredentialsRepo>,
            );
            manager.report_stored_login_to(Arc::downgrade(&harness.bot) as Weak<_>);
            manager
        }

        async fn not_moderator_bot() -> BotHarness {
            let harness = BotHarness::connected().await;
            harness
                .broadcaster
                .route_to(Arc::new(MockTransport::returning(unlisted())));
            harness.bot.refresh_moderator_status().await;
            assert_eq!(harness.bot.moderator_status(), BotModerator::NotModerator);
            harness
        }

        async fn moderator_becomes(harness: &BotHarness, expected: BotModerator) {
            tokio::time::timeout(HANG_GUARD, async {
                while harness.bot.moderator_status() != expected {
                    harness.bus.published.notified().await;
                }
            })
            .await
            .expect("moderator status must settle on its own");
        }

        fn bot_remediations(harness: &BotHarness) -> Vec<String> {
            harness.bot.roles.watch().current().roles[&AccountRoleId::new(role_snapshot::BOT_ROLE)]
                .remediations
                .iter()
                .map(|remediation| remediation.operation.clone())
                .collect()
        }

        struct HeldModeratorLookup {
            arrived: Notify,
            release: Notify,
        }

        #[async_trait]
        impl HelixTransport for HeldModeratorLookup {
            async fn dispatch(&self, _: HelixRequest) -> Result<serde_json::Value, HelixFailure> {
                self.arrived.notify_one();
                self.release.notified().await;
                Ok(listed().unwrap())
            }
        }

        #[tokio::test]
        async fn clear_forgets_known_moderator_status() {
            let harness = not_moderator_bot().await;

            streamer_manager(&harness).clear().await.unwrap();

            assert_eq!(harness.bot.moderator_status(), BotModerator::Unknown);
        }

        #[tokio::test]
        async fn clear_drops_make_moderator_remediation() {
            let harness = not_moderator_bot().await;
            assert_eq!(
                bot_remediations(&harness),
                vec![role_snapshot::MAKE_MODERATOR]
            );

            streamer_manager(&harness).clear().await.unwrap();

            assert!(bot_remediations(&harness).is_empty());
        }

        #[tokio::test]
        async fn adopt_rechecks_moderator_against_new_broadcaster_id() {
            let harness = not_moderator_bot().await;
            let lookups = Arc::new(MockTransport::returning(listed()));
            harness.broadcaster.route_to(Arc::clone(&lookups) as _);

            streamer_manager(&harness)
                .adopt(&next_streamer_grant())
                .await
                .unwrap();
            moderator_becomes(&harness, BotModerator::Moderator).await;

            assert!(
                lookups
                    .last_request()
                    .query
                    .contains(&("broadcaster_id".to_owned(), NEXT_STREAMER_ID.to_owned()))
            );
        }

        #[tokio::test]
        async fn adopt_sets_moderator_status_for_new_streamer() {
            let harness = not_moderator_bot().await;
            harness
                .broadcaster
                .route_to(Arc::new(MockTransport::returning(listed())));

            streamer_manager(&harness)
                .adopt(&next_streamer_grant())
                .await
                .unwrap();

            moderator_becomes(&harness, BotModerator::Moderator).await;
        }

        #[tokio::test]
        async fn lookup_answered_after_clear_leaves_moderator_unknown() {
            let harness = BotHarness::connected().await;
            let held = Arc::new(HeldModeratorLookup {
                arrived: Notify::new(),
                release: Notify::new(),
            });
            harness.broadcaster.route_to(Arc::clone(&held) as _);
            let bot = Arc::clone(&harness.bot);
            let lookup = tokio::spawn(async move { bot.refresh_moderator_status().await });
            held.arrived.notified().await;

            streamer_manager(&harness).clear().await.unwrap();
            held.release.notify_one();
            lookup.await.unwrap();

            assert_eq!(harness.bot.moderator_status(), BotModerator::Unknown);
        }
    }
}
