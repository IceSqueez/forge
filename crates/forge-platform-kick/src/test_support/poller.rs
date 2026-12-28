use std::sync::Arc;

use forge_net::Gateway;
use forge_platform_core::PlatformError;
use futures::future::BoxFuture;
use tokio::sync::mpsc;

use crate::api::channel::KickChannel;
use crate::api::poller::{KickPollerHandle, KickViewerSource, TokenSource, spawn_kick_poller};
use crate::api::rewards::KickRewards;

const EVENT_BUFFER: usize = 8;

pub(crate) fn token_never_ready() -> TokenSource {
    Arc::new(|| {
        Box::pin(std::future::pending::<Result<String, PlatformError>>()) as BoxFuture<'static, _>
    })
}

pub(crate) fn token_granted() -> TokenSource {
    Arc::new(|| {
        Box::pin(async { Ok::<_, PlatformError>("kick_poller_token".to_owned()) })
            as BoxFuture<'static, _>
    })
}

pub(crate) fn token_rejected() -> TokenSource {
    Arc::new(|| {
        Box::pin(async {
            Err::<String, _>(PlatformError::Auth {
                reason: "not authorized".to_owned(),
            })
        }) as BoxFuture<'static, _>
    })
}

pub(crate) fn poller_over(
    api: Gateway,
    token_source: TokenSource,
) -> (KickViewerSource, KickPollerHandle) {
    let (event_tx, _events) = mpsc::channel(EVENT_BUFFER);
    spawn_kick_poller(
        Arc::new(KickChannel::new(api.clone())),
        Arc::new(KickRewards::new(api)),
        token_source,
        event_tx,
    )
}

pub(crate) fn idle_poller() -> (KickViewerSource, KickPollerHandle) {
    poller_over(super::unreachable_api(), token_never_ready())
}
