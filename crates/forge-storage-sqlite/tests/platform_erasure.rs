#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicI64, Ordering};

use forge_storage::{DataProvider, PlatformDataErasure};
use forge_storage_sqlite::{SqliteBackend, connect};
use forge_types::PlatformId;
use rstest::rstest;
use sqlx::SqlitePool;
use tempfile::TempDir;

use common::{Sandboxed, TEST_KEY, sandboxed_backend_at};

const TWITCH: &str = "twitch";
const YOUTUBE: &str = "youtube";
const KICK: &str = "kick";
const LOCAL: &str = "local";
const UNATTRIBUTED: &str = "unattributed";
const MORE_ROWS_THAN_ONE_ERASE_CHUNK: i64 = 1_001;
const DAY_MS: i64 = 86_400_000;
const RECORDED_BEFORE_MS: i64 = 1_796_292_000_000;
const OLD_SESSION_MS: i64 = RECORDED_BEFORE_MS - 1;
const NEW_SESSION_MS: i64 = RECORDED_BEFORE_MS;

struct Db {
    backend: Sandboxed<SqliteBackend>,
    raw: SqlitePool,
    recording_at_ms: AtomicI64,
    _dir: TempDir,
}

impl Db {
    async fn open() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let url = common::database_url(&dir);
        let backend = sandboxed_backend_at(&url, TEST_KEY).await;
        let raw = connect(&url).await.expect("a raw connection");
        Self {
            backend,
            raw,
            recording_at_ms: AtomicI64::new(OLD_SESSION_MS),
            _dir: dir,
        }
    }

    fn recording_at(&self, epoch_ms: i64) {
        self.recording_at_ms.store(epoch_ms, Ordering::SeqCst);
    }

    fn stamp_ms(&self) -> i64 {
        self.recording_at_ms.load(Ordering::SeqCst)
    }

    async fn erase(&self, platform: PlatformId) -> PlatformDataErasure {
        self.backend
            .erase_platform_data(platform, at_ms(RECORDED_BEFORE_MS))
            .await
            .expect("erasure")
    }

    async fn exec(&self, sql: &'static str, binds: &[&str]) {
        let mut query = sqlx::query(sql);
        for bind in binds {
            query = query.bind(*bind);
        }
        query
            .bind(self.stamp_ms())
            .execute(&self.raw)
            .await
            .expect("a seeded row");
    }

    async fn event(&self, id: &str, origin: &str, caused_by: Option<&str>) {
        sqlx::query(
            "INSERT INTO event_log (id, source, kind, timestamp, caused_by, data_origin)
             VALUES (?, 'core', 'chat.message', ?, ?, ?)",
        )
        .bind(id)
        .bind(self.stamp_ms())
        .bind(caused_by)
        .bind(origin)
        .execute(&self.raw)
        .await
        .expect("an event row");
    }

    async fn chat(&self, id: &str, event_id: &str, source: &str) {
        self.exec(
            "INSERT INTO chat_history (id, event_id, source, author, received_at)
             VALUES (?, ?, ?, 'viewer', ?)",
            &[id, event_id, source],
        )
        .await;
    }

    async fn viewer(&self, platform: &str, viewer_id: &str) {
        self.exec(
            "INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
             SELECT ?1, ?2, 'viewer', ?3, ?3",
            &[platform, viewer_id],
        )
        .await;
    }

    async fn ban(&self, platform: &str, viewer_id: &str) {
        self.exec(
            "INSERT INTO ban_ledger
                (platform, channel_id, viewer_id, viewer_name, banned_at, last_reported_at,
                 origin)
             SELECT ?1, 'channel', ?2, 'viewer', ?3, ?3, 'forge'",
            &[platform, viewer_id],
        )
        .await;
    }

    async fn latest_value(&self, slot: &str, platform: &str) {
        self.exec(
            "INSERT INTO latest_values (slot, platform, payload, occurred_at, updated_at)
             SELECT ?1, ?2, '{}', ?3, ?3",
            &[slot, platform],
        )
        .await;
    }

    async fn follow(&self, platform: &str, viewer_id: &str) {
        sqlx::query(
            "INSERT INTO follow_knowledge
                (platform, viewer_id, status, observed_at, fresh_until)
             VALUES (?, ?, 'not_following', ?, ?)",
        )
        .bind(platform)
        .bind(viewer_id)
        .bind(self.stamp_ms())
        .bind(self.stamp_ms() + DAY_MS)
        .execute(&self.raw)
        .await
        .expect("a follow row");
    }

    async fn action_run(&self, action_id: &str, trigger: Option<&str>, origin: &str) {
        sqlx::query(
            "INSERT INTO action_history
                (action_id, triggering_event_id, started_at, duration_ms, outcome, context,
                 data_origin)
             VALUES (?, ?, ?, 0, 'success', '{}', ?)",
        )
        .bind(action_id)
        .bind(trigger)
        .bind(self.stamp_ms())
        .bind(origin)
        .execute(&self.raw)
        .await
        .expect("an action run");
    }

    async fn scheduled_run(&self, label: &str, trigger: Option<&str>, origin: &str) {
        sqlx::query(
            "INSERT INTO scheduled_runs
                (target_action_id, due_at, missed_policy, args, trigger_event_id, scheduled_at,
                 label, data_origin)
             VALUES ('action', ?, 'run_late_once', '{}', ?, ?, ?, ?)",
        )
        .bind(self.stamp_ms() + DAY_MS)
        .bind(trigger)
        .bind(self.stamp_ms())
        .bind(label)
        .bind(origin)
        .execute(&self.raw)
        .await
        .expect("a scheduled run");
    }

    async fn user_global(&self, platform: &str, user_id: &str, provisional: bool) {
        sqlx::query(
            "INSERT INTO user_globals
                (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                 unmapped_since)
             VALUES ('broadcaster', ?1, ?2, 'points', '1', 'int', ?3, CASE WHEN ?4 THEN ?3 END)",
        )
        .bind(platform)
        .bind(user_id)
        .bind(self.stamp_ms())
        .bind(provisional)
        .execute(&self.raw)
        .await
        .expect("a user global row");
    }

    async fn alias(&self, alias_key: &str, provisional: bool) {
        sqlx::query(
            "INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
             VALUES (?1, ?1, 'piper', 'voice', CASE WHEN ?2 THEN ?3 END)",
        )
        .bind(alias_key)
        .bind(provisional)
        .bind(self.stamp_ms())
        .execute(&self.raw)
        .await
        .expect("an alias row");
    }

    async fn latest_value_written(&self, slot: &str, occurred_at_ms: i64, updated_at_ms: i64) {
        sqlx::query(
            "INSERT INTO latest_values (slot, platform, payload, occurred_at, updated_at)
             VALUES (?, 'twitch', '{}', ?, ?)",
        )
        .bind(slot)
        .bind(occurred_at_ms)
        .bind(updated_at_ms)
        .execute(&self.raw)
        .await
        .expect("a latest value row");
    }

    async fn provisional_user_global_written(
        &self,
        user_id: &str,
        unmapped_since_ms: i64,
        last_modified_ms: i64,
    ) {
        sqlx::query(
            "INSERT INTO user_globals
                (broadcaster_id, platform, user_id, name, value, type_tag, last_modified,
                 unmapped_since)
             VALUES ('broadcaster', '', ?, 'points', '1', 'int', ?, ?)",
        )
        .bind(user_id)
        .bind(last_modified_ms)
        .bind(unmapped_since_ms)
        .execute(&self.raw)
        .await
        .expect("a user global row");
    }

    async fn column(&self, sql: &'static str) -> BTreeSet<String> {
        sqlx::query_scalar(sql)
            .fetch_all(&self.raw)
            .await
            .expect("a column")
            .into_iter()
            .collect()
    }

    async fn seed_platform_keyed_rows(&self, platform: &str) {
        let event_id = format!("{platform}-chat-event");
        self.event(&event_id, platform, None).await;
        self.chat(&format!("{platform}-message"), &event_id, platform)
            .await;
        self.viewer(platform, "viewer").await;
        self.ban(platform, "viewer").await;
        self.latest_value("latest_follower", platform).await;
        self.follow(platform, "viewer").await;
    }
}

