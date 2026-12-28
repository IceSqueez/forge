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

pub(super) struct OverlayAudioDestination {
    server: ServerHandle,
    overlays: OverlayServiceHandle,
    pending: Mutex<HashMap<String, Pending>>,
}

impl OverlayAudioDestination {
    pub(super) fn new(server: ServerHandle, overlays: OverlayServiceHandle) -> Self {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use forge_audio::{PlaybackCorrelation, RemoteClip};
    use forge_bus::EventBus;
    use forge_overlay::kinds::alert::KIND_ID as RECEIVER_KIND;
    use forge_overlay::{OverlayKindRegistry, config, register_builtin_kinds};
    use forge_overlay_delivery::{OverlayFrameSink, OverlayReceivers};
    use forge_storage::{MockOverlayRepo, OverlayRepo};

    use super::*;
    use crate::test_support::{overlay_named, stopped_server_handle, test_backend};
    use forge_bus::NullEventLogRepo;

    const DESTINATION: &str = "stage-audio";

    const HANG_GUARD: Duration = Duration::from_secs(30);

    struct FakePages {
        receivers: OverlayReceivers,
        pushed: Mutex<Vec<serde_json::Value>>,
    }

    impl FakePages {
        fn with(receivers: OverlayReceivers) -> Arc<Self> {
            Arc::new(Self {
                receivers,
                pushed: Mutex::new(Vec::new()),
            })
        }

        fn pushed(&self) -> Vec<serde_json::Value> {
            self.pushed.lock_recover().clone()
        }

        fn forget_what_was_pushed(&self) {
            self.pushed.lock_recover().clear();
        }
    }

    #[async_trait]
    impl OverlayFrameSink for FakePages {
        async fn deliver_content(
            &self,
            _: &OverlayId,
            content: serde_json::Value,
            _: Option<u64>,
        ) -> OverlayReceivers {
            self.pushed.lock_recover().push(content);
            self.receivers
        }

        async fn deliver_reload(&self, _: &OverlayId) {}

        async fn revoke(&self, _: &OverlayId) {}
    }

    fn field(content: &serde_json::Value, key: &str) -> String {
        content
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| panic!("the delivered content carries no {key}"))
            .to_owned()
    }

    fn clip() -> RemoteClip {
        RemoteClip {
            bytes: vec![0_u8; 64],
            media_type: forge_audio::ClipMediaType::Wave,
            duration_ms: 250,
            correlation: None,
        }
    }

    fn destination_id() -> RemoteDestinationId {
        RemoteDestinationId::new(DESTINATION)
    }

    async fn audio_overlay(
        receivers: OverlayReceivers,
        known: bool,
    ) -> (OverlayAudioDestination, Arc<FakePages>) {
        let (backend, _writes) = test_backend();
        let server = stopped_server_handle(&backend).await;
        let pages = FakePages::with(receivers);

        let mut repo = MockOverlayRepo::new();
        repo.expect_get()
            .returning(move |id| Ok(known.then(|| overlay_named(id.as_str(), RECEIVER_KIND))));

        let mut kinds = OverlayKindRegistry::new();
        register_builtin_kinds(&mut kinds).expect("the builtin overlay kinds register");

        let overlays = OverlayServiceHandle::new(forge_overlay_delivery::OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
            settings: backend.settings_repo(),
            kinds: Arc::new(kinds),
            bus: EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
            frames: Arc::clone(&pages) as Arc<dyn OverlayFrameSink>,
            media: None,
            speaker: None,
            latest: None,
        });

