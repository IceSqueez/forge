use std::sync::Arc;

use async_trait::async_trait;
use forge_bus::EventBus;
use forge_events::{EventPublisher, EventSource, PlatformDataErased, TypedEvent};
use forge_overlay_delivery::{ChatAvatars, LatestValues, OverlayServiceHandle};
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::integration_sign_out::{PlatformDataErasure, PublishedEventsPersistence};

#[async_trait]
impl PlatformDataErasure for EventBus {
    async fn erase(&self, platform: PlatformId, recorded_before: OffsetDateTime) {
        self.forget_platform(platform, recorded_before);
    }
}

#[async_trait]
impl PublishedEventsPersistence for EventBus {
    async fn persist_published(&self) {
        EventBus::persist_published(self).await;
    }
}

#[async_trait]
impl PlatformDataErasure for ChatAvatars {
    async fn erase(&self, platform: PlatformId, _: OffsetDateTime) {
        self.forget_platform(platform);
    }
}

#[async_trait]
impl PlatformDataErasure for LatestValues {
    async fn erase(&self, platform: PlatformId, recorded_before: OffsetDateTime) {
        self.forget_platform(platform, recorded_before).await;
    }
}

#[async_trait]
impl PlatformDataErasure for OverlayServiceHandle {
    async fn erase(&self, platform: PlatformId, _: OffsetDateTime) {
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
    async fn erase(&self, platform: PlatformId, _: OffsetDateTime) {
        PlatformDataErased {
            platform_id: platform,
        }
        .publish(self.publisher.as_ref(), EventSource::Core, None);
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::CapturingPublisher;
    use forge_types::DataOrigin;

    use super::*;

    #[tokio::test]
    async fn the_erased_notice_is_a_core_event_naming_the_platform_with_no_cause() {
        let capture = CapturingPublisher::shared();
        let notice = PlatformDataErasedNotice::new(Arc::clone(&capture) as Arc<dyn EventPublisher>);

        notice
            .erase(PlatformId::YouTube, OffsetDateTime::UNIX_EPOCH)
            .await;

        let events = capture.events();
        assert_eq!(events.len(), 1);
        assert_eq!(
            (
                events[0].source,
                events[0].caused_by,
                events[0].data_origin,
                PlatformDataErased::from_event(&events[0]),
            ),
            (
                EventSource::Core,
                None,
                DataOrigin::Local,
                Some(PlatformDataErased {
                    platform_id: PlatformId::YouTube
                }),
            )
        );
    }
}
