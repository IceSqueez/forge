use std::sync::{Arc, Weak};

use forge_events::EventPublisher;
use forge_net::{Gateway, RateLimiter, TokenBucketRateLimiter};
use forge_platform_core::{
    ChatPlatform, DeviceCodeSignIn, IntegrationAccountRoles, PlatformEndpoints, ViewerAvatarSource,
};
use forge_registry::SubActionRegistry;
use forge_storage::{CredentialsRepo, StorageError, has_credentials_for};
use forge_types::IntegrationId;

use crate::account::broadcaster::{BroadcasterIdentity, BroadcasterSlot};
use crate::account::identity::SelfIdentity;
use crate::auth::TwitchSignIn;
use crate::bot_account::{TwitchAccountRoles, TwitchBotAccount};
use crate::builtin::TwitchIntegrationBundle;
use crate::chat_platform::TwitchPlatform;
use crate::config::{ClientSettings, HELIX_BUDGET_CAPACITY, HELIX_BUDGET_WINDOW};
use crate::credentials;
use crate::credentials_manager::TwitchCredentialsManager;
use crate::device_code_port::BroadcasterDeviceCodeSignIn;
use crate::helix::{HelixHttpTransport, HelixTokenRefresher, HelixTokenSource, HelixTransport};
use crate::helix_gateway::helix_gateway;
use crate::integration::TWITCH_INTEGRATION;
use crate::lifecycle::TwitchLifecycle;
use crate::oauth_client::{
    TWITCH_OAUTH_BUDGET_CAPACITY, TWITCH_OAUTH_BUDGET_WINDOW, TwitchOAuthClient,
    twitch_oauth_gateway,
};
use crate::sub_actions::register_twitch_sub_actions;
use crate::subscriptions::SubscriptionTracker;
use crate::viewer_avatars::TwitchViewerAvatars;

pub struct TwitchAssembly {
    endpoints: PlatformEndpoints,
    client_id: String,
    creds: Arc<dyn CredentialsRepo>,
    manager: Arc<TwitchCredentialsManager>,
    lifecycle: TwitchLifecycle,
    broadcaster: Arc<BroadcasterSlot>,
    helix: Gateway,
    bot: Arc<TwitchBotAccount>,
    sign_in: TwitchSignIn,
    viewer_avatars: Arc<TwitchViewerAvatars>,
}

pub struct TwitchSession {
    platform: Arc<TwitchPlatform>,
    login: Option<Option<String>>,
    broadcaster_id: Option<String>,
}

impl TwitchAssembly {
    pub fn new(
        sub_actions: &mut SubActionRegistry,
        creds: Arc<dyn CredentialsRepo>,
        bus: &Arc<dyn EventPublisher>,
        endpoints: &PlatformEndpoints,
        client_id: String,
    ) -> Option<Self> {
        let lifecycle = TwitchLifecycle::new();
        let oauth = TwitchOAuthClient::new(oauth_gateway(endpoints)?, client_id.clone());
        let manager = Arc::new(TwitchCredentialsManager::new(
            oauth.clone(),
            Arc::clone(&creds),
        ));
        let helix = budgeted_helix_gateway(endpoints, bus)?;
        let transport: Arc<dyn HelixTransport> = Arc::new(
            HelixHttpTransport::new(
                helix.clone(),
                client_id.clone(),
                Arc::clone(&manager) as Arc<dyn HelixTokenSource>,
            )
            .with_refresher(Arc::clone(&manager) as Arc<dyn HelixTokenRefresher>),
        );
        let bot = TwitchBotAccount::new(
            Arc::clone(&creds),
            oauth.clone(),
            Arc::clone(bus),
            budgeted_helix_gateway(endpoints, bus)?,
            Arc::clone(&transport),
        );
        manager.report_stored_login_to(Arc::downgrade(&bot) as Weak<_>);
        let sign_in = TwitchSignIn::new(oauth, helix.clone());
        let viewer_avatars = Arc::new(TwitchViewerAvatars::new(Arc::clone(&transport)));
        let broadcaster = Arc::new(BroadcasterSlot::default());
        if let Err(e) = register_twitch_sub_actions(
            sub_actions,
            transport,
            Arc::clone(&broadcaster),
            lifecycle.clone(),
            Some(Arc::clone(&bot)),
        ) {
            tracing::error!(error = %e, "twitch sub-action registration failed");
        }
        Some(Self {
            endpoints: endpoints.clone(),
            client_id,
            creds,
            manager,
            lifecycle,
            broadcaster,
            helix,
            bot,
            sign_in,
            viewer_avatars,
        })
    }

