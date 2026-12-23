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
