use async_trait::async_trait;
use forge_overlay::SampleContext;
use forge_storage::OverlayId;

#[async_trait]
pub trait OverlaySampleSource: Send + Sync {
    async fn sample(&self, id: &OverlayId) -> SampleContext;
}
