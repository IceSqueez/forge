use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_net::{Gateway, RateLimiter, TokenBucketRateLimiter};
use forge_platform_core::{PlatformEndpoints, PlatformError};
use forge_platform_kick::KickCredentialsManager;
use forge_platform_twitch::TwitchCredentialsManager;
use forge_platform_youtube::YouTubeCredentialsManager;
use forge_storage::CredentialsRepo;
use forge_types::Secret;

use crate::pending_revocation::{GrantRevoker, ParkedCredentials, ParkedRevoker, RevocationReach};

#[async_trait]
impl GrantRevoker for TwitchCredentialsManager {
    async fn revoke(&self) -> Result<(), PlatformError> {
        self.revoke_grants().await
    }

    async fn discard(&self) -> Result<(), PlatformError> {
        self.clear().await
    }
}

#[async_trait]
impl GrantRevoker for YouTubeCredentialsManager {
    async fn revoke(&self) -> Result<(), PlatformError> {
        self.revoke_grants().await
    }

    async fn discard(&self) -> Result<(), PlatformError> {
        self.clear().await
    }
}

#[async_trait]
impl GrantRevoker for KickCredentialsManager {
    async fn revoke(&self) -> Result<(), PlatformError> {
        self.revoke_grants().await
    }

    async fn discard(&self) -> Result<(), PlatformError> {
        self.clear().await
    }
}

fn parked(creds: &Arc<dyn CredentialsRepo>) -> Arc<dyn CredentialsRepo> {
    Arc::new(ParkedCredentials::over(Arc::clone(creds)))
}

pub(crate) fn parked_twitch(
    endpoints: &PlatformEndpoints,
    creds: &Arc<dyn CredentialsRepo>,
    client_id: String,
) -> Option<ParkedRevoker> {
    let limiter: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(
        forge_platform_twitch::TWITCH_OAUTH_BUDGET_CAPACITY,
        forge_platform_twitch::TWITCH_OAUTH_BUDGET_WINDOW,
    ));
    let gateway = forge_platform_twitch::twitch_oauth_gateway(endpoints, limiter)
        .inspect_err(|e| tracing::error!(error = %e, "twitch revocation gateway build failed"))
        .ok()?;
    let manager = TwitchCredentialsManager::new(
        forge_platform_twitch::TwitchOAuthClient::new(gateway, client_id),
        parked(creds),
    );
    Some(ParkedRevoker {
        revoker: Arc::new(manager),
        reach: RevocationReach::Token,
    })
}

pub(crate) fn parked_youtube(
    endpoints: &PlatformEndpoints,
    creds: &Arc<dyn CredentialsRepo>,
    events: Arc<dyn EventPublisher>,
    (client_id, client_secret): (String, Secret),
) -> Option<ParkedRevoker> {
    let limiter: Arc<dyn RateLimiter> = Arc::new(TokenBucketRateLimiter::new(
        forge_platform_youtube::GOOGLE_OAUTH_BUDGET_CAPACITY,
        forge_platform_youtube::GOOGLE_OAUTH_BUDGET_WINDOW,
    ));
    let gateway = forge_platform_youtube::google_oauth_gateway(endpoints, limiter)
        .inspect_err(|e| tracing::error!(error = %e, "youtube revocation gateway build failed"))
        .ok()?;
    let api = forge_platform_youtube::YouTubeDataApi::new(
        endpoints,
        forge_platform_youtube::SharedQuota::default(),
        events,
    )
    .inspect_err(|e| tracing::error!(error = %e, "youtube revocation api build failed"))
    .ok()?;
    let manager = YouTubeCredentialsManager::new(
        parked(creds),
        forge_platform_youtube::GoogleOAuthClient::new(gateway, client_id, client_secret),
        api,
    );
    Some(ParkedRevoker {
        revoker: Arc::new(manager),
        reach: RevocationReach::WholeGrant,
    })
}

pub(crate) fn parked_kick(
    endpoints: &PlatformEndpoints,
    creds: &Arc<dyn CredentialsRepo>,
    oauth_gateway: Gateway,
    api: Gateway,
    (client_id, client_secret): (String, Secret),
) -> ParkedRevoker {
    let manager = KickCredentialsManager::new(
        parked(creds),
        forge_platform_kick::KickOAuthClient::new(
            endpoints,
            oauth_gateway,
            client_id,
            client_secret,
        ),
        api,
    );
    ParkedRevoker {
        revoker: Arc::new(manager),
        reach: RevocationReach::Token,
    }
}
