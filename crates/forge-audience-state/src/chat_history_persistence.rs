use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use forge_events::Event;
use forge_storage::{
    ChatAuthorKey, ChatHistoryRepo, ChatModerationTarget, DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT,
    SettingsRepo, UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT, chat_history_per_viewer_limit,
    clamp_chat_history_per_viewer_limit,
};
use forge_types::{ChatModerationAction, PlatformId, UnifiedChatRow, UserRemoval};
use time::OffsetDateTime;
use tokio::sync::watch;

use crate::chat_stream::{ChatRecord, ChatRecordMapper};
use forge_bus::EventBus;
use forge_bus::{BATCH_WRITE_TIMEOUT, BatchSink, MappedEvents, run_batched};
use forge_bus::{ConsumerLossCounters, DeliveryTier};

pub const CHAT_HISTORY: &str = "chat_history";

const PERSIST_OP_TIMEOUT: Duration = Duration::from_secs(5);
const MODERATION_MEMORY: usize = 256;
const MODERATION_LOOKBACK: time::Duration = time::Duration::minutes(2);

#[derive(Clone)]
pub struct ChatHistoryRetentionHandle {
    per_viewer: Arc<watch::Sender<Option<usize>>>,
}

impl ChatHistoryRetentionHandle {
    pub fn set_per_viewer_limit(&self, limit: u32) {
        self.per_viewer
            .send_replace(Some(clamp_chat_history_per_viewer_limit(limit) as usize));
    }

    async fn adopt_stored_limit(&self, settings: &dyn SettingsRepo) {
        let stored = stored_per_viewer_limit(settings).await;
        self.per_viewer.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(stored);
            true
        });
    }
}

pub fn spawn_chat_history_persistence(
    bus: Arc<EventBus>,
    repo: Arc<dyn ChatHistoryRepo>,
    settings: Arc<dyn SettingsRepo>,
) -> ChatHistoryRetentionHandle {
    let (per_viewer, per_viewer_limit) = watch::channel(None);
    let handle = ChatHistoryRetentionHandle {
        per_viewer: Arc::new(per_viewer),
    };
    let mut mapper = ChatRecordMapper::default();
    let intake = MappedEvents::new(
        bus.subscribe_critical(CHAT_HISTORY),
        move |event: &Event| (!event.replay).then(|| mapper.map(event)).flatten(),
    );
    let sink = ChatHistorySink {
        repo,
        per_viewer_limit,
        loss: bus.loss_counters(CHAT_HISTORY, DeliveryTier::Critical),
        pending: Vec::new(),
        recent_moderation: VecDeque::new(),
    };
    let policy = bus.batch_policy();
    let ticket = bus.flush_ticket();
    let loader = handle.clone();
    tokio::spawn(async move {
        loader.adopt_stored_limit(settings.as_ref()).await;
        run_batched(intake, sink, policy, ticket).await;
    });
    handle
}

struct RecentModeration {
    source: PlatformId,
    action: ChatModerationAction,
    at: OffsetDateTime,
}

impl RecentModeration {
    fn mark(&self, row: &mut UnifiedChatRow) {
        match &self.action {
            ChatModerationAction::DeleteMessage { message_id } => {
                if row.source == self.source && *message_id == row.id {
                    row.moderation.deleted = true;
                }
            }
            ChatModerationAction::RemoveUser { removal, .. } => {
                if self.covers(row)
                    && self
                        .action
                        .removes_author(row.author_id.as_deref(), &row.author)
                {
                    row.moderation.deleted = true;
                    match removal {
                        UserRemoval::Ban => row.moderation.banned = true,
                        UserRemoval::Timeout => row.moderation.timed_out = true,
                    }
                }
            }
            ChatModerationAction::ClearChat => {
                if self.covers(row) {
                    row.moderation.deleted = true;
                }
            }
        }
    }

    fn covers(&self, row: &UnifiedChatRow) -> bool {
        row.source == self.source && row.received_at <= self.at
    }
}

struct ChatHistorySink {
    repo: Arc<dyn ChatHistoryRepo>,
    per_viewer_limit: watch::Receiver<Option<usize>>,
    loss: Arc<ConsumerLossCounters>,
    pending: Vec<UnifiedChatRow>,
    recent_moderation: VecDeque<RecentModeration>,
}

