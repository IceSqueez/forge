use forge_audio::AudioRoute;
use forge_storage::{OverlayId, SettingsRepo, StorageError};

use super::router::AudioRouter;
use super::routes::{AudioDomain, load_audio_routes, set_destination, set_route};

pub async fn current_receiver(settings: &dyn SettingsRepo) -> Option<OverlayId> {
    load_audio_routes(settings).await.destination
}

pub async fn assign_receiver(
    settings: &dyn SettingsRepo,
    router: &AudioRouter,
    destination: Option<&OverlayId>,
) -> Result<(), StorageError> {
    route_audio_to(settings, destination).await?;
    router.apply().await;
    Ok(())
}

pub(super) async fn release_receiver(
    settings: &dyn SettingsRepo,
    id: &OverlayId,
) -> Result<bool, StorageError> {
    if current_receiver(settings).await.as_ref() != Some(id) {
        return Ok(false);
    }
    set_destination(settings, None).await?;
    Ok(true)
}

pub(super) async fn restore_receiver(settings: &dyn SettingsRepo, id: &OverlayId) {
    if let Err(error) = set_destination(settings, Some(id)).await {
        tracing::warn!(overlay = %id, %error, "audio receiver not restored after a failed delete");
    }
}

async fn route_audio_to(
    settings: &dyn SettingsRepo,
    destination: Option<&OverlayId>,
) -> Result<(), StorageError> {
    let mut replaced = Vec::new();
    let written = claim_and_set_destination(settings, destination, &mut replaced).await;
    if written.is_err() {
        for (domain, route) in replaced {
            if let Err(error) = set_route(settings, domain, route).await {
                tracing::warn!(%error, "audio route not restored after a failed receiver change");
            }
        }
    }
    written
}

async fn claim_and_set_destination(
    settings: &dyn SettingsRepo,
    destination: Option<&OverlayId>,
    replaced: &mut Vec<(AudioDomain, AudioRoute)>,
) -> Result<(), StorageError> {
    if destination.is_some() {
        let routes = load_audio_routes(settings).await;
        for (domain, route) in [
            (AudioDomain::Speech, routes.speech),
            (AudioDomain::Clips, routes.clips),
        ] {
            let claimed = route_for_receiver(route);
            if claimed != route {
                set_route(settings, domain, claimed).await?;
                replaced.push((domain, route));
            }
        }
    }
    set_destination(settings, destination).await
}

fn route_for_receiver(route: AudioRoute) -> AudioRoute {
    if route.plays_overlay() {
        route
    } else {
        AudioRoute::Overlay
    }
}
