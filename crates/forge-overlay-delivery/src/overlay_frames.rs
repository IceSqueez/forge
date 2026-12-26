use async_trait::async_trait;
use forge_overlay::{RowAvatar, RowRemoval};
use forge_storage::{OverlayConfig, OverlayId};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayReceivers {
    pub sources: usize,
    pub preview_tabs: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OverlayPage(u64);

impl OverlayPage {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayDelivery {
    Delivered { sources: usize },
    OnlyPreview { tabs: usize },
    NoPage,
}

impl OverlayReceivers {
    pub fn outcome(self) -> OverlayDelivery {
        match (self.sources, self.preview_tabs) {
            (0, 0) => OverlayDelivery::NoPage,
            (0, tabs) => OverlayDelivery::OnlyPreview { tabs },
            (sources, _) => OverlayDelivery::Delivered { sources },
        }
    }
}

#[async_trait]
pub trait OverlayFrameSink: Send + Sync {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: serde_json::Value,
        duration_ms: Option<u64>,
    ) -> OverlayReceivers;

    async fn deliver_content_to_page(
        &self,
        _identity: &OverlayId,
        _page: OverlayPage,
        _content: serde_json::Value,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, identity: &OverlayId);

    async fn revoke(&self, identity: &OverlayId);

    async fn deliver_removal(&self, _identity: &OverlayId, _removal: &RowRemoval) {}

    async fn deliver_avatar(&self, _identity: &OverlayId, _avatar: &RowAvatar) {}

    async fn receivers(&self, _identity: &OverlayId) -> OverlayReceivers {
        OverlayReceivers::default()
    }
}

pub(crate) fn content_json(content: &OverlayConfig) -> serde_json::Value {
    serde_json::Value::Object(
        content
            .iter()
            .map(|(key, value)| (key.clone(), value.to_plain_json()))
            .collect(),
    )
}
