use std::sync::Arc;

use forge_overlay::SampleContext;
use forge_overlay_delivery::{OverlayFrameSink, OverlayReceivers, OverlaySampleSource};
use forge_storage::{DatabaseFileSchema, OverlayId};

pub struct NeutralOverlaySamples;

#[async_trait::async_trait]
impl OverlaySampleSource for NeutralOverlaySamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

pub struct NoOverlayPages;

#[async_trait::async_trait]
impl OverlayFrameSink for NoOverlayPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

pub fn sqlite_database_schema() -> Arc<dyn DatabaseFileSchema> {
    Arc::new(forge_storage_sqlite::SqliteDatabaseFileSchema)
}