impl BatchSink for ChatHistorySink {
    type Item = ChatRecord;

    async fn flush(&mut self, batch: &mut Vec<ChatRecord>) {
        batch.reverse();
        while let Some(record) = batch.pop() {
            match record {
                ChatRecord::Row(mut row) => {
                    for moderation in &self.recent_moderation {
                        moderation.mark(&mut row);
                    }
                    self.pending.push(row);
                }
                ChatRecord::Moderation { source, action, at } => {
                    self.write_pending().await;
                    apply_moderation(self.repo.as_ref(), source, &action).await;
                    self.remember(RecentModeration { source, action, at });
                }
            }
        }
        self.write_pending().await;
    }

    fn abandon(&mut self, rows: u64) -> u64 {
        let rows = rows + self.pending.len() as u64;
        self.pending.clear();
        self.loss.unwritten(rows);
        rows
    }
}

impl ChatHistorySink {
    async fn write_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let rows = self.pending.len() as u64;
        match tokio::time::timeout(BATCH_WRITE_TIMEOUT, self.repo.append_batch(&self.pending)).await
        {
            Ok(Ok(())) => self.retain_written_authors().await,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, rows, "chat history batch append failed");
                self.loss.unwritten(rows);
            }
            Err(_) => {
                tracing::warn!(rows, "chat history batch append timed out");
                self.loss.unwritten(rows);
            }
        }
        self.pending.clear();
    }

    async fn retain_written_authors(&self) {
        let per_viewer = (*self.per_viewer_limit.borrow())
            .unwrap_or(DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT as usize);
        let authors: Vec<ChatAuthorKey> =
            if per_viewer == UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT as usize {
                Vec::new()
            } else {
                self.pending
                    .iter()
                    .filter_map(|row| {
                        row.author_id.as_ref().map(|author_id| ChatAuthorKey {
                            source: row.source,
                            author_id: author_id.clone(),
                        })
                    })
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect()
            };
        match tokio::time::timeout(
            PERSIST_OP_TIMEOUT,
            self.repo.apply_retention(&authors, per_viewer),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "chat history retention failed"),
            Err(_) => tracing::warn!("chat history retention timed out"),
        }
    }

    fn remember(&mut self, moderation: RecentModeration) {
        let horizon = OffsetDateTime::now_utc() - MODERATION_LOOKBACK;
        self.recent_moderation.retain(|kept| kept.at >= horizon);
        if self.recent_moderation.len() >= MODERATION_MEMORY {
            self.recent_moderation.pop_front();
        }
        self.recent_moderation.push_back(moderation);
    }
}

async fn apply_moderation(
    repo: &dyn ChatHistoryRepo,
    source: PlatformId,
    action: &ChatModerationAction,
) {
    let outcome = match action {
        ChatModerationAction::DeleteMessage { message_id } => {
            tokio::time::timeout(
                PERSIST_OP_TIMEOUT,
                repo.mark_message_deleted(source, message_id),
            )
            .await
        }
        ChatModerationAction::RemoveUser {
            user_id,
            user_name,
            removal,
        } => {
            let target = ChatModerationTarget {
                source,
                author_id: user_id.clone(),
                author_name: user_name.clone(),
            };
            tokio::time::timeout(
                PERSIST_OP_TIMEOUT,
                repo.mark_user_messages_moderated(&target, *removal),
            )
            .await
        }
        ChatModerationAction::ClearChat => {
            tokio::time::timeout(PERSIST_OP_TIMEOUT, repo.clear_platform(source)).await
        }
    };
    match outcome {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => tracing::warn!(error = %e, "chat moderation persistence failed"),
        Err(_) => tracing::warn!("chat moderation persistence timed out"),
    }
}