fn at_ms(epoch_ms: i64) -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(epoch_ms) * 1_000_000)
        .expect("a valid instant")
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[derive(Clone, Copy)]
enum RunStore {
    ActionHistory,
    ScheduledRuns,
}

impl RunStore {
    async fn insert(self, db: &Db, name: &str, trigger: Option<&str>, origin: &str) {
        match self {
            RunStore::ActionHistory => db.action_run(name, trigger, origin).await,
            RunStore::ScheduledRuns => db.scheduled_run(name, trigger, origin).await,
        }
    }

    fn names_sql(self) -> &'static str {
        match self {
            RunStore::ActionHistory => "SELECT action_id FROM action_history",
            RunStore::ScheduledRuns => "SELECT label FROM scheduled_runs",
        }
    }
}

#[derive(Clone, Copy)]
enum ChunkedStore {
    Viewers,
    ProvisionalAliases,
}

impl ChunkedStore {
    fn seed_sql(self) -> &'static str {
        match self {
            ChunkedStore::Viewers => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
                 SELECT 'twitch', 'viewer-' || i, 'viewer', ?2, ?2 FROM n"
            }
            ChunkedStore::ProvisionalAliases => {
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
                 SELECT 'alias-' || i, 'twitch:login-' || i, 'piper', 'voice', ?2 FROM n"
            }
        }
    }

    fn rows_sql(self) -> &'static str {
        match self {
            ChunkedStore::Viewers => "SELECT viewer_id FROM viewers",
            ChunkedStore::ProvisionalAliases => "SELECT id FROM voice_aliases",
        }
    }

    fn reported(self, erased: &PlatformDataErasure) -> u64 {
        match self {
            ChunkedStore::Viewers => erased.viewers,
            ChunkedStore::ProvisionalAliases => erased.provisional_voice_aliases,
        }
    }
}

