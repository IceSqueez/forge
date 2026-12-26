use forge_types::{ClipCapability, RecoverMutex, RemoteClipId};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use forge_audio::{
    AudioError, RemoteAudioDestination, RemoteClip, RemoteCommand, RemoteDelivery,
    RemoteDestinationId, RemoteFailure, RemoteVerdict,
};
use forge_overlay::{
    AudioAnnouncement, AudioCommand, announcement_content, command_content, joined_to_show,
};
use forge_overlay_delivery::{OverlayDelivery, OverlayServiceHandle};
use forge_server::{ClipMediaType, ClipOffer, ClipOutcome, ClipOutcomeHandle, ServerHandle};
use forge_storage::OverlayId;
use ulid::Ulid;

struct Pending {
    capability: ClipCapability,
    outcome: Option<ClipOutcomeHandle>,
    withdrawn: bool,
}

struct PendingEntryGuard<'a> {
    destination: &'a OverlayAudioDestination,
    clip_id: &'a str,
    abandoned: bool,
}

impl Drop for PendingEntryGuard<'_> {
    fn drop(&mut self) {
        if !self.abandoned {
            self.destination.forget(self.clip_id);
            return;
        }
        let Some(capability) = self.destination.withdraw_until_next_clip(self.clip_id) else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let server = self.destination.server.clone();
            runtime.spawn(async move { server.revoke_audio_clip(&capability) });
        }
    }
}

pub(crate) struct OverlayAudioDestination {
    server: ServerHandle,
    overlays: OverlayServiceHandle,
    pending: Mutex<HashMap<String, Pending>>,
}

impl OverlayAudioDestination {
    pub(crate) fn new(server: ServerHandle, overlays: OverlayServiceHandle) -> Self {
        Self {
            server,
            overlays,
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn pending(&self) -> MutexGuard<'_, HashMap<String, Pending>> {
        self.pending.lock_recover()
    }

    fn register(&self, clip_id: String, capability: ClipCapability, outcome: ClipOutcomeHandle) {
        let mut pending = self.pending();
        pending.retain(|_, entry| !entry.withdrawn);
        pending.insert(
            clip_id,
            Pending {
                capability,
                outcome: Some(outcome),
                withdrawn: false,
            },
        );
    }

    fn capability_of(&self, clip_id: &str) -> Option<ClipCapability> {
        self.pending()
            .get(clip_id)
            .map(|pending| pending.capability.clone())
    }

    fn take_outcome(&self, clip_id: &str) -> Option<ClipOutcomeHandle> {
        self.pending()
            .get_mut(clip_id)
            .and_then(|pending| pending.outcome.take())
    }

    fn withdraw_until_next_clip(&self, clip_id: &str) -> Option<ClipCapability> {
        self.pending().get_mut(clip_id).map(|pending| {
            pending.withdrawn = true;
            pending.capability.clone()
        })
    }

    fn forget(&self, clip_id: &str) -> Option<ClipCapability> {
        self.pending()
            .remove(clip_id)
            .map(|pending| pending.capability)
    }
}

#[async_trait]
impl RemoteAudioDestination for OverlayAudioDestination {
    async fn deliver(
        &self,
        destination: &RemoteDestinationId,
        clip: RemoteClip,
    ) -> Result<RemoteDelivery, AudioError> {
        let identity = OverlayId::new(destination.as_str());
        let RemoteClip {
            bytes,
            media_type,
            duration_ms,
            correlation,
        } = clip;
        let expected_players = self.overlays.receivers(&identity).await.sources;

        let (ticket, outcome) = self
            .server
            .offer_audio_clip(
                &identity,
                ClipOffer {
                    bytes,
                    media_type: server_media_type(media_type),
                    duration_ms,
                },
            )
            .map_err(|error| {
                tracing::warn!(%error, "remote audio: the server did not take the clip");
                AudioError::RemoteDestination(RemoteFailure::ClipNotOffered)
            })?;
        self.server
            .admit_audio_players(ticket.capability(), expected_players);

        let clip_id = Ulid::generate().to_string();
        let content = announcement_content(&AudioAnnouncement {
            clip_id: &clip_id,
            clip_path: ticket.clip_path(),
            report_path: ticket.report_path(),
            media_type: media_type.as_str(),
            duration_ms,
        });
        let content = match &correlation {
            Some(show) => joined_to_show(content, show.as_str()),
            None => content,
        };
        self.register(clip_id.clone(), ticket.capability().clone(), outcome);

        match self.overlays.deliver_audio(&identity, content).await {
            Ok(delivery) => {
                let live_players = live_players(delivery);
                self.server
                    .admit_audio_players(ticket.capability(), live_players);
                Ok(RemoteDelivery {
                    clip_id: RemoteClipId::new(clip_id),
                    live_players,
                })
            }
            Err(error) => {
                if let Some(capability) = self.forget(&clip_id) {
                    self.server.revoke_audio_clip(&capability);
                }
                tracing::warn!(%error, "remote audio: the clip did not reach the overlay");
                Err(AudioError::RemoteDestination(RemoteFailure::NotDelivered))
            }
        }
    }

