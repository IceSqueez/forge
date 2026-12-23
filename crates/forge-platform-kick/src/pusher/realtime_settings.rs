use std::sync::Arc;

use forge_net::{Gateway, GatewayFailure, GatewayRequest, RequestBody};
use forge_storage::{RealtimeConnection, RealtimeConnectionRepo};
use forge_types::PlatformId;
use serde::Deserialize;
use serde_json::json;
use tracing::{debug, warn};

use crate::pusher::chatroom_lookup::{USER_AGENT, USER_AGENT_HEADER};
use crate::pusher::error::KickError;

const CHANNELS_PATH: &str = "/realtime/channels";
const CONNECTION_PATH: &str = "/chat/connection";
const CONNECTION_LABEL: &str = "/realtime/channels/{channel_id}/chat/connection";
const CLIENT_ID: &str = "forge";
const CLIENT_TYPE: &str = "web";
const PUSHER_PROVIDER: &str = "pusher";
const ERROR_BODY_LIMIT: usize = 200;
const CLUSTER_SEPARATOR: char = '-';

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PusherSettings {
    pub(crate) app_key: String,
    pub(crate) cluster: String,
}

impl PusherSettings {
    fn checked(app_key: String, cluster: String) -> Option<Self> {
        let key_ok = !app_key.is_empty() && app_key.chars().all(|c| c.is_ascii_alphanumeric());
        let cluster_ok = !cluster.is_empty()
            && cluster
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == CLUSTER_SEPARATOR);
        (key_ok && cluster_ok).then_some(Self { app_key, cluster })
    }

    fn stored(&self) -> RealtimeConnection {
        RealtimeConnection::Pusher {
            app_key: self.app_key.clone(),
            cluster: self.cluster.clone(),
        }
    }
}

pub struct PusherSettingsSource {
    gateway: Gateway,
    store: Arc<dyn RealtimeConnectionRepo>,
}

impl PusherSettingsSource {
    pub fn new(gateway: Gateway, store: Arc<dyn RealtimeConnectionRepo>) -> Self {
        Self { gateway, store }
    }

    /// Falls back to the last stored settings when Kick does not answer with usable ones.
    pub(crate) async fn current(&self, channel_id: u64) -> Result<PusherSettings, KickError> {
        match self.ask(channel_id).await {
            Ok(offered) => {
                self.remember(&offered).await;
                Ok(offered)
            }
            Err(error) => {
                warn!(%error, "kick realtime settings not offered; using the last known");
                self.last_known()
                    .await
                    .ok_or(KickError::RealtimeSettingsUnavailable)
            }
        }
    }

    /// Asks Kick only, never the store: `None` unless Kick offers settings other than `rejected`.
    pub(crate) async fn replacement_for(
        &self,
        channel_id: u64,
        rejected: &PusherSettings,
    ) -> Option<PusherSettings> {
        match self.ask(channel_id).await {
            Ok(offered) if offered != *rejected => {
                self.remember(&offered).await;
                Some(offered)
            }
            Ok(_) => None,
            Err(error) => {
                warn!(%error, "kick realtime settings not offered after a rejection");
                None
            }
        }
    }

    async fn remember(&self, offered: &PusherSettings) {
        let connection = offered.stored();
        match self.store.get(PlatformId::Kick).await {
            Ok(Some(stored)) if stored == connection => return,
            Ok(_) => {}
            Err(error) => warn!(%error, "stored kick realtime settings unreadable"),
        }
        match self.store.replace(PlatformId::Kick, &connection).await {
            Ok(()) => debug!(cluster = %offered.cluster, "kick realtime settings updated"),
            Err(error) => warn!(%error, "kick realtime settings not stored"),
        }
    }

    async fn last_known(&self) -> Option<PusherSettings> {
        match self.store.get(PlatformId::Kick).await {
            Ok(Some(RealtimeConnection::Pusher { app_key, cluster })) => {
                PusherSettings::checked(app_key, cluster)
            }
            Ok(None) => None,
            Err(error) => {
                warn!(%error, "stored kick realtime settings unreadable");
                None
            }
        }
    }

    async fn ask(&self, channel_id: u64) -> Result<PusherSettings, KickError> {
        let body = RequestBody::json(&json!({
            "client": { "id": CLIENT_ID, "type": CLIENT_TYPE },
            "capabilities": { "accepted_providers": [{ "provider": PUSHER_PROVIDER }] },
        }))
        .map_err(|error| KickError::Network {
            reason: error.to_string(),
        })?;
        let request =
            GatewayRequest::post(format!("{CHANNELS_PATH}/{channel_id}{CONNECTION_PATH}"))
                .header(USER_AGENT_HEADER, USER_AGENT)
                .body(body)
                .label(CONNECTION_LABEL);
        let response = self.gateway.send(request).await.map_err(realtime_error)?;
        let offer: ConnectionOffer = response.json().map_err(|error| KickError::EndpointDrift {
            reason: format!("realtime connection response: {error}"),
        })?;
        offer
            .data
            .connections
            .into_iter()
            .filter(|connection| connection.provider == PUSHER_PROVIDER)
            .find_map(|connection| {
                let credentials = connection.credentials?;
                PusherSettings::checked(credentials.app_key?, credentials.cluster?)
            })
            .ok_or_else(|| KickError::EndpointDrift {
                reason: "realtime connection response offers no usable pusher settings".to_owned(),
            })
    }
}

fn realtime_error(failure: GatewayFailure) -> KickError {
    match (failure.status(), failure.excerpt()) {
        (Some(status), Some(excerpt)) => KickError::Http {
            status,
            body: excerpt.as_str().chars().take(ERROR_BODY_LIMIT).collect(),
        },
        _ => KickError::Network {
            reason: failure.to_string(),
        },
    }
}

#[derive(Deserialize)]
struct ConnectionOffer {
    data: OfferedConnections,
}

#[derive(Deserialize)]
struct OfferedConnections {
    #[serde(default)]
    connections: Vec<OfferedConnection>,
}

#[derive(Deserialize)]
struct OfferedConnection {
    provider: String,
    credentials: Option<OfferedCredentials>,
}

#[derive(Deserialize)]
struct OfferedCredentials {
    app_key: Option<String>,
    cluster: Option<String>,
}