mod platform_keyed_stores {
    use super::*;

    #[tokio::test]
    async fn keep_only_other_platform_rows() {
        let db = Db::open().await;
        db.seed_platform_keyed_rows(TWITCH).await;
        db.seed_platform_keyed_rows(YOUTUBE).await;
        let platform_column_sqls = [
            "SELECT source FROM chat_history",
            "SELECT platform FROM viewers",
            "SELECT platform FROM ban_ledger",
            "SELECT platform FROM latest_values",
            "SELECT platform FROM follow_knowledge",
            "SELECT data_origin FROM event_log",
        ];

        db.erase(PlatformId::Twitch).await;

        let mut kept = Vec::new();
        for sql in platform_column_sqls {
            kept.push((sql, db.column(sql).await));
        }
        assert_eq!(
            kept,
            platform_column_sqls.map(|sql| (sql, names(&[YOUTUBE])))
        );
    }
}

mod report {
    use super::*;

    #[tokio::test]
    async fn counts_removed_rows_per_store() {
        let db = Db::open().await;
        db.seed_platform_keyed_rows(YOUTUBE).await;
        db.action_run("youtube-run", Some("youtube-chat-event"), YOUTUBE)
            .await;
        db.scheduled_run("youtube-scheduled", None, LOCAL).await;
        db.event("twitch-event", TWITCH, None).await;
        db.event("core-event", UNATTRIBUTED, None).await;
        db.chat("twitch-message", "twitch-event", TWITCH).await;
        for viewer in ["a", "b"] {
            db.viewer(TWITCH, viewer).await;
        }
        for viewer in ["a", "b", "c"] {
            db.ban(TWITCH, viewer).await;
        }
        for slot in [
            "latest_follower",
            "latest_cheer",
            "latest_raid",
            "latest_sub",
        ] {
            db.latest_value(slot, TWITCH).await;
        }
        for viewer in ["a", "b", "c", "d", "e"] {
            db.follow(TWITCH, viewer).await;
        }
        for run in ["r1", "r2", "r3", "r4", "r5", "r6"] {
            db.action_run(run, Some("twitch-event"), TWITCH).await;
        }
        for run in ["s1", "s2", "s3", "s4", "s5", "s6", "s7"] {
            db.scheduled_run(run, Some("core-event"), UNATTRIBUTED)
                .await;
        }
        for login in ["a", "b", "c", "d", "e", "f", "g", "h"] {
            db.user_global("", login, true).await;
        }
        for alias_key in [
            "twitch:a", "twitch:b", "twitch:c", "d", "e", "f", "g", "h", "i",
        ] {
            db.alias(alias_key, true).await;
        }

        let erased = db.erase(PlatformId::Twitch).await;

        assert_eq!(
            erased,
            PlatformDataErasure {
                chat_messages: 1,
                viewers: 2,
                bans: 3,
                latest_values: 4,
                follows: 5,
                events: 2,
                action_runs: 6,
                scheduled_runs: 7,
                provisional_user_globals: 8,
                provisional_voice_aliases: 9,
            }
        );
    }

