use forge_types::RecoverMutex;
use std::sync::{Arc, Mutex};

use forge_platform_core::PlatformError;
use futures::future::BoxFuture;

pub(crate) use forge_platform_core::test_support::{LedgerOp, MemoryBanLedger};

use crate::account::credentials::YouTubeBroadcaster;

pub(crate) const TEST_BROADCASTER_CHANNEL_ID: &str = "UCbroadcaster";
pub(crate) const TEST_BROADCASTER_TITLE: &str = "Broadcaster";

pub(crate) type BroadcasterSource =
    Arc<dyn Fn() -> BoxFuture<'static, Result<YouTubeBroadcaster, PlatformError>> + Send + Sync>;

pub(crate) fn test_broadcaster() -> YouTubeBroadcaster {
    YouTubeBroadcaster {
        channel_id: TEST_BROADCASTER_CHANNEL_ID.to_owned(),
        channel_title: TEST_BROADCASTER_TITLE.to_owned(),
    }
}

pub(crate) fn broadcaster_source() -> BroadcasterSource {
    Arc::new(|| Box::pin(async { Ok(test_broadcaster()) }))
}

pub(crate) fn switchable_broadcaster_source(
    current: Arc<Mutex<YouTubeBroadcaster>>,
) -> BroadcasterSource {
    Arc::new(move || {
        let broadcaster = current.lock_recover().clone();
        Box::pin(async move { Ok(broadcaster) })
    })
}

pub(crate) fn signed_out_broadcaster_source() -> BroadcasterSource {
    Arc::new(|| {
        Box::pin(async {
            Err(PlatformError::ReauthRequired {
                platform: "youtube".to_owned(),
            })
        })
    })
}
