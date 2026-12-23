use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_storage::{RealtimeConnection, RealtimeConnectionRepo, StorageError};
use forge_types::{PlatformId, RecoverMutex};

use super::{UNREACHABLE_HTTP, endpoints_at, granting_limiter};
use crate::endpoint_surfaces::KICK_REALTIME_API;
use crate::gateway::kick_realtime_gateway;
use crate::pusher::realtime_settings::PusherSettingsSource;

pub(crate) const STORED_APP_KEY: &str = "storedkey0123456789";
pub(crate) const STORED_CLUSTER: &str = "us2";

pub(crate) fn pusher(app_key: &str, cluster: &str) -> RealtimeConnection {
    RealtimeConnection::Pusher {
        app_key: app_key.to_owned(),
        cluster: cluster.to_owned(),
    }
}

#[derive(Default)]
pub(crate) struct MemoryRealtimeConnections {
    row: Mutex<Option<RealtimeConnection>>,
    replacements: Mutex<Vec<RealtimeConnection>>,
}

impl MemoryRealtimeConnections {
    pub(crate) fn holding(app_key: &str, cluster: &str) -> Self {
        Self {
            row: Mutex::new(Some(pusher(app_key, cluster))),
            ..Self::default()
        }
    }

    pub(crate) fn stored(&self) -> Option<RealtimeConnection> {
        self.row.lock_recover().clone()
    }

    pub(crate) fn replacements(&self) -> Vec<RealtimeConnection> {
        self.replacements.lock_recover().clone()
    }
}

#[async_trait]
impl RealtimeConnectionRepo for MemoryRealtimeConnections {
    async fn get(&self, platform: PlatformId) -> Result<Option<RealtimeConnection>, StorageError> {
        Ok(self
            .row
            .lock_recover()
            .clone()
            .filter(|_| platform == PlatformId::Kick))
    }

    async fn replace(
        &self,
        platform: PlatformId,
        connection: &RealtimeConnection,
    ) -> Result<(), StorageError> {
        assert_eq!(platform, PlatformId::Kick);
        *self.row.lock_recover() = Some(connection.clone());
        self.replacements.lock_recover().push(connection.clone());
        Ok(())
    }
}

pub(crate) fn realtime_at(
    base: &str,
    store: Arc<dyn RealtimeConnectionRepo>,
) -> Arc<PusherSettingsSource> {
    Arc::new(PusherSettingsSource::new(
        kick_realtime_gateway(
            &endpoints_at(&[(KICK_REALTIME_API, base)]),
            granting_limiter(),
            Arc::new(forge_events::test_support::NullPublisher),
        )
        .unwrap(),
        store,
    ))
}

pub(crate) fn offline_realtime() -> Arc<PusherSettingsSource> {
    realtime_at(
        UNREACHABLE_HTTP,
        Arc::new(MemoryRealtimeConnections::default()),
    )
}

pub(crate) fn offline_realtime_with_stored_settings() -> Arc<PusherSettingsSource> {
    realtime_at(
        UNREACHABLE_HTTP,
        Arc::new(MemoryRealtimeConnections::holding(
            STORED_APP_KEY,
            STORED_CLUSTER,
        )),
    )
}