        (OverlayAudioDestination::new(server, overlays), pages)
    }

    async fn settled(
        destination: &OverlayAudioDestination,
        clip_id: &RemoteClipId,
    ) -> Result<RemoteVerdict, AudioError> {
        tokio::time::timeout(HANG_GUARD, destination.verdict(clip_id))
            .await
            .expect("the clip settles rather than hanging")
    }

    async fn listening() -> (OverlayAudioDestination, Arc<FakePages>) {
        audio_overlay(
            OverlayReceivers {
                sources: 1,
                preview_tabs: 0,
            },
            true,
        )
        .await
    }

    const SHOW_TOKEN: &str = "01J9ZC4W6R7Q2N3M4K5P6S7T8V";

    async fn pushed_command(command: RemoteCommand) -> (serde_json::Value, RemoteClipId) {
        let (destination, pages) = listening().await;
        let delivered = destination
            .deliver(&destination_id(), clip())
            .await
            .expect("the clip is announced");
        pages.forget_what_was_pushed();

        destination
            .control(&destination_id(), &delivered.clip_id, command)
            .await
            .expect("the command is pushed");

        let content = pages.pushed().pop().expect("one command was pushed");
        (content, delivered.clip_id)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Class {
        Played,
        Refused,
        Unknown,
    }

    fn class(verdict: &RemoteVerdict) -> Class {
        match verdict {
            RemoteVerdict::Played => Class::Played,
            RemoteVerdict::Refused { .. } => Class::Refused,
            RemoteVerdict::Unknown { .. } => Class::Unknown,
        }
    }

    async fn abandon_verdict_wait(destination: &OverlayAudioDestination, clip_id: &RemoteClipId) {
        let abandoned = tokio::time::timeout(Duration::ZERO, destination.verdict(clip_id)).await;
        assert!(
            abandoned.is_err(),
            "the clip settled before anyone reported"
        );
    }

    mod deliver {
        use super::*;

        #[tokio::test]
        async fn announces_distinct_clip_id_per_delivery() {
            let (destination, pages) = listening().await;

            let first = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the first clip is announced");
            let second = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the second clip is announced");

            assert_ne!(first.clip_id.expose(), second.clip_id.expose());
            assert_eq!(
                pages
                    .pushed()
                    .iter()
                    .map(|content| field(content, config::CLIP_ID))
                    .collect::<Vec<_>>(),
                vec![
                    first.clip_id.expose().to_owned(),
                    second.clip_id.expose().to_owned()
                ]
            );
        }

        #[rstest::rstest]
        #[case::show_clip(Some(PlaybackCorrelation::new(SHOW_TOKEN)), Some(SHOW_TOKEN))]
        #[case::plain_clip(None, None)]
        #[tokio::test]
        async fn announces_show_token(
            #[case] correlation: Option<PlaybackCorrelation>,
            #[case] expected: Option<&str>,
        ) {
            let (destination, pages) = listening().await;

            destination
                .deliver(
                    &destination_id(),
                    RemoteClip {
                        correlation,
                        ..clip()
                    },
                )
                .await
                .expect("the clip is announced");

            let content = pages.pushed().pop().expect("one announcement was pushed");
            assert_eq!(
                content
                    .get(config::SHOW)
                    .and_then(serde_json::Value::as_str),
                expected
            );
        }

        #[rstest::rstest]
        #[case::clip_path(config::CLIP_PATH)]
        #[case::report_path(config::REPORT_PATH)]
        #[tokio::test]
        async fn clip_id_absent_from_fetch_address(#[case] key: &str) {
            let (destination, pages) = listening().await;

            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");

            let content = pages.pushed().pop().expect("one announcement was pushed");
            assert!(!field(&content, key).contains(delivered.clip_id.expose()));
        }

        #[rstest::rstest]
        #[case::sources_with_tabs(2, 3, 2)]
        #[case::tabs_only(0, 3, 0)]
        #[tokio::test]
        async fn live_players_counts_sources_only(
            #[case] sources: usize,
            #[case] preview_tabs: usize,
            #[case] expected: usize,
        ) {
            let (destination, _pages) = audio_overlay(
                OverlayReceivers {
                    sources,
                    preview_tabs,
                },
                true,
            )
            .await;

            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");

            assert_eq!(delivered.live_players, expected);
        }

        #[tokio::test]
        async fn refuses_when_no_overlay_reached() {
            let (destination, pages) = audio_overlay(
                OverlayReceivers {
                    sources: 1,
                    preview_tabs: 0,
                },
                false,
            )
            .await;

            let refused = destination.deliver(&destination_id(), clip()).await;

            assert!(matches!(refused, Err(AudioError::RemoteDestination(_))));
            assert!(pages.pushed().is_empty());
        }
    }

    mod control {
        use super::*;

        #[tokio::test]
        async fn unknown_clip_pushes_nothing() {
            let (destination, pages) = listening().await;

            destination
                .control(
                    &destination_id(),
                    &RemoteClipId::new("01JQZZZZZZZZZZZZZZZZZZZZZZ"),
                    RemoteCommand::Pause,
                )
                .await
                .expect("an unknown clip is not an error");

            assert!(pages.pushed().is_empty());
        }

        #[rstest::rstest]
        #[case::stop(RemoteCommand::Stop, AudioCommand::Stop)]
        #[case::pause(RemoteCommand::Pause, AudioCommand::Pause)]
        #[case::resume(RemoteCommand::Resume, AudioCommand::Resume)]
        #[tokio::test]
        async fn pushes_named_verb(#[case] command: RemoteCommand, #[case] expected: AudioCommand) {
            let (content, _clip_id) = pushed_command(command).await;

            assert_eq!(field(&content, config::COMMAND), expected.as_str());
        }

        #[tokio::test]
        async fn addresses_own_clip() {
            let (content, clip_id) = pushed_command(RemoteCommand::Pause).await;

            assert_eq!(field(&content, config::CLIP_ID), clip_id.expose());
        }

        #[tokio::test]
        async fn stop_settles_verdict_as_unknown() {
            let (destination, _pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");

            let target = destination_id();
            let (outcome, stopped) = tokio::time::timeout(HANG_GUARD, async {
                tokio::join!(
                    destination.verdict(&delivered.clip_id),
                    destination.control(&target, &delivered.clip_id, RemoteCommand::Stop)
                )
            })
            .await
            .expect("the clip settles rather than hanging");

            stopped.expect("the stop is pushed");
            assert!(matches!(
                outcome.expect("the clip settles"),
                RemoteVerdict::Unknown { .. }
            ));
        }

        #[tokio::test]
        async fn forgets_stopped_clip() {
            let (destination, pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");

            destination
                .control(&destination_id(), &delivered.clip_id, RemoteCommand::Stop)
                .await
                .expect("the stop is pushed");
            pages.forget_what_was_pushed();

            destination
                .control(&destination_id(), &delivered.clip_id, RemoteCommand::Resume)
                .await
                .expect("a forgotten clip is not an error");

            assert!(pages.pushed().is_empty());
            assert!(settled(&destination, &delivered.clip_id).await.is_err());
        }

        #[tokio::test]
        async fn stop_after_dropped_wait_still_takes_effect() {
            let (destination, pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");
            let capability = destination
                .capability_of(delivered.clip_id.expose())
                .expect("the announced clip is pending");
            let abandoned =
                tokio::time::timeout(Duration::ZERO, destination.verdict(&delivered.clip_id)).await;
            assert!(
                abandoned.is_err(),
                "the clip settled before anyone reported"
            );
            pages.forget_what_was_pushed();

            destination
                .control(&destination_id(), &delivered.clip_id, RemoteCommand::Stop)
                .await
                .expect("the stop is pushed");

            let content = pages.pushed().pop().expect("the stop reached the page");
            assert_eq!(
                field(&content, config::COMMAND),
                AudioCommand::Stop.as_str()
            );
            assert!(
                !destination.server.hold_audio_clip(&capability),
                "the stop must withdraw the clip from the server"
            );
        }

        #[tokio::test]
        async fn stop_succeeds_after_clip_revoked() {
            let (destination, _pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");
            let capability = destination
                .capability_of(delivered.clip_id.expose())
                .expect("the announced clip is pending");
            abandon_verdict_wait(&destination, &delivered.clip_id).await;
            destination.server.revoke_audio_clip(&capability);

            let stopped = destination
                .control(&destination_id(), &delivered.clip_id, RemoteCommand::Stop)
                .await;

            assert!(stopped.is_ok(), "{stopped:?}");
        }
    }

    mod verdict {
        use super::*;

        #[tokio::test]
        async fn dropped_wait_revokes_clip() {
            let (destination, _pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");
            let capability = destination
                .capability_of(delivered.clip_id.expose())
                .expect("the announced clip is pending");

            let abandoned =
                tokio::time::timeout(Duration::ZERO, destination.verdict(&delivered.clip_id)).await;
            assert!(
                abandoned.is_err(),
                "the clip settled before anyone reported"
            );

            tokio::time::timeout(HANG_GUARD, async {
                while destination.server.hold_audio_clip(&capability) {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("the abandoned clip is revoked");
        }

        #[tokio::test]
        async fn unknown_clip_returns_error() {
            let (destination, _pages) = listening().await;

            let refused = settled(
                &destination,
                &RemoteClipId::new("01JQZZZZZZZZZZZZZZZZZZZZZZ"),
            )
            .await;

            assert!(matches!(refused, Err(AudioError::RemoteDestination(_))));
        }

        #[test]
        fn maps_every_clip_outcome_to_its_class() {
            let expected = [
                (ClipOutcome::Played, Class::Played),
                (
                    ClipOutcome::Refused {
                        reason: "the page is muted".to_owned(),
                    },
                    Class::Refused,
                ),
                (ClipOutcome::NeverFetched, Class::Refused),
                (ClipOutcome::NoVerdict, Class::Unknown),
                (ClipOutcome::Revoked, Class::Unknown),
                (ClipOutcome::ServerStopped, Class::Unknown),
            ];
            let wanted: Vec<Class> = expected.iter().map(|(_, class)| *class).collect();

            let mapped: Vec<Class> = expected
                .into_iter()
                .map(|(outcome, _)| class(&verdict_of(outcome)))
                .collect();

            assert_eq!(mapped, wanted);
        }

        #[tokio::test]
        async fn revoked_clip_settles_as_withdrawn() {
            let (destination, _pages) = listening().await;
            let delivered = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");
            let capability = destination
                .capability_of(delivered.clip_id.expose())
                .expect("the announced clip is pending");

            destination.server.revoke_audio_clip(&capability);
            let verdict = settled(&destination, &delivered.clip_id).await;

            assert_eq!(
                verdict.ok(),
                Some(RemoteVerdict::Unknown {
                    reason: RemoteFailure::Withdrawn
                })
            );
        }
    }

    mod pending {
        use super::*;

        #[tokio::test]
        async fn next_delivery_prunes_abandoned_clip() {
            let (destination, _pages) = listening().await;
            let dropped = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");
            abandon_verdict_wait(&destination, &dropped.clip_id).await;
            let kept_until_then = destination
                .capability_of(dropped.clip_id.expose())
                .is_some();

            let next = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the next clip is announced");

            assert_eq!(
                (
                    kept_until_then,
                    destination
                        .capability_of(dropped.clip_id.expose())
                        .is_some(),
                    destination.capability_of(next.clip_id.expose()).is_some(),
                ),
                (true, false, true)
            );
        }

        #[tokio::test]
        async fn next_delivery_keeps_awaited_clip() {
            let (destination, _pages) = listening().await;
            let waiting = destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the clip is announced");

            destination
                .deliver(&destination_id(), clip())
                .await
                .expect("the next clip is announced");

            assert!(
                destination
                    .capability_of(waiting.clip_id.expose())
                    .is_some()
            );
        }
    }
}
