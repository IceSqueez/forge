#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use forge_audience_state::spawn_chat_history_persistence;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_events::{Event, EventSource};
use forge_storage::MockChatHistoryRepo;
use forge_storage::settings::core_settings::CHAT_HISTORY_PER_VIEWER_LIMIT;
use forge_storage::test_support::MemorySettings;
use forge_storage::test_support::{ChatHistoryScript, ScriptedChatHistoryRepo};
use forge_storage::{
    ChatHistoryRepo, ChatModerationTarget, DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT,
    MAX_CHAT_HISTORY_PER_VIEWER_LIMIT, SettingsRepo, StorageError,
};
use forge_types::{
    AuthorAccount, ChatModerationAction, ChatModerationPayload, ChatPayload, ModerationMarks,
    PlatformId, UserRemoval,
};
use rstest::rstest;
use tokio::sync::mpsc;
use tokio::time::{Duration, timeout};

const RECV_TIMEOUT: Duration = Duration::from_secs(30);

fn bus() -> Arc<EventBus> {
    EventBus::new(
        Arc::new(NullEventLogRepo),
        forge_bus::EventBusConfig::default(),
    )
}

fn chat_event(msg_id: &str) -> Event {
    let payload = ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: msg_id.to_string(),
        author: "user".to_string(),
        author_color: None,
        segments: vec![],
        badges: vec![],
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    };
    Event::new(
        EventSource::Twitch,
        "chat.message",
        serde_json::json!({ (ChatPayload::KEY): serde_json::to_value(&payload).unwrap() }),
    )
}

fn mod_event(source: EventSource, action: ChatModerationAction) -> Event {
    let payload = ChatModerationPayload { action };
    Event::new(
        source,
        "chat.moderation",
        serde_json::json!({ (ChatModerationPayload::KEY): serde_json::to_value(&payload).unwrap() }),
    )
}

fn no_settings() -> Arc<dyn SettingsRepo> {
    Arc::new(MemorySettings::new())
}

#[tokio::test]
async fn failed_batch_does_not_block_next_batch() {
    let bus = bus();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<String>>();
    let calls = Arc::new(AtomicUsize::new(0));

    let mut repo = MockChatHistoryRepo::new();
    repo.expect_append_batch().times(2).returning(move |rows| {
        let nth = calls.fetch_add(1, Ordering::SeqCst);
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = tx.send(rows.iter().map(|row| row.id.clone()).collect());
        if nth == 0 {
            Err(StorageError::NotFound {
                key: "boom".to_string(),
            })
        } else {
            Ok(())
        }
    });
    repo.expect_apply_retention().returning(|_, _| Ok(0));

    spawn_chat_history_persistence(Arc::clone(&bus), Arc::new(repo), no_settings());

    bus.publish(chat_event("first"));
    let first = timeout(RECV_TIMEOUT, rx.recv()).await.unwrap().unwrap();
    bus.publish(chat_event("second"));
    let second = timeout(RECV_TIMEOUT, rx.recv()).await.unwrap().unwrap();

    assert_eq!(
        (first, second),
        (vec!["first".to_string()], vec!["second".to_string()])
    );
}

fn retention_limits() -> (Arc<dyn ChatHistoryRepo>, mpsc::UnboundedReceiver<usize>) {
    let (tx, rx) = mpsc::unbounded_channel::<usize>();
    let mut repo = MockChatHistoryRepo::new();
    repo.expect_append_batch().returning(|_| Ok(()));
    repo.expect_apply_retention()
        .returning(move |_, per_viewer| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = tx.send(per_viewer);
            Ok(0)
        });
    (Arc::new(repo), rx)
}

mod retention {
    use super::*;

    #[tokio::test]
    async fn uses_stored_per_viewer_limit() {
        let bus = bus();
        let (prune_tx, mut prune_rx) = mpsc::unbounded_channel::<usize>();

        let mut repo = MockChatHistoryRepo::new();
        repo.expect_append_batch().returning(|_| Ok(()));
        repo.expect_apply_retention()
            .times(1..)
            .returning(move |_, per_viewer| {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = prune_tx.send(per_viewer);
                Ok(0)
            });

        let settings = MemorySettings::new();
        settings
            .seed(&CHAT_HISTORY_PER_VIEWER_LIMIT, &1234)
            .unwrap();

        spawn_chat_history_persistence(Arc::clone(&bus), Arc::new(repo), Arc::new(settings));

        bus.publish(chat_event("msg"));

        let pruned_to = timeout(RECV_TIMEOUT, prune_rx.recv())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(pruned_to, 1234);
    }