async fn stored_per_viewer_limit(settings: &dyn SettingsRepo) -> usize {
    match tokio::time::timeout(PERSIST_OP_TIMEOUT, chat_history_per_viewer_limit(settings)).await {
        Ok(Ok(limit)) => limit as usize,
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "reading chat history per-viewer limit failed; using the default");
            DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT as usize
        }
        Err(_) => {
            tracing::warn!("reading chat history per-viewer limit timed out; using the default");
            DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT as usize
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::MockChatHistoryRepo;
    use forge_storage::test_support::{ChatHistoryScript, ScriptedChatHistoryRepo};
    use forge_storage::{DataProvider, StorageError};
    use forge_types::{ModerationMarks, UnifiedChatRow};

    use super::*;
    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_bus::NullEventLogRepo;

    const MINUTE: time::Duration = time::Duration::minutes(1);

    struct Rig {
        backend: Sandboxed<forge_storage_sqlite::SqliteBackend>,
        sink: ChatHistorySink,
    }

    async fn rig() -> Rig {
        let backend = sandboxed_backend().await;
        let sink = sink_over(
            backend.chat_history_repo(),
            &EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
        );
        Rig { backend, sink }
    }

    fn sink_over(repo: Arc<dyn ChatHistoryRepo>, bus: &EventBus) -> ChatHistorySink {
        ChatHistorySink {
            repo,
            per_viewer_limit: watch::channel(None).1,
            loss: bus.loss_counters(CHAT_HISTORY, DeliveryTier::Critical),
            pending: Vec::new(),
            recent_moderation: VecDeque::new(),
        }
    }

    fn row(id: &str, source: PlatformId, author: &str, received_at: OffsetDateTime) -> ChatRecord {
        ChatRecord::Row(UnifiedChatRow {
            id: id.to_string(),
            event_id: forge_types::EventId::new(),
            source,
            received_at,
            author: author.to_string(),
            author_id: None,
            author_color: None,
            body_segments: vec![],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
        })
    }

    fn mark(source: PlatformId, action: ChatModerationAction, at: OffsetDateTime) -> ChatRecord {
        ChatRecord::Moderation { source, action, at }
    }

    fn delete(id: &str) -> ChatModerationAction {
        ChatModerationAction::DeleteMessage {
            message_id: id.to_string(),
        }
    }

    async fn flush(sink: &mut ChatHistorySink, records: Vec<ChatRecord>) {
        let mut batch = records;
        sink.flush(&mut batch).await;
    }

    async fn marks_of(rig: &Rig, id: &str) -> ModerationMarks {
        rig.backend
            .chat_history_repo()
            .list_recent(1_000)
            .await
            .unwrap()
            .into_iter()
            .find(|stored| stored.id == id)
            .map(|stored| stored.moderation)
            .unwrap_or_else(|| panic!("row {id} was not stored"))
    }

    fn deleted_only() -> ModerationMarks {
        ModerationMarks {
            deleted: true,
            ..ModerationMarks::default()
        }
    }

    struct MarkCase {
        row_source: PlatformId,
        row_author: &'static str,
        row_author_id: Option<&'static str>,
        source: PlatformId,
        action: ChatModerationAction,
        expected: ModerationMarks,
    }

    fn remove(
        user_id: Option<&str>,
        user_name: &str,
        removal: UserRemoval,
    ) -> ChatModerationAction {
        ChatModerationAction::RemoveUser {
            user_id: user_id.map(str::to_string),
            user_name: user_name.to_string(),
            removal,
        }
    }

    fn banned() -> ModerationMarks {
        ModerationMarks {
            deleted: true,
            timed_out: false,
            banned: true,
        }
    }

    fn timed_out() -> ModerationMarks {
        ModerationMarks {
            deleted: true,
            timed_out: true,
            banned: false,
        }
    }

    fn on_twitch(
        row_author: &'static str,
        row_author_id: Option<&'static str>,
        action: ChatModerationAction,
        expected: ModerationMarks,
    ) -> MarkCase {
        MarkCase {
            row_source: PlatformId::Twitch,
            row_author,
            row_author_id,
            source: PlatformId::Twitch,
            action,
            expected,
        }
    }

    fn case_row(case: &MarkCase, received_at: OffsetDateTime) -> ChatRecord {
        let ChatRecord::Row(mut written) = row("m1", case.row_source, case.row_author, received_at)
        else {
            unreachable!("row always builds a chat row");
        };
        written.author_id = case.row_author_id.map(str::to_string);
        ChatRecord::Row(written)
    }

    mod mark {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn lands_on_row_from_same_batch() {
            let mut rig = rig().await;
            let now = OffsetDateTime::now_utc();

            flush(
                &mut rig.sink,
                vec![
                    row("m1", PlatformId::Twitch, "bob", now),
                    mark(PlatformId::Twitch, delete("m1"), now),
                ],
            )
            .await;

            assert_eq!(marks_of(&rig, "m1").await, deleted_only());
        }

        #[tokio::test]
        async fn late_row_is_stored_deleted() {
            let mut rig = rig().await;
            let now = OffsetDateTime::now_utc();
            flush(
                &mut rig.sink,
                vec![mark(PlatformId::Twitch, delete("m1"), now)],
            )
            .await;

            flush(
                &mut rig.sink,
                vec![row("m1", PlatformId::Twitch, "bob", now)],
            )
            .await;

            assert_eq!(marks_of(&rig, "m1").await, deleted_only());
        }

        #[rstest]
        #[case::id_match_renamed_author(on_twitch(
            "NewName",
            Some("u1"),
            remove(Some("u1"), "OldName", UserRemoval::Ban),
            banned()
        ))]
        #[case::id_mismatch_same_name(on_twitch(
            "bob",
            Some("u2"),
            remove(Some("u1"), "bob", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::row_without_id_name_fallback(on_twitch(
            "Bob",
            None,
            remove(Some("u1"), "bob", UserRemoval::Timeout),
            timed_out()
        ))]
        #[case::event_without_id_name_fallback(on_twitch(
            "BOB",
            Some("u1"),
            remove(None, "bob", UserRemoval::Timeout),
            timed_out()
        ))]
        #[case::name_fallback_different_name(on_twitch(
            "alice",
            None,
            remove(None, "bob", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::name_fallback_ascii_case_only(on_twitch(
            "Стрімер",
            None,
            remove(None, "стрімер", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::id_match_other_platform(MarkCase { row_source: PlatformId::Kick, ..on_twitch("bob", Some("u1"), remove(Some("u1"), "bob", UserRemoval::Ban), ModerationMarks::default()) })]
        #[case::delete_same_id_other_platform(MarkCase { source: PlatformId::YouTube, ..on_twitch("bob", None, delete("m1"), ModerationMarks::default()) })]
        #[tokio::test]
        async fn matches_stored_row_author(#[case] case: MarkCase) {
            let mut rig = rig().await;
            let at = OffsetDateTime::now_utc();
            flush(&mut rig.sink, vec![case_row(&case, at - MINUTE)]).await;

            flush(&mut rig.sink, vec![mark(case.source, case.action, at)]).await;

            assert_eq!(marks_of(&rig, "m1").await, case.expected);
        }

        #[rstest]
        #[case::id_match_renamed_author(on_twitch(
            "NewName",
            Some("u1"),
            remove(Some("u1"), "OldName", UserRemoval::Ban),
            banned()
        ))]
        #[case::id_mismatch_same_name(on_twitch(
            "bob",
            Some("u2"),
            remove(Some("u1"), "bob", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::row_without_id_name_fallback(on_twitch(
            "Bob",
            None,
            remove(Some("u1"), "bob", UserRemoval::Timeout),
            timed_out()
        ))]
        #[case::event_without_id_name_fallback(on_twitch(
            "BOB",
            Some("u1"),
            remove(None, "bob", UserRemoval::Timeout),
            timed_out()
        ))]
        #[case::name_fallback_different_name(on_twitch(
            "alice",
            None,
            remove(None, "bob", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::name_fallback_ascii_case_only(on_twitch(
            "Стрімер",
            None,
            remove(None, "стрімер", UserRemoval::Ban),
            ModerationMarks::default()
        ))]
        #[case::id_match_other_platform(MarkCase { row_source: PlatformId::Kick, ..on_twitch("bob", Some("u1"), remove(Some("u1"), "bob", UserRemoval::Ban), ModerationMarks::default()) })]
        #[case::delete_same_id_other_platform(MarkCase { source: PlatformId::YouTube, ..on_twitch("bob", None, delete("m1"), ModerationMarks::default()) })]
        #[tokio::test]
        async fn matches_late_row_author(#[case] case: MarkCase) {
            let mut rig = rig().await;
            let at = OffsetDateTime::now_utc();
            flush(
                &mut rig.sink,
                vec![mark(case.source, case.action.clone(), at)],
            )
            .await;

            flush(&mut rig.sink, vec![case_row(&case, at - MINUTE)]).await;

            assert_eq!(marks_of(&rig, "m1").await, case.expected);
        }

        #[tokio::test]
        async fn oldest_is_forgotten_past_memory() {
            let mut rig = rig().await;
            let now = OffsetDateTime::now_utc();
            let marks = (0..=MODERATION_MEMORY)
                .map(|i| mark(PlatformId::Twitch, delete(&format!("d{i}")), now))
                .collect();
            flush(&mut rig.sink, marks).await;

            flush(
                &mut rig.sink,
                vec![
                    row("d0", PlatformId::Twitch, "bob", now),
                    row("d1", PlatformId::Twitch, "bob", now),
                ],
            )
            .await;

            assert_eq!(
                [marks_of(&rig, "d0").await, marks_of(&rig, "d1").await],
                [ModerationMarks::default(), deleted_only()]
            );
        }
    }

    mod user_removal {
        use rstest::rstest;

        use super::*;

        async fn late_row_after_removal(
            removal: UserRemoval,
            id: &str,
            source: PlatformId,
            author: &str,
            offset: time::Duration,
        ) -> ModerationMarks {
            let mut rig = rig().await;
            let at = OffsetDateTime::now_utc();
            flush(
                &mut rig.sink,
                vec![mark(PlatformId::Twitch, remove(None, "bob", removal), at)],
            )
            .await;

            flush(&mut rig.sink, vec![row(id, source, author, at + offset)]).await;

            marks_of(&rig, id).await
        }

        #[rstest]
        #[case::timeout(UserRemoval::Timeout, timed_out())]
        #[case::ban(UserRemoval::Ban, banned())]
        #[tokio::test]
        async fn marks_late_rows_received_before_it(
            #[case] removal: UserRemoval,
            #[case] expected: ModerationMarks,
        ) {
            assert_eq!(
                late_row_after_removal(removal, "before", PlatformId::Twitch, "bob", -MINUTE).await,
                expected
            );
        }

        #[rstest]
        #[case::received_after("after", PlatformId::Twitch, "bob", MINUTE)]
        #[case::other_user("other-user", PlatformId::Twitch, "alice", -MINUTE)]
        #[case::other_source("other-source", PlatformId::Kick, "bob", -MINUTE)]
        #[tokio::test]
        async fn leaves_unrelated_late_rows(
            #[values(UserRemoval::Timeout, UserRemoval::Ban)] removal: UserRemoval,
            #[case] id: &str,
            #[case] source: PlatformId,
            #[case] author: &str,
            #[case] offset: time::Duration,
        ) {
            assert_eq!(
                late_row_after_removal(removal, id, source, author, offset).await,
                ModerationMarks::default()
            );
        }
    }

    mod chat_clear {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::before_on_source(PlatformId::YouTube, -MINUTE, deleted_only())]
        #[case::after_on_source(PlatformId::YouTube, MINUTE, ModerationMarks::default())]
        #[case::other_source(PlatformId::Twitch, -MINUTE, ModerationMarks::default())]
        #[tokio::test]
        async fn marks_late_row(
            #[case] source: PlatformId,
            #[case] offset: time::Duration,
            #[case] expected: ModerationMarks,
        ) {
            let mut rig = rig().await;
            let at = OffsetDateTime::now_utc();
            flush(
                &mut rig.sink,
                vec![mark(
                    PlatformId::YouTube,
                    ChatModerationAction::ClearChat,
                    at,
                )],
            )
            .await;

            flush(&mut rig.sink, vec![row("late", source, "bob", at + offset)]).await;

            assert_eq!(marks_of(&rig, "late").await, expected);
        }
    }

    #[tokio::test]
    async fn failed_batch_counts_rows_unwritten() {
        let mut repo = MockChatHistoryRepo::new();
        repo.expect_append_batch().returning(|_| {
            Err(StorageError::Connection {
                reason: "disk full".to_string(),
            })
        });
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let mut sink = sink_over(Arc::new(repo), &bus);
        let now = OffsetDateTime::now_utc();

        flush(
            &mut sink,
            (0..3)
                .map(|i| row(&format!("m{i}"), PlatformId::Twitch, "bob", now))
                .collect(),
        )
        .await;

        let unwritten = bus
            .watch_loss()
            .current()
            .into_iter()
            .find(|entry| entry.consumer == CHAT_HISTORY)
            .map(|entry| entry.loss.unwritten);
        assert_eq!(unwritten, Some(3));
    }

    fn by(id: &str, source: PlatformId, viewer: Option<&str>) -> ChatRecord {
        let ChatRecord::Row(mut written) = row(id, source, "name", OffsetDateTime::now_utc())
        else {
            unreachable!("row always builds a chat row");
        };
        written.author_id = viewer.map(str::to_string);
        ChatRecord::Row(written)
    }

    fn key(source: PlatformId, viewer: &str) -> ChatAuthorKey {
        ChatAuthorKey {
            source,
            author_id: viewer.to_string(),
        }
    }

    async fn retained_authors(batch: Vec<ChatRecord>) -> Vec<ChatAuthorKey> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut repo = MockChatHistoryRepo::new();
        repo.expect_append_batch().returning(|_| Ok(()));
        repo.expect_apply_retention()
            .times(1)
            .returning(move |authors, _| {
                tx.send(authors.to_vec()).unwrap();
                Ok(0)
            });
        let mut sink = sink_over(
            Arc::new(repo),
            &EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
        );

        flush(&mut sink, batch).await;

        rx.try_recv().unwrap()
    }

    async fn retained_by_limits(limits: &[u32]) -> Vec<(Vec<ChatAuthorKey>, usize)> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut repo = MockChatHistoryRepo::new();
        repo.expect_append_batch().returning(|_| Ok(()));
        repo.expect_apply_retention()
            .returning(move |authors, per_viewer| {
                tx.send((authors.to_vec(), per_viewer)).unwrap();
                Ok(0)
            });
        let (per_viewer, per_viewer_limit) = watch::channel(None);
        let handle = ChatHistoryRetentionHandle {
            per_viewer: Arc::new(per_viewer),
        };
        let mut sink = ChatHistorySink {
            per_viewer_limit,
            ..sink_over(
                Arc::new(repo),
                &EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                ),
            )
        };

        let mut retained = Vec::new();
        for limit in limits {
            handle.set_per_viewer_limit(*limit);
            flush(&mut sink, vec![by("m", PlatformId::Twitch, Some("u1"))]).await;
            retained.push(rx.try_recv().unwrap());
        }
        retained
    }

    #[derive(Debug, Clone, Copy)]
    enum Outcome {
        Succeeds,
        Fails,
        Stalls,
    }

    async fn settle(outcome: Outcome) -> Result<(), StorageError> {
        match outcome {
            Outcome::Succeeds => Ok(()),
            Outcome::Fails => Err(StorageError::Connection {
                reason: "disk full".to_string(),
            }),
            Outcome::Stalls => std::future::pending().await,
        }
    }

    struct ScriptedRepo {
        append: Outcome,
        first_retention: Outcome,
        appended: std::sync::Mutex<Vec<Vec<String>>>,
        retentions: std::sync::atomic::AtomicUsize,
    }

    impl ScriptedRepo {
        fn new(append: Outcome, first_retention: Outcome) -> Arc<Self> {
            Arc::new(Self {
                append,
                first_retention,
                appended: std::sync::Mutex::new(Vec::new()),
                retentions: std::sync::atomic::AtomicUsize::new(0),
            })
        }

        fn retention_runs(&self) -> usize {
            self.retentions.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl ChatHistoryScript for ScriptedRepo {
        async fn append_rows(&self, rows: &[UnifiedChatRow]) -> Result<(), StorageError> {
            self.appended
                .lock()
                .unwrap()
                .push(rows.iter().map(|row| row.id.clone()).collect());
            settle(self.append).await
        }

        async fn retain(&self) -> Result<u64, StorageError> {
            let nth = self
                .retentions
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let outcome = if nth == 0 {
                self.first_retention
            } else {
                Outcome::Succeeds
            };
            settle(outcome).await.map(|()| 0)
        }
    }

    fn unwritten(bus: &EventBus) -> Option<u64> {
        bus.watch_loss()
            .current()
            .into_iter()
            .find(|entry| entry.consumer == CHAT_HISTORY)
            .map(|entry| entry.loss.unwritten)
    }

    struct StuckAppends {
        appending: Arc<tokio::sync::Notify>,
    }

    #[async_trait::async_trait]
    impl ChatHistoryScript for StuckAppends {
        async fn append_rows(&self, _: &[UnifiedChatRow]) -> Result<(), StorageError> {
            self.appending.notify_one();
            std::future::pending().await
        }
    }

    mod retention {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn covers_each_distinct_viewer_once() {
            let authors = retained_authors(vec![
                by("a", PlatformId::Twitch, Some("u1")),
                by("b", PlatformId::Twitch, Some("u1")),
                by("c", PlatformId::Kick, Some("u1")),
                by("d", PlatformId::YouTube, Some("u2")),
                by("e", PlatformId::Twitch, None),
            ])
            .await;

            assert_eq!(
                (authors.len(), authors.into_iter().collect::<HashSet<_>>()),
                (
                    3,
                    HashSet::from([
                        key(PlatformId::Twitch, "u1"),
                        key(PlatformId::Kick, "u1"),
                        key(PlatformId::YouTube, "u2"),
                    ])
                )
            );
        }

        #[tokio::test]
        async fn runs_for_batch_without_viewer_ids() {
            let authors = retained_authors(vec![
                by("a", PlatformId::Twitch, None),
                by("b", PlatformId::Kick, None),
            ])
            .await;

            assert!(authors.is_empty(), "{} viewer keys", authors.len());
        }

        #[tokio::test]
        async fn unlimited_limit_retains_no_viewer_keys() {
            let retained = retained_by_limits(&[UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT]).await;

            assert_eq!(retained, vec![(Vec::new(), 0)]);
        }

        #[tokio::test]
        async fn numeric_limit_after_unlimited_retains_viewer_keys() {
            let retained = retained_by_limits(&[UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT, 25]).await;

            assert_eq!(
                retained.last(),
                Some(&(vec![key(PlatformId::Twitch, "u1")], 25))
            );
        }

        #[rstest]
        #[case::failed(Outcome::Fails)]
        #[case::stalled(Outcome::Stalls)]
        #[tokio::test(start_paused = true)]
        async fn is_skipped_after_unfinished_append(#[case] append: Outcome) {
            let repo = ScriptedRepo::new(append, Outcome::Succeeds);
            let mut sink = sink_over(
                Arc::new(ScriptedChatHistoryRepo(repo.clone())),
                &EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                ),
            );

            flush(&mut sink, vec![by("m", PlatformId::Twitch, Some("u1"))]).await;

            assert_eq!(repo.retention_runs(), 0);
        }

        #[rstest]
        #[case::failed(Outcome::Fails)]
        #[case::stalled(Outcome::Stalls)]
        #[tokio::test(start_paused = true)]
        async fn failure_does_not_block_next_batch(#[case] retention: Outcome) {
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let repo = ScriptedRepo::new(Outcome::Succeeds, retention);
            let mut sink = sink_over(Arc::new(ScriptedChatHistoryRepo(repo.clone())), &bus);

            flush(&mut sink, vec![by("first", PlatformId::Twitch, Some("u1"))]).await;
            flush(
                &mut sink,
                vec![by("second", PlatformId::Twitch, Some("u1"))],
            )
            .await;

            assert_eq!(
                (
                    repo.appended.lock().unwrap().clone(),
                    repo.retention_runs(),
                    unwritten(&bus).unwrap_or(0),
                ),
                (
                    vec![vec!["first".to_string()], vec!["second".to_string()]],
                    2,
                    0,
                )
            );
        }
    }

    #[tokio::test]
    async fn abandon_counts_rows_after_mark_while_committing() {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let appending = Arc::new(tokio::sync::Notify::new());
        let sink = sink_over(
            Arc::new(ScriptedChatHistoryRepo(Arc::new(StuckAppends {
                appending: Arc::clone(&appending),
            }))),
            &bus,
        );
        let now = OffsetDateTime::now_utc();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        for record in [
            row("before", PlatformId::Twitch, "bob", now),
            mark(PlatformId::Twitch, delete("elsewhere"), now),
            row("after", PlatformId::Twitch, "bob", now),
        ] {
            tx.send(record).await.unwrap();
        }
        tokio::spawn(run_batched(
            rx,
            sink,
            bus.batch_policy(),
            bus.flush_ticket(),
        ));
        appending.notified().await;

        bus.shutdown();
        let given_up = tokio::time::timeout(Duration::from_secs(30), bus.abandon_flush())
            .await
            .unwrap();

        assert!(given_up >= 2, "{given_up} rows counted");
    }
}
