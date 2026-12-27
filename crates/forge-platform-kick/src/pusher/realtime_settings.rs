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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rstest::rstest;
    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::test_support::{
        MemoryRealtimeConnections, STORED_APP_KEY, STORED_CLUSTER, UNREACHABLE_HTTP, pusher,
        realtime_at,
    };

    const CHANNEL_ID: u64 = 77;
    const CONNECTION_ROUTE: &str = "/realtime/channels/77/chat/connection";

    fn settings(app_key: &str, cluster: &str) -> PusherSettings {
        PusherSettings {
            app_key: app_key.to_owned(),
            cluster: cluster.to_owned(),
        }
    }

    fn stored() -> PusherSettings {
        settings(STORED_APP_KEY, STORED_CLUSTER)
    }

    fn offer(app_key: &str, cluster: &str) -> Value {
        json!({
            "data": {
                "connections": [{
                    "provider": "pusher",
                    "credentials": { "app_key": app_key, "cluster": cluster }
                }]
            }
        })
    }

    async fn kick_answering(template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(CONNECTION_ROUTE))
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    async fn kick_offering(app_key: &str, cluster: &str) -> MockServer {
        kick_answering(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(offer(app_key, cluster)),
        )
        .await
    }

    fn holding_stored() -> Arc<MemoryRealtimeConnections> {
        Arc::new(MemoryRealtimeConnections::holding(
            STORED_APP_KEY,
            STORED_CLUSTER,
        ))
    }

    fn ok() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK)
    }

    mod current {
        use super::*;

        #[tokio::test]
        async fn requests_pusher_on_connection_route() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(CONNECTION_ROUTE))
                .and(body_partial_json(json!({
                    "capabilities": { "accepted_providers": [{ "provider": "pusher" }] }
                })))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(offer("freshkey", "eu1")),
                )
                .expect(1)
                .mount(&server)
                .await;
            let store = Arc::new(MemoryRealtimeConnections::default());

            let current = realtime_at(&server.uri(), store).current(CHANNEL_ID).await;

            assert_eq!(current.unwrap(), settings("freshkey", "eu1"));
        }

        #[tokio::test]
        async fn stores_changed_answer() {
            let server = kick_offering("freshkey", "eu-1").await;
            let store = holding_stored();

            let current = realtime_at(&server.uri(), store.clone())
                .current(CHANNEL_ID)
                .await
                .unwrap();

            assert_eq!(
                (current, store.replacements()),
                (
                    settings("freshkey", "eu-1"),
                    vec![pusher("freshkey", "eu-1")]
                )
            );
        }

        #[tokio::test]
        async fn skips_unchanged_answer() {
            let server = kick_offering(STORED_APP_KEY, STORED_CLUSTER).await;
            let store = holding_stored();

            let current = realtime_at(&server.uri(), store.clone())
                .current(CHANNEL_ID)
                .await
                .unwrap();

            assert_eq!((current, store.replacements()), (stored(), Vec::new()));
        }

        #[rstest]
        #[case::error_status(
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN).set_body_string("blocked")
        )]
        #[case::server_error(ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR))]
        #[case::not_json(ok().set_body_string("<html>"))]
        #[case::no_data(ok().set_body_json(json!({ "connections": [] })))]
        #[case::no_connections(ok().set_body_json(json!({ "data": {} })))]
        #[case::only_another_provider(ok().set_body_json(json!({ "data": { "connections": [{
            "provider": "centrifugo",
            "credentials": { "app_key": "otherkey", "cluster": "eu1" }
        }] } })))]
        #[case::pusher_without_credentials(ok().set_body_json(
            json!({ "data": { "connections": [{ "provider": "pusher" }] } })
        ))]
        #[case::pusher_without_cluster(ok().set_body_json(json!({ "data": { "connections": [{
            "provider": "pusher",
            "credentials": { "app_key": "freshkey" }
        }] } })))]
        #[case::empty_app_key(ok().set_body_json(offer("", "eu1")))]
        #[case::empty_cluster(ok().set_body_json(offer("freshkey", "")))]
        #[tokio::test]
        async fn falls_back_to_stored_without_usable_answer(#[case] template: ResponseTemplate) {
            let server = kick_answering(template).await;
            let store = holding_stored();

            let current = realtime_at(&server.uri(), store.clone())
                .current(CHANNEL_ID)
                .await;

            assert_eq!(
                (current.ok(), store.replacements()),
                (Some(stored()), Vec::new())
            );
        }

        #[tokio::test]
        async fn uses_first_usable_offer() {
            let server = kick_answering(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(
                json!({ "data": { "connections": [
                    { "provider": "centrifugo", "credentials": { "app_key": "otherkey", "cluster": "x" } },
                    { "provider": "pusher", "credentials": { "app_key": "", "cluster": "eu1" } },
                    { "provider": "pusher", "credentials": { "app_key": "freshkey", "cluster": "eu1" } }
                ] } }),
            ))
            .await;

            let current = realtime_at(&server.uri(), holding_stored())
                .current(CHANNEL_ID)
                .await;

            assert_eq!(current.unwrap(), settings("freshkey", "eu1"));
        }

        #[rstest]
        #[case::key_path_traversal("key/../evil", "us2")]
        #[case::key_query("key?cluster=x", "us2")]
        #[case::key_space("key with space", "us2")]
        #[case::key_non_ascii("ключ", "us2")]
        #[case::cluster_host("freshkey", "us2.evil.example")]
        #[case::cluster_path("freshkey", "us2/path")]
        #[case::cluster_port("freshkey", "us2:443")]
        #[case::cluster_userinfo("freshkey", "us2@evil")]
        #[tokio::test]
        async fn never_uses_offer_reshaping_socket_url(
            #[case] app_key: &str,
            #[case] cluster: &str,
        ) {
            let server = kick_offering(app_key, cluster).await;
            let store = holding_stored();

            let current = realtime_at(&server.uri(), store.clone())
                .current(CHANNEL_ID)
                .await;

            assert_eq!(
                (current.ok(), store.replacements()),
                (Some(stored()), Vec::new())
            );
        }

        #[tokio::test]
        async fn is_unavailable_without_answer_or_stored_row() {
            let current = realtime_at(
                UNREACHABLE_HTTP,
                Arc::new(MemoryRealtimeConnections::default()),
            )
            .current(CHANNEL_ID)
            .await;

            assert!(
                matches!(current, Err(KickError::RealtimeSettingsUnavailable)),
                "{current:?}"
            );
        }

        #[tokio::test]
        async fn ignores_unsafe_stored_row() {
            let current = realtime_at(
                UNREACHABLE_HTTP,
                Arc::new(MemoryRealtimeConnections::holding("key/../evil", "us2")),
            )
            .current(CHANNEL_ID)
            .await;

            assert!(
                matches!(current, Err(KickError::RealtimeSettingsUnavailable)),
                "{current:?}"
            );
        }
    }

    mod replacement_for {
        use super::*;

        #[rstest]
        #[case::same_settings(stored(), None, Vec::new())]
        #[case::new_key(
            settings("freshkey", STORED_CLUSTER),
            Some(settings("freshkey", STORED_CLUSTER)),
            vec![pusher("freshkey", STORED_CLUSTER)]
        )]
        #[case::new_cluster(
            settings(STORED_APP_KEY, "eu1"),
            Some(settings(STORED_APP_KEY, "eu1")),
            vec![pusher(STORED_APP_KEY, "eu1")]
        )]
        #[tokio::test]
        async fn offers_only_settings_differing_from_rejected(
            #[case] offered: PusherSettings,
            #[case] want: Option<PusherSettings>,
            #[case] want_stored: Vec<RealtimeConnection>,
        ) {
            let server = kick_offering(&offered.app_key, &offered.cluster).await;
            let store = holding_stored();

            let replacement = realtime_at(&server.uri(), store.clone())
                .replacement_for(CHANNEL_ID, &stored())
                .await;

            assert_eq!((replacement, store.replacements()), (want, want_stored));
        }

        #[tokio::test]
        async fn ignores_stored_row() {
            let store = Arc::new(MemoryRealtimeConnections::holding("otherkey", "eu1"));

            let replacement = realtime_at(UNREACHABLE_HTTP, store)
                .replacement_for(CHANNEL_ID, &stored())
                .await;

            assert_eq!(replacement, None);
        }
    }
}
