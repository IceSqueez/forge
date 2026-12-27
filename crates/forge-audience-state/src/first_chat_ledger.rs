use forge_types::{ChatViewer, PlatformId, RecoverMutex};
use std::collections::HashSet;
use std::sync::Mutex;

use forge_events::Event;
use forge_storage::{StorageError, ViewerRepo};

use forge_bus::EventStamp;

pub struct FirstChatLedger {
    seen: Mutex<HashSet<(PlatformId, String)>>,
}

impl FirstChatLedger {
    pub async fn load(repo: &dyn ViewerRepo) -> Result<Self, StorageError> {
        let seen = repo
            .list()
            .await?
            .into_iter()
            .map(|viewer| (viewer.platform, viewer.viewer_id))
            .collect();
        Ok(Self {
            seen: Mutex::new(seen),
        })
    }
}

impl EventStamp for FirstChatLedger {
    fn stamp(&self, event: &mut Event) {
        if event.replay {
            return;
        }
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        let Some(mut viewer) = ChatViewer::read(&event.payload) else {
            return;
        };
        let first = self
            .seen
            .lock_recover()
            .insert((platform, viewer.id.clone()));
        if viewer.first_message != first {
            viewer.first_message = first;
            viewer.attach(&mut event.payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use forge_storage::MockViewerRepo;
    use forge_storage::Viewer;
    use time::OffsetDateTime;

    use super::*;

    fn known(platform: PlatformId, viewer_id: &str) -> Viewer {
        Viewer {
            viewer_id: viewer_id.to_owned(),
            platform,
            username: viewer_id.to_owned(),
            first_seen_at: OffsetDateTime::UNIX_EPOCH,
            last_seen_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    async fn ledger_knowing(viewers: Vec<Viewer>) -> FirstChatLedger {
        let mut repo = MockViewerRepo::new();
        repo.expect_list().return_once(move || Ok(viewers));
        FirstChatLedger::load(&repo).await.unwrap()
    }

    fn line(source: EventSource, viewer_id: &str, claimed_first: bool) -> Event {
        let mut payload = serde_json::json!({ "message": "hi" });
        ChatViewer {
            first_message: claimed_first,
            ..ChatViewer::new(viewer_id, "viewer")
        }
        .attach(&mut payload);
        Event::new(source, "chat.line", payload)
    }

    fn stamped(ledger: &FirstChatLedger, mut event: Event) -> Option<bool> {
        ledger.stamp(&mut event);
        ChatViewer::read(&event.payload).map(|viewer| viewer.first_message)
    }

    fn replayed(mut event: Event) -> Event {
        event.replay = true;
        event
    }

    mod stamp {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn marks_only_first_message_of_unseen_viewer() {
            let ledger = ledger_knowing(vec![]).await;
            let flags: Vec<Option<bool>> = (0..3)
                .map(|_| stamped(&ledger, line(EventSource::Twitch, "42", false)))
                .collect();

            assert_eq!(flags, [Some(true), Some(false), Some(false)]);
        }

        #[tokio::test]
        async fn never_marks_known_viewer_first_when_line_claims_it() {
            let ledger = ledger_knowing(vec![known(PlatformId::Kick, "42")]).await;

            assert_eq!(
                stamped(&ledger, line(EventSource::Kick, "42", true)),
                Some(false)
            );
        }

        #[rstest]
        #[case::youtube(EventSource::YouTube)]
        #[case::kick(EventSource::Kick)]
        #[tokio::test]
        async fn treats_same_id_on_other_platform_as_new_viewer(#[case] source: EventSource) {
            let ledger = ledger_knowing(vec![known(PlatformId::Twitch, "42")]).await;

            assert_eq!(stamped(&ledger, line(source, "42", false)), Some(true));
        }

        #[rstest]
        #[case::legacy_user_block(serde_json::json!({ "user": { "id": "42", "login": "viewer" } }))]
        #[case::empty_viewer_id(serde_json::json!({ ChatViewer::KEY: { "id": "", "name": "viewer" } }))]
        #[tokio::test]
        async fn leaves_event_unchanged_without_viewer_identity(
            #[case] payload: serde_json::Value,
        ) {
            let ledger = ledger_knowing(vec![]).await;
            let mut event = Event::new(EventSource::Twitch, "chat.line", payload.clone());

            ledger.stamp(&mut event);

            assert_eq!(event.payload, payload);
        }
    }

    mod replayed_line {
        use super::*;

        #[tokio::test]
        async fn keeps_recorded_flag() {
            let ledger = ledger_knowing(vec![]).await;

            assert_eq!(
                stamped(&ledger, replayed(line(EventSource::Twitch, "42", false))),
                Some(false)
            );
        }

        #[tokio::test]
        async fn does_not_consume_first_message() {
            let ledger = ledger_knowing(vec![]).await;
            stamped(&ledger, replayed(line(EventSource::Twitch, "42", false)));

            assert_eq!(
                stamped(&ledger, line(EventSource::Twitch, "42", false)),
                Some(true)
            );
        }
    }

    mod viewerless_source {
        use super::*;

        #[tokio::test]
        async fn line_is_left_unchanged() {
            let ledger = ledger_knowing(vec![]).await;

            assert_eq!(
                stamped(&ledger, line(EventSource::Core, "42", false)),
                Some(false)
            );
        }

        #[tokio::test]
        async fn does_not_consume_first_message() {
            let ledger = ledger_knowing(vec![]).await;
            stamped(&ledger, line(EventSource::Core, "42", false));

            assert_eq!(
                stamped(&ledger, line(EventSource::Twitch, "42", false)),
                Some(true)
            );
        }
    }

    #[tokio::test]
    async fn load_fails_when_viewer_history_unreadable() {
        let mut repo = MockViewerRepo::new();
        repo.expect_list().return_once(|| {
            Err(StorageError::Connection {
                reason: "closed".to_owned(),
            })
        });

        assert!(matches!(
            FirstChatLedger::load(&repo).await,
            Err(StorageError::Connection { .. })
        ));
    }
}
