use std::sync::Arc;

use async_trait::async_trait;
use forge_events::{EventPublisher, EventSource, PlatformDataErased, TypedEvent};
use forge_runtime::{ChatAvatars, EventBus, LatestValues, OverlayServiceHandle};
use forge_types::PlatformId;

use crate::integration_sign_out::PlatformDataErasure;

#[async_trait]
impl PlatformDataErasure for EventBus {
    async fn erase(&self, platform: PlatformId) {
        self.forget_platform(platform);
    }
}

#[async_trait]
impl PlatformDataErasure for ChatAvatars {
    async fn erase(&self, platform: PlatformId) {
        self.forget_platform(platform);
    }
}

#[async_trait]
impl PlatformDataErasure for LatestValues {
    async fn erase(&self, platform: PlatformId) {
        self.forget_platform(platform).await;
    }
}

#[async_trait]
impl PlatformDataErasure for OverlayServiceHandle {
    async fn erase(&self, platform: PlatformId) {
        self.clear_platform_chat_rows(platform).await;
    }
}

pub(crate) struct PlatformDataErasedNotice {
    publisher: Arc<dyn EventPublisher>,
}

impl PlatformDataErasedNotice {
    pub(crate) fn new(publisher: Arc<dyn EventPublisher>) -> Self {
        Self { publisher }
    }
}

#[async_trait]
impl PlatformDataErasure for PlatformDataErasedNotice {
    async fn erase(&self, platform: PlatformId) {
        PlatformDataErased {
            platform_id: platform,
        }
        .publish(self.publisher.as_ref(), EventSource::Core, None);
    }
}
