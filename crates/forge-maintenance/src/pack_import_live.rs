use std::collections::HashSet;
use std::hash::Hash;
use std::sync::Arc;

use forge_engine::MembershipOutcome;
use forge_hotkey::HotkeyReconciler;
use forge_overlay_delivery::OverlayDeliveryError;
use forge_speak_queue::{
    PipelineConfigHandle, SpeakCommand, SpeakQueueHandle, build_config, repeat_window,
};
use forge_speech_types::AliasId;
use forge_speech_types::IgnoreProfile;
use forge_storage::{DataProvider, OverlayId, StorageError};
use forge_transfer::{
    PackItemKind, PackWrittenItem, SetupImportOutcome, SetupLivePart, SetupQueueChanges,
};
use forge_types::{Queue, Shared};

use crate::pack_services::PackServices;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveTargets {
    queues: Vec<String>,
    scripts: bool,
    overlays: Vec<OverlayId>,
}

impl LiveTargets {
    pub(crate) fn of(written: &[PackWrittenItem]) -> Self {
        let mut targets = Self::default();
        for item in written {
            match item.key.kind {
                PackItemKind::Queue => targets.queues.push(item.local_id.clone()),
                PackItemKind::Script => targets.scripts = true,
                PackItemKind::Overlay => targets.overlays.push(OverlayId::new(&item.local_id)),
                PackItemKind::Media
                | PackItemKind::Global
                | PackItemKind::Clip
                | PackItemKind::Trigger
                | PackItemKind::Action => {}
            }
        }
        targets
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LiveRefresh {
    Applied,
    NeedsRestart,
}

pub(crate) async fn refresh_live(services: &PackServices, targets: LiveTargets) -> LiveRefresh {
    let queues = refresh_queues(services, &targets.queues).await;
    let scripts = !targets.scripts || refresh_scripts(services).await;
    let overlays = refresh_overlays(services, &targets.overlays).await;
    if queues && scripts && overlays {
        LiveRefresh::Applied
    } else {
        LiveRefresh::NeedsRestart
    }
}

async fn refresh_queues(services: &PackServices, ids: &[String]) -> bool {
    if ids.is_empty() {
        return true;
    }
    let queues = match services.backend.queue_repo().list().await {
        Ok(queues) => queues,
        Err(error) => {
            tracing::warn!(%error, "imported queues could not be read back");
            return false;
        }
    };
    let mut live = true;
    for id in ids {
        let Some(queue) = queues.iter().find(|queue| queue.id.to_string() == *id) else {
            tracing::warn!(queue = %id, "imported queue is missing after the import");
            live = false;
            continue;
        };
        live &= bring_queue_live(services, queue).await;
    }
    live
}

async fn bring_queue_live(services: &PackServices, queue: &Queue) -> bool {
    match services.scheduler.ensure_live(queue.clone()).await {
        Ok(MembershipOutcome::Applied | MembershipOutcome::AlreadyRegistered) => true,
        Ok(MembershipOutcome::NotFound) => {
            tracing::warn!(queue = %queue.id, "imported queue is unknown to the scheduler");
            false
        }
        Err(error) => {
            tracing::warn!(queue = %queue.id, %error, "imported queue could not go live");
            false
        }
    }
}

async fn refresh_scripts(services: &PackServices) -> bool {
    match services
        .scripts
        .load_all(services.backend.script_repo().as_ref())
        .await
    {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "scripts could not be reloaded after the pack import");
            false
        }
    }
}

async fn refresh_overlays(services: &PackServices, ids: &[OverlayId]) -> bool {
    let mut live = true;
    for id in ids {
        if let Err(error) = services
            .overlays
            .materialize(id, services.overlay_samples.as_ref())
            .await
        {
            tracing::warn!(overlay = %id, %error, "imported overlay could not be regenerated");
            live = false;
        }
    }
    live
}

#[derive(Clone, Default)]
pub struct SetupLiveHandles {
    pub hotkeys: Option<Arc<HotkeyReconciler>>,
    pub speak: Option<SpeakQueueHandle>,
    pub pipeline_config: Option<PipelineConfigHandle>,
    pub bot_accounts: Option<Shared<Vec<String>>>,
}

#[derive(Debug)]
pub(crate) struct VoiceBaseline {
    alias_ids: Vec<AliasId>,
    ignore_profile: IgnoreProfile,
}

pub(crate) async fn voice_baseline(provider: &dyn DataProvider) -> Option<VoiceBaseline> {
    let repo = provider.voice_alias_repo();
    let read = async {
        let aliases = repo.list().await?;
        let ignore_profile = repo.get_ignore_profile().await?;
        Ok::<_, StorageError>(VoiceBaseline {
            alias_ids: aliases.into_iter().map(|alias| alias.id).collect(),
            ignore_profile,
        })
    }
    .await;
    match read {
        Ok(baseline) => Some(baseline),
        Err(error) => {
            tracing::warn!(%error, "voice settings could not be read before the setup import");
            None
        }
    }
}