    #[rstest]
    #[case::in_range(25, 25)]
    #[case::above_max(u32::MAX, MAX_CHAT_HISTORY_PER_VIEWER_LIMIT)]
    #[tokio::test]
    async fn uses_clamped_limit_set_on_handle(#[case] set: u32, #[case] expected: u32) {
        let bus = bus();
        let (repo, mut limits) = retention_limits();
        let handle = spawn_chat_history_persistence(Arc::clone(&bus), repo, no_settings());

        handle.set_per_viewer_limit(set);
        bus.publish(chat_event("msg"));

        let per_viewer = timeout(RECV_TIMEOUT, limits.recv()).await.unwrap().unwrap();
        assert_eq!(per_viewer, expected as usize);
    }

    #[tokio::test]
    async fn handle_limit_wins_over_in_flight_stored_read() {
        let bus = bus();
        let (repo, mut limits) = retention_limits();
        let settings = MemorySettings::new();
        settings
            .seed(&CHAT_HISTORY_PER_VIEWER_LIMIT, &1234)
            .unwrap();
        settings.hold_reads();
        let handle =
            spawn_chat_history_persistence(Arc::clone(&bus), repo, Arc::new(settings.clone()));
        timeout(RECV_TIMEOUT, settings.wait_for_read_start())
            .await
            .unwrap();

        handle.set_per_viewer_limit(7);
        settings.release_reads();
        bus.publish(chat_event("msg"));

        let per_viewer = timeout(RECV_TIMEOUT, limits.recv()).await.unwrap().unwrap();
        assert_eq!(per_viewer, 7);
    }

    #[rstest]
    #[case::fails(true)]
    #[case::stalls(false)]
    #[tokio::test(start_paused = true)]
    async fn uses_default_limit_when_start_read(#[case] released: bool) {
        let bus = bus();
        let (repo, mut limits) = retention_limits();
        let settings = MemorySettings::new();
        settings.fail_reads(true);
        if !released {
            settings.hold_reads();
        }
        spawn_chat_history_persistence(Arc::clone(&bus), repo, Arc::new(settings));

        bus.publish(chat_event("msg"));

        let per_viewer = timeout(Duration::from_secs(60), limits.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(per_viewer, DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT as usize);
    }
}

#[derive(Debug, PartialEq)]
enum Call {
    Delete(PlatformId, String),
    User(ChatModerationTarget, UserRemoval),
    Clear(PlatformId),
}

fn recording_moderation() -> (Arc<dyn ChatHistoryRepo>, mpsc::UnboundedReceiver<Call>) {
    let (tx, rx) = mpsc::unbounded_channel::<Call>();
    let mut repo = MockChatHistoryRepo::new();
    let del_tx = tx.clone();
    repo.expect_mark_message_deleted()
        .returning(move |source, id| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = del_tx.send(Call::Delete(source, id.to_string()));
            Ok(1)
        });
    let user_tx = tx.clone();
    repo.expect_mark_user_messages_moderated()
        .returning(move |target, removal| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = user_tx.send(Call::User(target.clone(), removal));
            Ok(1)
        });
    repo.expect_clear_platform().returning(move |source| {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = tx.send(Call::Clear(source));
        Ok(1)
    });
    (Arc::new(repo), rx)
}

mod moderation {
    use super::*;

    #[rstest]
    #[case::delete_message(
        EventSource::YouTube,
        ChatModerationAction::DeleteMessage {
            message_id: "abc".to_string(),
        },
        Call::Delete(PlatformId::YouTube, "abc".to_string())
    )]
    #[case::remove_user(
        EventSource::Twitch,
        ChatModerationAction::RemoveUser {
            user_id: Some("u-1".to_string()),
            user_name: "bob".to_string(),
            removal: UserRemoval::Timeout,
        },
        Call::User(
            ChatModerationTarget {
                source: PlatformId::Twitch,
                author_id: Some("u-1".to_string()),
                author_name: "bob".to_string(),
            },
            UserRemoval::Timeout,
        )
    )]
    #[case::clear_chat(
        EventSource::Kick,
        ChatModerationAction::ClearChat,
        Call::Clear(PlatformId::Kick)
    )]
    #[tokio::test]
    async fn routes_to_repo_method(
        #[case] source: EventSource,
        #[case] action: ChatModerationAction,
        #[case] expected: Call,
    ) {
        let bus = bus();
        let (repo, mut calls) = recording_moderation();
        spawn_chat_history_persistence(Arc::clone(&bus), repo, no_settings());

        bus.publish(mod_event(source, action));

        assert_eq!(
            timeout(RECV_TIMEOUT, calls.recv()).await.unwrap().unwrap(),
            expected
        );
    }
}