    async fn control(
        &self,
        destination: &RemoteDestinationId,
        clip_id: &RemoteClipId,
        command: RemoteCommand,
    ) -> Result<(), AudioError> {
        let Some(capability) = self.capability_of(clip_id.expose()) else {
            return Ok(());
        };

        match command {
            RemoteCommand::Pause => {
                self.server.hold_audio_clip(&capability);
            }
            RemoteCommand::Resume => {
                self.server.release_audio_clip(&capability);
            }
            RemoteCommand::Stop => {}
        }

        let identity = OverlayId::new(destination.as_str());
        let content = command_content(overlay_command(command), Some(clip_id.expose()));
        let pushed = self.overlays.deliver_audio(&identity, content).await;

        if matches!(command, RemoteCommand::Stop) {
            self.forget(clip_id.expose());
            self.server.revoke_audio_clip(&capability);
        }

        pushed.map(|_| ()).map_err(|error| {
            tracing::warn!(%error, "remote audio: the control did not reach the overlay");
            AudioError::RemoteDestination(RemoteFailure::NotDelivered)
        })
    }

    async fn verdict(&self, clip_id: &RemoteClipId) -> Result<RemoteVerdict, AudioError> {
        let Some(outcome) = self.take_outcome(clip_id.expose()) else {
            return Err(AudioError::RemoteDestination(RemoteFailure::NotPending));
        };
        let mut entry = PendingEntryGuard {
            destination: self,
            clip_id: clip_id.expose(),
            abandoned: true,
        };
        let settled = outcome.recv().await;
        entry.abandoned = false;
        drop(entry);
        Ok(verdict_of(settled))
    }
}

fn server_media_type(media_type: forge_audio::ClipMediaType) -> ClipMediaType {
    match media_type {
        forge_audio::ClipMediaType::Wave => ClipMediaType::Wave,
    }
}

fn overlay_command(command: RemoteCommand) -> AudioCommand {
    match command {
        RemoteCommand::Stop => AudioCommand::Stop,
        RemoteCommand::Pause => AudioCommand::Pause,
        RemoteCommand::Resume => AudioCommand::Resume,
    }
}

fn live_players(delivery: OverlayDelivery) -> usize {
    match delivery {
        OverlayDelivery::Delivered { sources } => sources,
        OverlayDelivery::OnlyPreview { .. } | OverlayDelivery::NoPage => 0,
    }
}

fn verdict_of(outcome: ClipOutcome) -> RemoteVerdict {
    match outcome {
        ClipOutcome::Played => RemoteVerdict::Played,
        ClipOutcome::Refused { reason } => RemoteVerdict::Refused {
            reason: RemoteFailure::PageRefused(reason),
        },
        ClipOutcome::NeverFetched => RemoteVerdict::Refused {
            reason: RemoteFailure::NeverFetched,
        },
        ClipOutcome::NoVerdict => RemoteVerdict::Unknown {
            reason: RemoteFailure::NoVerdict,
        },
        ClipOutcome::Revoked => RemoteVerdict::Unknown {
            reason: RemoteFailure::Withdrawn,
        },
        ClipOutcome::ServerStopped => RemoteVerdict::Unknown {
            reason: RemoteFailure::ServerStopped,
        },
    }
}