pub(crate) async fn refresh_setup_live(
    services: &PackServices,
    live: &SetupLiveHandles,
    outcome: &SetupImportOutcome,
    baseline: Option<&VoiceBaseline>,
) -> LiveRefresh {
    let mut applied = true;
    for part in &outcome.refresh {
        applied &= match part {
            SetupLivePart::Queues => apply_queue_changes(services, &outcome.queues).await,
            SetupLivePart::Scripts => refresh_scripts(services).await,
            SetupLivePart::Overlays => materialize_stored_overlays(services).await,
            SetupLivePart::Hotkeys => refresh_hotkeys(live).await,
            SetupLivePart::Tts => refresh_tts(services, live, baseline).await,
        };
    }
    if applied {
        LiveRefresh::Applied
    } else {
        LiveRefresh::NeedsRestart
    }
}

async fn apply_queue_changes(services: &PackServices, changes: &SetupQueueChanges) -> bool {
    let mut live = true;
    for queue in changes.added.iter().chain(&changes.changed) {
        live &= bring_queue_live(services, queue).await;
    }
    for id in &changes.removed {
        match services.scheduler.deregister(*id).await {
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(queue = %id, %error, "removed queue could not leave the scheduler");
                live = false;
            }
        }
    }
    live
}

async fn materialize_stored_overlays(services: &PackServices) -> bool {
    let overlays = match services.backend.overlay_repo().list().await {
        Ok(overlays) => overlays,
        Err(error) => {
            tracing::warn!(%error, "imported overlays could not be read back");
            return false;
        }
    };
    let mut live = true;
    for overlay in overlays {
        match services
            .overlays
            .materialize(&overlay.id, services.overlay_samples.as_ref())
            .await
        {
            Ok(_) => {}
            Err(OverlayDeliveryError::UnavailableOverlayKind { id, kind_id }) => {
                tracing::info!(overlay = %id, %kind_id, "imported overlay type is not in this build");
            }
            Err(error) => {
                tracing::warn!(overlay = %overlay.id, %error, "imported overlay could not be regenerated");
                live = false;
            }
        }
    }
    live
}

async fn refresh_hotkeys(live: &SetupLiveHandles) -> bool {
    if let Some(reconciler) = &live.hotkeys {
        reconciler.reconcile().await;
    }
    true
}

async fn refresh_tts(
    services: &PackServices,
    live: &SetupLiveHandles,
    baseline: Option<&VoiceBaseline>,
) -> bool {
    let Some(baseline) = baseline else {
        return false;
    };
    let filters = services.backend.tts_filters_repo();
    let voices = services.backend.voice_alias_repo();
    let read = async {
        let rules = filters.list_rules().await?;
        let settings = filters.get_pipeline_settings().await?;
        let aliases = voices.list().await?;
        let strategy = voices.get_strategy().await?;
        let ignore_profile = voices.get_ignore_profile().await?;
        Ok::<_, StorageError>((rules, settings, aliases, strategy, ignore_profile))
    }
    .await;
    let (rules, settings, aliases, strategy, ignore_profile) = match read {
        Ok(read) => read,
        Err(error) => {
            tracing::warn!(%error, "imported speech settings could not be read back");
            return false;
        }
    };
    if let Some(bot_accounts) = &live.bot_accounts {
        bot_accounts.store(settings.bot_accounts.clone());
    }
    if let Some(pipeline) = &live.pipeline_config {
        pipeline.swap(build_config(&rules, &settings).dropping_invalid().0);
    }
    let mut applied = same_ignore_profile(&baseline.ignore_profile, &ignore_profile);
    let Some(speak) = &live.speak else {
        return applied;
    };
    let commands = baseline
        .alias_ids
        .iter()
        .cloned()
        .map(SpeakCommand::RemoveAlias)
        .chain(aliases.into_iter().map(SpeakCommand::SetAlias))
        .chain([
            SpeakCommand::SetStrategy(strategy),
            SpeakCommand::SetRepeatWindow(repeat_window(&settings)),
        ]);
    for command in commands {
        if let Err(error) = speak.send(command).await {
            tracing::warn!(%error, "imported voice settings could not reach the speech queue");
            applied = false;
        }
    }
    applied
}

fn same_ignore_profile(before: &IgnoreProfile, after: &IgnoreProfile) -> bool {
    same_members(&before.excluded_voice_ids, &after.excluded_voice_ids)
        && same_members(&before.excluded_locales, &after.excluded_locales)
}

fn same_members<T: Eq + Hash>(before: &[T], after: &[T]) -> bool {
    before.iter().collect::<HashSet<_>>() == after.iter().collect::<HashSet<_>>()
}