    #[tokio::test]
    async fn second_erase_removes_nothing() {
        let db = Db::open().await;
        db.seed_platform_keyed_rows(TWITCH).await;
        db.seed_platform_keyed_rows(KICK).await;
        db.action_run("run", Some("twitch-chat-event"), UNATTRIBUTED)
            .await;
        db.scheduled_run("scheduled", Some("twitch-chat-event"), UNATTRIBUTED)
            .await;
        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.erase(PlatformId::Twitch).await,
            PlatformDataErasure::default()
        );
    }
}

mod events {
    use super::*;

    #[tokio::test]
    async fn removes_descendants_at_any_depth() {
        let db = Db::open().await;
        db.event("root", TWITCH, None).await;
        db.event("child", YOUTUBE, Some("root")).await;
        db.event("grandchild", KICK, Some("child")).await;
        db.event("bystander", YOUTUBE, None).await;
        db.event("bystander-child", KICK, Some("bystander")).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT id FROM event_log").await,
            names(&["bystander", "bystander-child"])
        );
    }

    #[tokio::test]
    async fn removes_events_referenced_by_platform_chat_rows() {
        let db = Db::open().await;
        db.event("mislabeled", YOUTUBE, None).await;
        db.event("mislabeled-child", YOUTUBE, Some("mislabeled"))
            .await;
        db.chat("twitch-message", "mislabeled", TWITCH).await;
        db.event("youtube-event", YOUTUBE, None).await;
        db.chat("youtube-message", "youtube-event", YOUTUBE).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT id FROM event_log").await,
            names(&["youtube-event"])
        );
    }

    #[rstest]
    #[case::unattributed(UNATTRIBUTED, false)]
    #[case::youtube(YOUTUBE, true)]
    #[tokio::test]
    async fn survive_by_origin(#[case] origin: &str, #[case] survives: bool) {
        let db = Db::open().await;
        db.event("event", origin, None).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT id FROM event_log")
                .await
                .contains("event"),
            survives
        );
    }
}

mod runs {
    use super::*;

    #[rstest]
    #[case::labeled_with_platform(None, TWITCH, false)]
    #[case::triggered_by_platform_event(Some("twitch-event"), YOUTUBE, false)]
    #[case::triggered_by_unattributed_event(Some("core-event"), KICK, false)]
    #[case::trigger_evicted(Some("evicted"), UNATTRIBUTED, false)]
    #[case::local(None, LOCAL, true)]
    #[case::triggered_by_other_platform_event(Some("youtube-event"), YOUTUBE, true)]
    #[tokio::test]
    async fn survive_by_root(
        #[values(RunStore::ActionHistory, RunStore::ScheduledRuns)] store: RunStore,
        #[case] trigger: Option<&str>,
        #[case] origin: &str,
        #[case] survives: bool,
    ) {
        let db = Db::open().await;
        db.event("twitch-event", TWITCH, None).await;
        db.event("core-event", UNATTRIBUTED, None).await;
        db.event("youtube-event", YOUTUBE, None).await;
        store.insert(&db, "run", trigger, origin).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(db.column(store.names_sql()).await.contains("run"), survives);
    }
}

mod schedule_revision {
    use super::*;

    #[rstest]
    #[case::scheduled_runs_removed(TWITCH, true)]
    #[case::no_scheduled_runs_removed(LOCAL, false)]
    #[tokio::test]
    async fn advances_only_when_scheduled_runs_removed(
        #[case] run_origin: &str,
        #[case] advances: bool,
    ) {
        let db = Db::open().await;
        db.scheduled_run("run", None, run_origin).await;
        let revision = db.backend.scheduled_run_revision();
        let before = revision.current();

        db.erase(PlatformId::Twitch).await;

        assert_eq!(revision.current() > before, advances);
    }
}