fn replayed(mut event: Event) -> Event {
    event.replay = true;
    event
}

type StoredRows = mpsc::UnboundedReceiver<Vec<(String, bool)>>;

fn recording_rows_and_marks() -> (
    Arc<dyn ChatHistoryRepo>,
    StoredRows,
    mpsc::UnboundedReceiver<Call>,
) {
    let (rows_tx, rows_rx) = mpsc::unbounded_channel::<Vec<(String, bool)>>();
    let (marks_tx, marks_rx) = mpsc::unbounded_channel::<Call>();
    let mut repo = MockChatHistoryRepo::new();
    repo.expect_append_batch().returning(move |rows| {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = rows_tx.send(
            rows.iter()
                .map(|row| (row.id.clone(), row.moderation.deleted))
                .collect(),
        );
        Ok(())
    });
    repo.expect_apply_retention().returning(|_, _| Ok(0));
    let delete_tx = marks_tx.clone();
    repo.expect_mark_message_deleted()
        .returning(move |source, id| {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = delete_tx.send(Call::Delete(source, id.to_string()));
            Ok(1)
        });
    repo.expect_clear_platform().returning(move |source| {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = marks_tx.send(Call::Clear(source));
        Ok(1)
    });
    (Arc::new(repo), rows_rx, marks_rx)
}

mod replay {
    use super::*;

    #[tokio::test]
    async fn chat_message_is_not_stored() {
        let bus = bus();
        let (repo, mut rows, _marks) = recording_rows_and_marks();
        spawn_chat_history_persistence(Arc::clone(&bus), repo, no_settings());

        bus.publish(replayed(chat_event("replayed")));
        bus.publish(chat_event("live"));

        let stored = timeout(RECV_TIMEOUT, rows.recv()).await.unwrap().unwrap();
        assert_eq!(stored, vec![("live".to_string(), false)]);
    }

    #[tokio::test]
    async fn moderation_marks_no_later_row() {
        let bus = bus();
        let (repo, mut rows, mut marks) = recording_rows_and_marks();
        spawn_chat_history_persistence(Arc::clone(&bus), repo, no_settings());

        bus.publish(replayed(mod_event(
            EventSource::Twitch,
            ChatModerationAction::DeleteMessage {
                message_id: "live".to_string(),
            },
        )));
        bus.publish(replayed(mod_event(
            EventSource::Twitch,
            ChatModerationAction::ClearChat,
        )));
        bus.publish(chat_event("live"));

        let stored = timeout(RECV_TIMEOUT, rows.recv()).await.unwrap().unwrap();
        assert_eq!(
            (stored, marks.try_recv().ok()),
            (vec![("live".to_string(), false)], None)
        );
    }
}

struct StuckEventLog;

#[async_trait::async_trait]
impl forge_storage::EventLogRepo for StuckEventLog {
    async fn insert_batch(&self, _events: &[std::sync::Arc<Event>]) -> Result<(), StorageError> {
        std::future::pending().await
    }

    async fn get(&self, _: forge_types::EventId) -> Result<Option<Event>, StorageError> {
        Ok(None)
    }
    async fn recent_since(
        &self,
        _: usize,
        _: Option<forge_types::EventId>,
    ) -> Result<Vec<Event>, StorageError> {
        Ok(Vec::new())
    }

    async fn events_of_kinds_since(
        &self,
        _: &[String],
        _: time::OffsetDateTime,
    ) -> Result<Vec<Event>, forge_storage::StorageError> {
        Ok(Vec::new())
    }
}

struct StuckChatHistory;

#[async_trait::async_trait]
impl ChatHistoryScript for StuckChatHistory {
    async fn append_rows(&self, _: &[forge_types::UnifiedChatRow]) -> Result<(), StorageError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn abandon_flush_counts_rows_every_stuck_writer_gave_up() {
    let bus = EventBus::new(
        Arc::new(StuckEventLog),
        forge_bus::EventBusConfig::default(),
    );
    EventBus::spawn_flush_task(Arc::clone(&bus));
    spawn_chat_history_persistence(
        Arc::clone(&bus),
        Arc::new(ScriptedChatHistoryRepo(Arc::new(StuckChatHistory))),
        no_settings(),
    );
    for id in ["a", "b", "c"] {
        bus.publish(chat_event(id));
    }

    bus.shutdown();
    let given_up = timeout(RECV_TIMEOUT, bus.abandon_flush()).await.unwrap();

    assert_eq!(given_up, 6);
}
