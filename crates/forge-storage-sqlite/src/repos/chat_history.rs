use async_trait::async_trait;
use forge_storage::{
    AUTHORLESS_CHAT_HISTORY_RETAINED, ChatAuthorKey, ChatAuthorPage, ChatAuthorTally,
    ChatHistoryCursor, ChatHistoryRepo, ChatModerationTarget, StorageError,
};
use forge_types::{
    ChatEventDetail, ChatSegment, ModerationMarks, UnifiedChatRow, UserBadge, UserRemoval,
};
use forge_types::{EventId, PlatformId};

use crate::batch::insert_rows;
use crate::codec::epoch::{from_epoch_ms, to_epoch_ms};
use crate::codec::wire_label::{parse_label, wire_label};
use crate::error::SqliteStorageError;
use crate::pool::SqlitePools;

fn parse_id<T: serde::de::DeserializeOwned>(s: &str, label: &str) -> Result<T, SqliteStorageError> {
    parse_label(s).map_err(|e| SqliteStorageError::Decode(format!("invalid {label} '{s}': {e}")))
}

fn encode_source(source: PlatformId) -> Result<String, StorageError> {
    wire_label(&source)
}

const CHAT_HISTORY_COLUMNS: usize = 12;

fn removal_mark_path(removal: UserRemoval) -> &'static str {
    match removal {
        UserRemoval::Ban => "$.banned",
        UserRemoval::Timeout => "$.timed_out",
    }
}

struct EncodedChatRow<'a> {
    id: &'a str,
    event_id: String,
    source: String,
    received_at: i64,
    author: &'a str,
    author_id: Option<&'a str>,
    author_color: Option<String>,
    body_segments: String,
    badges: String,
    is_event: i64,
    event_detail: Option<String>,
    moderation: String,
}