mod chunking {
    use super::*;

    #[rstest]
    #[case::viewers(ChunkedStore::Viewers)]
    #[case::provisional_aliases(ChunkedStore::ProvisionalAliases)]
    #[tokio::test]
    async fn removes_rows_beyond_one_chunk(#[case] store: ChunkedStore) {
        let db = Db::open().await;
        sqlx::query(store.seed_sql())
            .bind(MORE_ROWS_THAN_ONE_ERASE_CHUNK)
            .bind(db.stamp_ms())
            .execute(&db.raw)
            .await
            .expect("seeded rows");

        let erased = db.erase(PlatformId::Twitch).await;

        assert_eq!(
            (
                store.reported(&erased),
                db.column(store.rows_sql()).await.len()
            ),
            (MORE_ROWS_THAN_ONE_ERASE_CHUNK.unsigned_abs(), 0)
        );
    }
}

mod provisional_user_globals {
    use super::*;

    #[tokio::test]
    async fn removed_by_any_platform_erase_keeping_id_keyed_ones() {
        let mut surviving = Vec::new();
        for platform in PlatformId::ALL {
            let db = Db::open().await;
            db.user_global("", "login", true).await;
            for id_keyed in PlatformId::ALL {
                db.user_global(id_keyed.as_str(), "viewer", false).await;
            }

            db.erase(platform).await;

            surviving.push((
                platform,
                db.column("SELECT platform FROM user_globals").await,
            ));
        }

        assert_eq!(
            surviving,
            PlatformId::ALL.map(|platform| (platform, names(&[TWITCH, YOUTUBE, KICK])))
        );
    }

    #[rstest]
    #[case::both_before_bound(OLD_SESSION_MS, OLD_SESSION_MS, false)]
    #[case::modified_from_bound(OLD_SESSION_MS, NEW_SESSION_MS, true)]
    #[case::unmapped_from_bound(NEW_SESSION_MS, OLD_SESSION_MS, true)]
    #[tokio::test]
    async fn survive_by_age(
        #[case] unmapped_since_ms: i64,
        #[case] last_modified_ms: i64,
        #[case] survives: bool,
    ) {
        let db = Db::open().await;
        db.provisional_user_global_written("login", unmapped_since_ms, last_modified_ms)
            .await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT user_id FROM user_globals")
                .await
                .contains("login"),
            survives
        );
    }
}

mod provisional_aliases {
    use super::*;

    #[rstest]
    #[case::scoped_to_platform("twitch:login", true, false)]
    #[case::unscoped("login", true, false)]
    #[case::case_variant_scope("Twitch:Login", true, false)]
    #[case::scoped_to_youtube("youtube:login", true, true)]
    #[case::id_keyed("twitch:123", false, true)]
    #[tokio::test]
    async fn survive_by_key(
        #[case] alias_key: &str,
        #[case] provisional: bool,
        #[case] survives: bool,
    ) {
        let db = Db::open().await;
        db.alias(alias_key, provisional).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT alias_key FROM voice_aliases")
                .await
                .contains(alias_key),
            survives
        );
    }
}

mod latest_values {
    use super::*;

    #[rstest]
    #[case::both_before_bound(OLD_SESSION_MS, OLD_SESSION_MS, false)]
    #[case::updated_from_bound(OLD_SESSION_MS, NEW_SESSION_MS, true)]
    #[case::occurred_from_bound(NEW_SESSION_MS, OLD_SESSION_MS, true)]
    #[tokio::test]
    async fn survive_by_age(
        #[case] occurred_at_ms: i64,
        #[case] updated_at_ms: i64,
        #[case] survives: bool,
    ) {
        let db = Db::open().await;
        db.latest_value_written("slot", occurred_at_ms, updated_at_ms)
            .await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            db.column("SELECT slot FROM latest_values")
                .await
                .contains("slot"),
            survives
        );
    }
}

mod recorded_before_bound {
    use super::*;