    pub fn viewer_avatars(&self) -> Arc<dyn ViewerAvatarSource> {
        Arc::clone(&self.viewer_avatars) as _
    }

    pub fn id(&self) -> IntegrationId {
        TWITCH_INTEGRATION.id
    }

    pub fn bot(&self) -> Arc<TwitchBotAccount> {
        Arc::clone(&self.bot)
    }

    pub fn account_roles(&self) -> Arc<dyn IntegrationAccountRoles> {
        Arc::new(TwitchAccountRoles::new(Arc::clone(&self.bot)))
    }

    pub fn device_code_sign_in(&self) -> Arc<dyn DeviceCodeSignIn> {
        Arc::new(BroadcasterDeviceCodeSignIn::new(
            self.sign_in.clone(),
            Arc::clone(&self.manager),
        ))
    }

    pub fn credentials_manager(&self) -> Arc<TwitchCredentialsManager> {
        Arc::clone(&self.manager)
    }

    pub async fn is_configured(&self) -> Result<bool, StorageError> {
        has_credentials_for(self.creds.as_ref(), &self.id()).await
    }

    pub async fn open_session(&self) -> Result<TwitchSession, StorageError> {
        let stored = match credentials::load(self.creds.as_ref()).await {
            Ok(stored) => stored,
            Err(e) => {
                self.broadcaster.replace(None);
                return Err(e);
            }
        };
        let broadcaster = stored.as_ref().and_then(BroadcasterIdentity::from_stored);
        let broadcaster_id = broadcaster
            .as_ref()
            .map(|identity| identity.user_id().to_owned());
        self.broadcaster.replace(broadcaster);
        let platform = Arc::new(
            TwitchPlatform::new(
                ClientSettings {
                    client_id: self.client_id.clone(),
                    endpoints: self.endpoints.clone(),
                },
                Arc::new(SelfIdentity::new(Arc::clone(&self.broadcaster))),
                Arc::clone(&self.creds),
                Arc::clone(&self.manager),
                SubscriptionTracker::default(),
                self.helix.clone(),
                self.lifecycle.clone(),
            )
            .with_bot(Arc::clone(&self.bot)),
        );
        let login = stored.map(|stored| (!stored.login.is_empty()).then_some(stored.login));
        Ok(TwitchSession {
            platform,
            login,
            broadcaster_id,
        })
    }
}

impl TwitchSession {
    pub fn chat_platform(&self) -> Arc<dyn ChatPlatform> {
        Arc::clone(&self.platform) as _
    }

    pub fn broadcaster_id(&self) -> Option<&str> {
        self.broadcaster_id.as_deref()
    }

    pub fn into_bundle(self) -> Option<Arc<TwitchIntegrationBundle>> {
        self.login
            .and_then(|login| TwitchIntegrationBundle::new(login, self.platform))
    }
}

fn oauth_gateway(endpoints: &PlatformEndpoints) -> Option<Gateway> {
    let limiter: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(
        TWITCH_OAUTH_BUDGET_CAPACITY,
        TWITCH_OAUTH_BUDGET_WINDOW,
    ));
    twitch_oauth_gateway(endpoints, limiter)
        .inspect_err(|e| tracing::error!(error = %e, "twitch oauth gateway build failed"))
        .ok()
}

fn budgeted_helix_gateway(
    endpoints: &PlatformEndpoints,
    bus: &Arc<dyn EventPublisher>,
) -> Option<Gateway> {
    let limiter: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(
        HELIX_BUDGET_CAPACITY,
        HELIX_BUDGET_WINDOW,
    ));
    helix_gateway(endpoints, limiter, Arc::clone(bus))
        .inspect_err(|e| tracing::error!(error = %e, "twitch helix gateway build failed"))
        .ok()
}