impl<'a> EncodedChatRow<'a> {
    fn encode(row: &'a UnifiedChatRow) -> Result<Self, StorageError> {
        Ok(Self {
            id: &row.id,
            event_id: row.event_id.to_string(),
            source: encode_source(row.source)?,
            received_at: to_epoch_ms(row.received_at),
            author: &row.author,
            author_id: row.author_id.as_deref(),
            author_color: row
                .author_color
                .map(|c| serde_json::to_string(&c))
                .transpose()
                .map_err(StorageError::Serialization)?,
            body_segments: serde_json::to_string(&row.body_segments)
                .map_err(StorageError::Serialization)?,
            badges: serde_json::to_string(&row.badges).map_err(StorageError::Serialization)?,
            is_event: i64::from(row.is_event),
            event_detail: row
                .event_detail
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(StorageError::Serialization)?,
            moderation: serde_json::to_string(&row.moderation)
                .map_err(StorageError::Serialization)?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct ChatHistoryRow {
    id: String,
    event_id: String,
    source: String,
    received_at: i64,
    author: String,
    author_id: Option<String>,
    author_color: Option<String>,
    body_segments: String,
    badges: String,
    is_event: i64,
    event_detail: Option<String>,
    moderation: String,
}

#[derive(sqlx::FromRow)]
struct SequencedChatHistoryRow {
    seq: i64,
    #[sqlx(flatten)]
    row: ChatHistoryRow,
}

fn decode_row(row: ChatHistoryRow) -> Result<UnifiedChatRow, SqliteStorageError> {
    let event_id: EventId = parse_id(&row.event_id, "event id")?;
    let source: PlatformId = parse_id(&row.source, "chat source")?;
    let received_at = from_epoch_ms(row.received_at)?;
    let author_color: Option<[u8; 3]> = row
        .author_color
        .as_deref()
        .map(|s| {
            serde_json::from_str(s)
                .map_err(|e| SqliteStorageError::Decode(format!("invalid author_color json: {e}")))
        })
        .transpose()?;
    let body_segments: Vec<ChatSegment> = serde_json::from_str(&row.body_segments)
        .map_err(|e| SqliteStorageError::Decode(format!("invalid body_segments json: {e}")))?;
    let badges: Vec<UserBadge> = serde_json::from_str(&row.badges)
        .map_err(|e| SqliteStorageError::Decode(format!("invalid badges json: {e}")))?;
    let event_detail: Option<ChatEventDetail> = row
        .event_detail
        .as_deref()
        .map(|s| {
            serde_json::from_str(s)
                .map_err(|e| SqliteStorageError::Decode(format!("invalid event_detail json: {e}")))
        })
        .transpose()?;
    let moderation: ModerationMarks = serde_json::from_str(&row.moderation)
        .map_err(|e| SqliteStorageError::Decode(format!("invalid moderation json: {e}")))?;

    Ok(UnifiedChatRow {
        id: row.id,
        event_id,
        source,
        received_at,
        author: row.author,
        author_id: row.author_id,
        author_color,
        body_segments,
        badges,
        is_event: row.is_event != 0,
        event_detail,
        moderation,
    })
}

fn decode_rows(rows: Vec<ChatHistoryRow>) -> Result<Vec<UnifiedChatRow>, StorageError> {
    rows.into_iter()
        .map(|r| decode_row(r).map_err(StorageError::from))
        .collect()
}

async fn author_tally(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    source: &str,
    author_id: &str,
) -> Result<ChatAuthorTally, StorageError> {
    let (messages, newest_ms): (i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*), MAX(received_at)
         FROM chat_history
         WHERE source = ? AND author_id = ? AND is_event = 0",
    )
    .bind(source)
    .bind(author_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(SqliteStorageError::Sqlx)?;
    Ok(ChatAuthorTally {
        messages: u64::try_from(messages).unwrap_or(0),
        newest_at: newest_ms.map(from_epoch_ms).transpose()?,
    })
}

pub struct SqliteChatHistoryRepo {
    db: SqlitePools,
}

impl SqliteChatHistoryRepo {
    pub fn new(db: SqlitePools) -> Self {
        Self { db }
    }
}

#[async_trait]
impl ChatHistoryRepo for SqliteChatHistoryRepo {
    async fn append_batch(&self, rows: &[UnifiedChatRow]) -> Result<(), StorageError> {
        if rows.is_empty() {
            return Ok(());
        }
        let encoded = rows
            .iter()
            .map(EncodedChatRow::encode)
            .collect::<Result<Vec<_>, _>>()?;

        let mut tx = self
            .db
            .writer()
            .begin()
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        insert_rows(
            &mut tx,
            "INSERT INTO chat_history
                (id, event_id, source, received_at, author, author_id, author_color,
                 body_segments, badges, is_event, event_detail, moderation) ",
            CHAT_HISTORY_COLUMNS,
            " ON CONFLICT(id) DO NOTHING",
            &encoded,
            |values, row| {
                values
                    .push_bind(row.id)
                    .push_bind(row.event_id.as_str())
                    .push_bind(row.source.as_str())
                    .push_bind(row.received_at)
                    .push_bind(row.author)
                    .push_bind(row.author_id)
                    .push_bind(row.author_color.as_deref())
                    .push_bind(row.body_segments.as_str())
                    .push_bind(row.badges.as_str())
                    .push_bind(row.is_event)
                    .push_bind(row.event_detail.as_deref())
                    .push_bind(row.moderation.as_str());
            },
        )
        .await?;
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;
        Ok(())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<UnifiedChatRow>, StorageError> {
        let rows: Vec<ChatHistoryRow> = sqlx::query_as(
            "SELECT id, event_id, source, received_at, author, author_id, author_color,
                    body_segments, badges, is_event, event_detail, moderation
             FROM chat_history
             ORDER BY seq DESC
             LIMIT ?",
        )
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(self.db.reader())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        decode_rows(rows)
    }

    async fn author_page(
        &self,
        author: &ChatAuthorKey,
        older_than: Option<ChatHistoryCursor>,
        limit: usize,
    ) -> Result<ChatAuthorPage, StorageError> {
        let source = encode_source(author.source)?;
        let before_seq = older_than.map_or(i64::MAX, |ChatHistoryCursor(seq)| seq);
        let mut tx = self
            .db
            .reader()
            .begin()
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        let tally = author_tally(&mut tx, &source, &author.author_id).await?;
        let mut rows: Vec<SequencedChatHistoryRow> = sqlx::query_as(
            "SELECT seq, id, event_id, source, received_at, author, author_id, author_color,
                    body_segments, badges, is_event, event_detail, moderation
             FROM chat_history
             WHERE source = ? AND author_id = ? AND is_event = 0 AND seq < ?
             ORDER BY seq DESC
             LIMIT ?",
        )
        .bind(&source)
        .bind(&author.author_id)
        .bind(before_seq)
        .bind(i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX))
        .fetch_all(&mut *tx)
        .await
        .map_err(SqliteStorageError::Sqlx)?;
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;

        let has_older = rows.len() > limit;
        rows.truncate(limit);
        let older = has_older
            .then(|| rows.last().map(|row| ChatHistoryCursor(row.seq)))
            .flatten();
        Ok(ChatAuthorPage {
            tally,
            rows: decode_rows(rows.into_iter().map(|row| row.row).collect())?,
            older,
        })
    }

    async fn author_tallies(
        &self,
        authors: &[ChatAuthorKey],
    ) -> Result<Vec<ChatAuthorTally>, StorageError> {
        if authors.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self
            .db
            .reader()
            .begin()
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        let mut tallies = Vec::with_capacity(authors.len());
        for author in authors {
            let source = encode_source(author.source)?;
            tallies.push(author_tally(&mut tx, &source, &author.author_id).await?);
        }
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;
        Ok(tallies)
    }

    async fn apply_retention(
        &self,
        authors: &[ChatAuthorKey],
        per_author: usize,
    ) -> Result<u64, StorageError> {
        let encoded = authors
            .iter()
            .map(|author| Ok((encode_source(author.source)?, author.author_id.as_str())))
            .collect::<Result<Vec<_>, StorageError>>()?;

        let mut tx = self
            .db
            .writer()
            .begin()
            .await
            .map_err(SqliteStorageError::Sqlx)?;
        let mut deleted = 0;
        for (source, author_id) in &encoded {
            deleted += sqlx::query(
                "DELETE FROM chat_history
                 WHERE source = ?1 AND author_id = ?2 AND is_event = 0
                   AND seq <= (
                       SELECT seq FROM chat_history
                       WHERE source = ?1 AND author_id = ?2 AND is_event = 0
                       ORDER BY seq DESC
                       LIMIT 1 OFFSET ?3
                   )",
            )
            .bind(source)
            .bind(author_id)
            .bind(i64::try_from(per_author).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await
            .map_err(SqliteStorageError::Sqlx)?
            .rows_affected();
        }
        deleted += sqlx::query(
            "DELETE FROM chat_history
             WHERE (author_id IS NULL OR is_event = 1)
               AND seq <= (
                   SELECT seq FROM chat_history
                   WHERE (author_id IS NULL OR is_event = 1)
                   ORDER BY seq DESC
                   LIMIT 1 OFFSET ?
               )",
        )
        .bind(i64::try_from(AUTHORLESS_CHAT_HISTORY_RETAINED).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await
        .map_err(SqliteStorageError::Sqlx)?
        .rows_affected();
        tx.commit().await.map_err(SqliteStorageError::Sqlx)?;

        Ok(deleted)
    }

    async fn mark_message_deleted(
        &self,
        source: PlatformId,
        platform_msg_id: &str,
    ) -> Result<u64, StorageError> {
        let source_str = encode_source(source)?;

        let result = sqlx::query(
            "UPDATE chat_history
             SET moderation = json_set(moderation, '$.deleted', json('true'))
             WHERE source = ? AND id = ?",
        )
        .bind(&source_str)
        .bind(platform_msg_id)
        .execute(self.db.writer())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        Ok(result.rows_affected())
    }

    async fn mark_user_messages_moderated(
        &self,
        target: &ChatModerationTarget,
        removal: UserRemoval,
    ) -> Result<u64, StorageError> {
        let source_str = encode_source(target.source)?;

        let result = sqlx::query(
            "UPDATE chat_history
             SET moderation = json_set(moderation, ?, json('true'), '$.deleted', json('true'))
             WHERE source = ?
               AND (author_id = ?
                    OR ((? IS NULL OR author_id IS NULL) AND author = ? COLLATE NOCASE))",
        )
        .bind(removal_mark_path(removal))
        .bind(&source_str)
        .bind(target.author_id.as_deref())
        .bind(target.author_id.as_deref())
        .bind(&target.author_name)
        .execute(self.db.writer())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        Ok(result.rows_affected())
    }

    async fn clear_platform(&self, source: PlatformId) -> Result<u64, StorageError> {
        let source_str = encode_source(source)?;

        let result = sqlx::query(
            "UPDATE chat_history
             SET moderation = json_set(moderation, '$.deleted', json('true'))
             WHERE source = ?",
        )
        .bind(&source_str)
        .execute(self.db.writer())
        .await
        .map_err(SqliteStorageError::Sqlx)?;

        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::ChatHistoryRepo;
    use forge_types::EventId;
    use forge_types::PlatformId;
    use forge_types::{
        ChatEventDetail, ChatSegment, ModerationMarks, UnifiedChatRow, UserBadge, UserRemoval,
    };
    use rstest::rstest;
    use time::OffsetDateTime;

    use forge_storage::{
        AUTHORLESS_CHAT_HISTORY_RETAINED, ChatAuthorKey, ChatAuthorPage, ChatAuthorTally,
        ChatModerationTarget,
    };

    use super::SqliteChatHistoryRepo;
    use crate::pool::connect;
    use crate::schema::migrations::apply as apply_migrations;

    const EVERY_ROW: usize = 100_000;

    async fn make_repo() -> SqliteChatHistoryRepo {
        let pool = connect(":memory:").await.unwrap();
        apply_migrations(&pool).await.unwrap();
        SqliteChatHistoryRepo::new(crate::pool::pools_sharing(pool))
    }

    fn at_secs(secs: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(secs).unwrap()
    }

    fn row_at(id: &str, unix_secs: i64) -> UnifiedChatRow {
        UnifiedChatRow {
            id: id.to_string(),
            event_id: EventId::new(),
            source: PlatformId::Twitch,
            received_at: at_secs(unix_secs),
            author: "user".to_string(),
            author_id: None,
            author_color: None,
            body_segments: vec![],
            badges: vec![],
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
        }
    }

    fn row_full(id: &str, source: PlatformId, author: &str, secs: i64) -> UnifiedChatRow {
        UnifiedChatRow {
            source,
            author: author.to_string(),
            ..row_at(id, secs)
        }
    }

    fn authored(
        id: &str,
        source: PlatformId,
        author_id: Option<&str>,
        is_event: bool,
    ) -> UnifiedChatRow {
        UnifiedChatRow {
            source,
            author_id: author_id.map(str::to_owned),
            is_event,
            ..row_at(id, 100)
        }
    }

    fn key(source: PlatformId, author_id: &str) -> ChatAuthorKey {
        ChatAuthorKey {
            source,
            author_id: author_id.to_owned(),
        }
    }

    fn marks(deleted: bool, timed_out: bool, banned: bool) -> ModerationMarks {
        ModerationMarks {
            deleted,
            timed_out,
            banned,
        }
    }

    async fn seed(repo: &SqliteChatHistoryRepo, ids_and_secs: &[(&str, i64)]) {
        for (id, secs) in ids_and_secs {
            repo.append_batch(std::slice::from_ref(&row_at(id, *secs)))
                .await
                .unwrap();
        }
    }

    async fn append_all(repo: &SqliteChatHistoryRepo, rows: &[UnifiedChatRow]) {
        for row in rows {
            repo.append_batch(std::slice::from_ref(row)).await.unwrap();
        }
    }

    async fn moderation_of(repo: &SqliteChatHistoryRepo, id: &str) -> ModerationMarks {
        repo.list_recent(100)
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
            .moderation
    }

    async fn stored_ids(repo: &SqliteChatHistoryRepo) -> Vec<String> {
        let mut ids: Vec<String> = repo
            .list_recent(EVERY_ROW)
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        ids.sort();
        ids
    }

    fn messages_of(prefix: &str, count: usize) -> Vec<UnifiedChatRow> {
        (0..count)
            .map(|i| {
                authored(
                    &format!("{prefix}{i}"),
                    PlatformId::Twitch,
                    Some(prefix),
                    false,
                )
            })
            .collect()
    }

    fn authorless_rows(count: usize) -> Vec<UnifiedChatRow> {
        (0..count)
            .map(|i| authored(&format!("n{i:05}"), PlatformId::Twitch, None, false))
            .collect()
    }

    fn mixed_authors() -> Vec<UnifiedChatRow> {
        vec![
            UnifiedChatRow {
                received_at: at_secs(300),
                ..authored("mine_newest", PlatformId::Twitch, Some("42"), false)
            },
            UnifiedChatRow {
                received_at: at_secs(100),
                ..authored("mine_oldest", PlatformId::Twitch, Some("42"), false)
            },
            UnifiedChatRow {
                received_at: at_secs(900),
                ..authored("my_event", PlatformId::Twitch, Some("42"), true)
            },
            UnifiedChatRow {
                received_at: at_secs(900),
                ..authored("other_author", PlatformId::Twitch, Some("43"), false)
            },
            UnifiedChatRow {
                received_at: at_secs(900),
                ..authored(
                    "same_id_other_source",
                    PlatformId::YouTube,
                    Some("42"),
                    false,
                )
            },
            UnifiedChatRow {
                received_at: at_secs(900),
                ..authored("authorless", PlatformId::Twitch, None, false)
            },
        ]
    }

    async fn ids_by_author(
        repo: &SqliteChatHistoryRepo,
        author: &ChatAuthorKey,
        limit: usize,
    ) -> Vec<String> {
        repo.author_page(author, None, limit)
            .await
            .unwrap()
            .rows
            .into_iter()
            .map(|r| r.id)
            .collect()
    }

    async fn every_page(
        repo: &SqliteChatHistoryRepo,
        author: &ChatAuthorKey,
        limit: usize,
    ) -> Vec<ChatAuthorPage> {
        let mut pages = Vec::new();
        let mut older_than = None;
        loop {
            let page = repo.author_page(author, older_than, limit).await.unwrap();
            older_than = page.older;
            pages.push(page);
            if older_than.is_none() || pages.len() > EVERY_ROW {
                return pages;
            }
        }
    }

    fn page_ids(pages: &[ChatAuthorPage]) -> Vec<Vec<String>> {
        pages
            .iter()
            .map(|page| page.rows.iter().map(|row| row.id.clone()).collect())
            .collect()
    }

    mod append_batch {
        use super::*;

        #[tokio::test]
        async fn round_trips_rich_fields() {
            let repo = make_repo().await;
            let row = UnifiedChatRow {
                id: "rich-1".to_string(),
                event_id: EventId::new(),
                source: PlatformId::YouTube,
                received_at: at_secs(1_700_000_123),
                author: "Стрімер".to_string(),
                author_id: None,
                author_color: Some([0x12, 0xAB, 0xFF]),
                body_segments: vec![
                    ChatSegment::Text {
                        text: "gg ".to_string(),
                    },
                    ChatSegment::Emote {
                        id: "42".to_string(),
                        name: "KEKW".to_string(),
                    },
                    ChatSegment::Mention {
                        username: "mod".to_string(),
                    },
                ],
                badges: vec![UserBadge::Moderator, UserBadge::Subscriber { months: 12 }],
                is_event: true,
                event_detail: Some(ChatEventDetail::SuperChat {
                    amount: forge_types::MoneyAmount::from_micros(
                        5_000_000,
                        forge_types::CurrencyCode::parse("USD").unwrap(),
                    ),
                    message: Some("thx".to_string()),
                }),
                moderation: marks(true, false, true),
            };

            repo.append_batch(std::slice::from_ref(&row)).await.unwrap();

            let got = repo.list_recent(10).await.unwrap();
            assert_eq!(
                serde_json::to_value(&got).unwrap(),
                serde_json::to_value(vec![row]).unwrap()
            );
        }
    }

    mod list_recent {
        use super::*;

        #[tokio::test]
        async fn returns_newest_first_capped_at_limit() {
            let repo = make_repo().await;
            seed(
                &repo,
                &[("a", 100), ("b", 200), ("c", 300), ("d", 400), ("e", 500)],
            )
            .await;

            let got = repo.list_recent(3).await.unwrap();

            let ids: Vec<&str> = got.iter().map(|r| r.id.as_str()).collect();
            assert_eq!(ids, ["e", "d", "c"]);
        }

        #[tokio::test]
        async fn orders_ties_by_insertion() {
            let repo = make_repo().await;
            seed(&repo, &[("a", 100), ("b", 100), ("c", 100)]).await;

            let got = repo.list_recent(10).await.unwrap();

            let ids: Vec<&str> = got.iter().map(|r| r.id.as_str()).collect();
            assert_eq!(ids, ["c", "b", "a"]);
        }
    }

    mod mark_message_deleted {
        use super::*;

        #[tokio::test]
        async fn sets_only_deleted_mark() {
            let repo = make_repo().await;
            seed(&repo, &[("m1", 100)]).await;

            let affected = repo
                .mark_message_deleted(PlatformId::Twitch, "m1")
                .await
                .unwrap();

            assert_eq!(
                (affected, moderation_of(&repo, "m1").await),
                (1, marks(true, false, false))
            );
        }

        #[rstest]
        #[case::unknown_id(PlatformId::Twitch, "nope")]
        #[case::other_platform(PlatformId::YouTube, "m1")]
        #[tokio::test]
        async fn affects_no_row(#[case] source: PlatformId, #[case] id: &str) {
            let repo = make_repo().await;
            seed(&repo, &[("m1", 100)]).await;

            let affected = repo.mark_message_deleted(source, id).await.unwrap();

            assert_eq!(
                (affected, moderation_of(&repo, "m1").await.deleted),
                (0, false)
            );
        }
    }

    mod mark_user_messages_moderated {
        use super::*;

        async fn moderate_victim(removal: UserRemoval) -> (SqliteChatHistoryRepo, u64) {
            let repo = make_repo().await;
            append_all(
                &repo,
                &[
                    row_full("v1", PlatformId::Twitch, "victim", 100),
                    row_full("v2", PlatformId::Twitch, "victim", 100),
                    row_full("by", PlatformId::Twitch, "bystander", 100),
                    row_full("yt", PlatformId::YouTube, "victim", 100),
                ],
            )
            .await;
            let target = ChatModerationTarget {
                source: PlatformId::Twitch,
                author_id: None,
                author_name: "victim".to_string(),
            };
            let affected = repo
                .mark_user_messages_moderated(&target, removal)
                .await
                .unwrap();
            (repo, affected)
        }

        #[rstest]
        #[case::timeout(UserRemoval::Timeout, marks(true, true, false))]
        #[case::ban(UserRemoval::Ban, marks(true, false, true))]
        #[tokio::test]
        async fn marks_author_rows(
            #[case] removal: UserRemoval,
            #[case] expected: ModerationMarks,
        ) {
            let (repo, affected) = moderate_victim(removal).await;

            assert_eq!(
                (
                    affected,
                    moderation_of(&repo, "v1").await,
                    moderation_of(&repo, "v2").await
                ),
                (2, expected.clone(), expected)
            );
        }

        #[tokio::test]
        async fn leaves_other_author_untouched() {
            let (repo, _) = moderate_victim(UserRemoval::Ban).await;

            assert_eq!(moderation_of(&repo, "by").await, ModerationMarks::default());
        }

        #[tokio::test]
        async fn leaves_other_source_untouched() {
            let (repo, _) = moderate_victim(UserRemoval::Ban).await;

            assert_eq!(moderation_of(&repo, "yt").await, ModerationMarks::default());
        }
    }

    mod clear_platform {
        use super::*;

        #[tokio::test]
        async fn marks_only_that_source_deleted() {
            let repo = make_repo().await;
            append_all(
                &repo,
                &[
                    row_full("t1", PlatformId::Twitch, "a", 100),
                    row_full("t2", PlatformId::Twitch, "b", 100),
                    row_full("y1", PlatformId::YouTube, "c", 100),
                ],
            )
            .await;

            let affected = repo.clear_platform(PlatformId::Twitch).await.unwrap();

            assert_eq!(
                (
                    affected,
                    moderation_of(&repo, "t1").await,
                    moderation_of(&repo, "t2").await,
                    moderation_of(&repo, "y1").await
                ),
                (
                    2,
                    marks(true, false, false),
                    marks(true, false, false),
                    ModerationMarks::default()
                )
            );
        }
    }

    mod author_page {
        use super::*;

        #[tokio::test]
        async fn lists_newest_by_insertion_capped_at_limit() {
            let repo = make_repo().await;
            for (id, secs) in [("m1", 400), ("m2", 300), ("m3", 200), ("m4", 100)] {
                repo.append_batch(std::slice::from_ref(&UnifiedChatRow {
                    received_at: at_secs(secs),
                    ..authored(id, PlatformId::Twitch, Some("42"), false)
                }))
                .await
                .unwrap();
            }

            let ids = ids_by_author(&repo, &key(PlatformId::Twitch, "42"), 3).await;

            assert_eq!(ids, ["m4", "m3", "m2"]);
        }

        #[rstest]
        #[case::event(authored("other", PlatformId::Twitch, Some("42"), true))]
        #[case::other_author(authored("other", PlatformId::Twitch, Some("43"), false))]
        #[case::other_source(authored("other", PlatformId::YouTube, Some("42"), false))]
        #[case::authorless(authored("other", PlatformId::Twitch, None, false))]
        #[tokio::test]
        async fn skips_non_matching_row(#[case] other: UnifiedChatRow) {
            let repo = make_repo().await;
            append_all(
                &repo,
                &[
                    authored("mine", PlatformId::Twitch, Some("42"), false),
                    other,
                ],
            )
            .await;

            let ids = ids_by_author(&repo, &key(PlatformId::Twitch, "42"), 10).await;

            assert_eq!(ids, ["mine"]);
        }

        #[tokio::test]
        async fn tally_matches_listed_rows() {
            let repo = make_repo().await;
            append_all(&repo, &mixed_authors()).await;

            let page = repo
                .author_page(&key(PlatformId::Twitch, "42"), None, 10)
                .await
                .unwrap();

            assert_eq!(
                (page.tally, page.rows.len()),
                (
                    ChatAuthorTally {
                        messages: 2,
                        newest_at: Some(at_secs(300)),
                    },
                    2
                )
            );
        }

        #[tokio::test]
        async fn is_empty_when_viewer_unknown() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 2)).await;

            let page = repo
                .author_page(&key(PlatformId::Twitch, "ghost"), None, 10)
                .await
                .unwrap();

            assert_eq!(
                (page.tally, page.rows.len(), page.older),
                (ChatAuthorTally::default(), 0, None)
            );
        }

        const LIMIT: usize = 3;

        #[rstest]
        #[case::empty(0, &[0])]
        #[case::under_limit(LIMIT - 1, &[2])]
        #[case::at_limit(LIMIT, &[3])]
        #[case::one_over_limit(LIMIT + 1, &[3, 1])]
        #[case::double_limit(2 * LIMIT, &[3, 3])]
        #[case::double_limit_plus_one(2 * LIMIT + 1, &[3, 3, 1])]
        #[tokio::test]
        async fn splits_into_pages_of_limit(
            #[case] stored: usize,
            #[case] expected_sizes: &[usize],
        ) {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", stored)).await;

            let pages = every_page(&repo, &key(PlatformId::Twitch, "a"), LIMIT).await;

            let sizes: Vec<usize> = pages.iter().map(|page| page.rows.len()).collect();
            assert_eq!(sizes, expected_sizes);
        }

        #[tokio::test]
        async fn cursor_walk_lists_each_message_once() {
            let repo = make_repo().await;
            for ix in 0..5 {
                append_all(
                    &repo,
                    &[
                        authored(&format!("a{ix}"), PlatformId::Twitch, Some("a"), false),
                        authored(&format!("b{ix}"), PlatformId::Twitch, Some("b"), false),
                    ],
                )
                .await;
            }

            let pages = every_page(&repo, &key(PlatformId::Twitch, "a"), 2).await;

            assert_eq!(
                page_ids(&pages),
                [vec!["a4", "a3"], vec!["a2", "a1"], vec!["a0"]]
            );
        }

        #[tokio::test]
        async fn reports_full_tally_on_every_page() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 5)).await;

            let pages = every_page(&repo, &key(PlatformId::Twitch, "a"), 2).await;

            let tallies: Vec<u64> = pages.iter().map(|page| page.tally.messages).collect();
            assert_eq!(tallies, [5, 5, 5]);
        }

        #[tokio::test]
        async fn reflects_rows_kept_by_retention() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 6)).await;
            repo.apply_retention(&[key(PlatformId::Twitch, "a")], 3)
                .await
                .unwrap();