    async fn seed_every_store(db: &Db, prefix: &str) {
        let event_id = format!("{prefix}-event");
        db.event(&event_id, TWITCH, None).await;
        db.chat(&format!("{prefix}-message"), &event_id, TWITCH)
            .await;
        db.viewer(TWITCH, prefix).await;
        db.ban(TWITCH, prefix).await;
        db.latest_value(&format!("{prefix}-slot"), TWITCH).await;
        db.follow(TWITCH, prefix).await;
        db.action_run(&format!("{prefix}-run"), Some(&event_id), TWITCH)
            .await;
        db.scheduled_run(&format!("{prefix}-scheduled"), Some(&event_id), TWITCH)
            .await;
        db.user_global("", prefix, true).await;
        db.alias(&format!("twitch:{prefix}"), true).await;
    }

    #[tokio::test]
    async fn keeps_only_rows_recorded_from_bound() {
        let db = Db::open().await;
        seed_every_store(&db, "old").await;
        db.recording_at(NEW_SESSION_MS);
        seed_every_store(&db, "new").await;
        let stores: [(&'static str, &str); 10] = [
            ("SELECT id FROM event_log", "new-event"),
            ("SELECT id FROM chat_history", "new-message"),
            ("SELECT viewer_id FROM viewers", "new"),
            ("SELECT viewer_id FROM ban_ledger", "new"),
            ("SELECT slot FROM latest_values", "new-slot"),
            ("SELECT viewer_id FROM follow_knowledge", "new"),
            ("SELECT action_id FROM action_history", "new-run"),
            ("SELECT label FROM scheduled_runs", "new-scheduled"),
            ("SELECT user_id FROM user_globals", "new"),
            ("SELECT alias_key FROM voice_aliases", "twitch:new"),
        ];

        db.erase(PlatformId::Twitch).await;

        let mut kept = Vec::new();
        for (names_sql, _) in stores {
            kept.push((names_sql, db.column(names_sql).await));
        }
        assert_eq!(
            kept,
            stores.map(|(names_sql, kept)| (names_sql, names(&[kept])))
        );
    }

    #[tokio::test]
    async fn never_relabels_rows_recorded_from_bound() {
        let db = Db::open().await;
        db.event("old-root", TWITCH, None).await;
        db.event("old-chat-event", TWITCH, None).await;
        db.chat("old-message", "old-chat-event", TWITCH).await;
        db.recording_at(NEW_SESSION_MS);
        db.event("new-chained", YOUTUBE, Some("old-root")).await;
        db.event("new-chat-event", YOUTUBE, None).await;
        db.chat("new-message", "new-chat-event", TWITCH).await;
        db.action_run("new-run", Some("old-root"), YOUTUBE).await;
        db.scheduled_run("new-scheduled", Some("old-root"), YOUTUBE)
            .await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            (
                db.column("SELECT id || '=' || data_origin FROM event_log")
                    .await,
                db.column("SELECT action_id || '=' || data_origin FROM action_history")
                    .await,
                db.column("SELECT label || '=' || data_origin FROM scheduled_runs")
                    .await,
            ),
            (
                names(&["new-chained=youtube", "new-chat-event=youtube"]),
                names(&["new-run=youtube"]),
                names(&["new-scheduled=youtube"]),
            )
        );
    }

    #[tokio::test]
    async fn never_relabels_older_row_through_newer_parent() {
        let db = Db::open().await;
        db.event("old-chat-event", YOUTUBE, None).await;
        db.event("old-child", YOUTUBE, Some("new-root")).await;
        db.action_run("old-run", Some("new-root"), YOUTUBE).await;
        db.scheduled_run("old-scheduled", Some("new-root"), YOUTUBE)
            .await;
        db.recording_at(NEW_SESSION_MS);
        db.event("new-root", TWITCH, None).await;
        db.chat("new-message", "old-chat-event", TWITCH).await;

        db.erase(PlatformId::Twitch).await;

        assert_eq!(
            (
                db.column("SELECT id || '=' || data_origin FROM event_log")
                    .await,
                db.column("SELECT action_id FROM action_history").await,
                db.column("SELECT label FROM scheduled_runs").await,
            ),
            (
                names(&[
                    "old-chat-event=youtube",
                    "old-child=youtube",
                    "new-root=twitch"
                ]),
                names(&["old-run"]),
                names(&["old-scheduled"]),
            )
        );
    }
}