            let pages = every_page(&repo, &key(PlatformId::Twitch, "a"), 10).await;

            assert_eq!(
                (pages[0].tally.messages, page_ids(&pages)),
                (
                    3,
                    vec![vec!["a5".to_owned(), "a4".to_owned(), "a3".to_owned()]]
                )
            );
        }

        #[tokio::test]
        async fn returns_final_empty_page_when_prune_removed_cursor_rows() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 6)).await;
            let author = key(PlatformId::Twitch, "a");
            let first = repo.author_page(&author, None, 3).await.unwrap();
            repo.apply_retention(std::slice::from_ref(&author), 3)
                .await
                .unwrap();

            let older = repo.author_page(&author, first.older, 3).await.unwrap();

            assert_eq!(
                (older.rows.len(), older.older, older.tally.messages),
                (0, None, 3)
            );
        }
    }

    mod apply_retention {
        use super::*;

        #[rstest]
        #[case::below_bound(2, &["a0", "a1"], 0)]
        #[case::at_bound(3, &["a0", "a1", "a2"], 0)]
        #[case::one_over_bound(4, &["a1", "a2", "a3"], 1)]
        #[case::double_bound(6, &["a3", "a4", "a5"], 3)]
        #[tokio::test]
        async fn keeps_newest_rows_per_author(
            #[case] stored: usize,
            #[case] expected_kept: &[&str],
            #[case] expected_deleted: u64,
        ) {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", stored)).await;

            let deleted = repo
                .apply_retention(&[key(PlatformId::Twitch, "a")], 3)
                .await
                .unwrap();

            assert_eq!(
                (deleted, stored_ids(&repo).await),
                (
                    expected_deleted,
                    expected_kept.iter().map(|id| id.to_string()).collect()
                )
            );
        }

        #[tokio::test]
        async fn leaves_unlisted_author_untouched() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 3)).await;
            append_all(&repo, &messages_of("b", 3)).await;

            repo.apply_retention(&[key(PlatformId::Twitch, "a")], 1)
                .await
                .unwrap();

            assert_eq!(stored_ids(&repo).await, ["a2", "b0", "b1", "b2"]);
        }

        #[tokio::test]
        async fn leaves_same_id_on_other_source_untouched() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 3)).await;
            append_all(
                &repo,
                &[
                    authored("yt0", PlatformId::YouTube, Some("a"), false),
                    authored("yt1", PlatformId::YouTube, Some("a"), false),
                ],
            )
            .await;

            repo.apply_retention(&[key(PlatformId::Twitch, "a")], 1)
                .await
                .unwrap();

            assert_eq!(stored_ids(&repo).await, ["a2", "yt0", "yt1"]);
        }

        #[tokio::test]
        async fn keeps_authored_messages_when_no_author_listed() {
            let repo = make_repo().await;
            append_all(&repo, &messages_of("a", 4)).await;

            let deleted = repo.apply_retention(&[], 1).await.unwrap();

            assert_eq!((deleted, stored_ids(&repo).await.len()), (0, 4));
        }

        #[tokio::test]
        async fn spares_listed_author_event_rows() {
            let repo = make_repo().await;
            append_all(
                &repo,
                &[
                    authored("event_old", PlatformId::Twitch, Some("a"), true),
                    authored("msg_old", PlatformId::Twitch, Some("a"), false),
                    authored("msg_new", PlatformId::Twitch, Some("a"), false),
                ],
            )
            .await;

            repo.apply_retention(&[key(PlatformId::Twitch, "a")], 1)
                .await
                .unwrap();

            assert_eq!(stored_ids(&repo).await, ["event_old", "msg_new"]);
        }

        #[rstest]
        #[case::at_bound(0, 0)]
        #[case::one_over_bound(1, 1)]
        #[tokio::test]
        async fn keeps_authorless_bound(#[case] extra: usize, #[case] expected_deleted: u64) {
            let repo = make_repo().await;
            let rows = authorless_rows(AUTHORLESS_CHAT_HISTORY_RETAINED + extra);
            repo.append_batch(&rows).await.unwrap();

            let deleted = repo.apply_retention(&[], 1).await.unwrap();

            let ids = stored_ids(&repo).await;
            assert_eq!(
                (deleted, ids.len(), ids.first()),
                (
                    expected_deleted,
                    AUTHORLESS_CHAT_HISTORY_RETAINED,
                    Some(&rows[extra].id)
                )
            );
        }

        async fn retain_authored_beside_full_authorless_bound() -> Vec<String> {
            let repo = make_repo().await;
            append_all(
                &repo,
                &[
                    authored("authored_event", PlatformId::Twitch, Some("a"), true),
                    authored("authored_message", PlatformId::Twitch, Some("a"), false),
                ],
            )
            .await;
            repo.append_batch(&authorless_rows(AUTHORLESS_CHAT_HISTORY_RETAINED))
                .await
                .unwrap();

            repo.apply_retention(&[], 1).await.unwrap();

            stored_ids(&repo).await
        }

        #[tokio::test]
        async fn prunes_authored_event_under_authorless_bound() {
            let ids = retain_authored_beside_full_authorless_bound().await;

            assert!(!ids.contains(&"authored_event".to_owned()));
        }

        #[tokio::test]
        async fn keeps_authored_message_under_authorless_bound() {
            let ids = retain_authored_beside_full_authorless_bound().await;

            assert!(ids.contains(&"authored_message".to_owned()));
        }
    }

    mod author_tallies {
        use super::*;

        #[tokio::test]
        async fn truncates_newest_at_to_milliseconds() {
            let repo = make_repo().await;
            repo.append_batch(std::slice::from_ref(&UnifiedChatRow {
                received_at: at_secs(100) + time::Duration::nanoseconds(1_999_999),
                ..authored("m1", PlatformId::Twitch, Some("42"), false)
            }))
            .await
            .unwrap();

            let tallies = repo
                .author_tallies(&[key(PlatformId::Twitch, "42")])
                .await
                .unwrap();

            assert_eq!(
                tallies[0].newest_at,
                Some(at_secs(100) + time::Duration::milliseconds(1))
            );
        }

        #[tokio::test]
        async fn answers_in_asked_order() {
            let repo = make_repo().await;
            append_all(&repo, &mixed_authors()).await;
            let asked = [
                key(PlatformId::YouTube, "42"),
                key(PlatformId::Twitch, "ghost"),
                key(PlatformId::Twitch, "42"),
            ];

            let tallies = repo.author_tallies(&asked).await.unwrap();

            assert_eq!(
                tallies,
                [
                    ChatAuthorTally {
                        messages: 1,
                        newest_at: Some(at_secs(900)),
                    },
                    ChatAuthorTally::default(),
                    ChatAuthorTally {
                        messages: 2,
                        newest_at: Some(at_secs(300)),
                    },
                ]
            );
        }
    }
}
