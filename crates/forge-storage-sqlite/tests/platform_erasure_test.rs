#![expect(clippy::expect_used, reason = "test fixtures")]
mod common;
use std::collections::BTreeSet;

use forge_storage::{DataProvider, PlatformDataErasure};
use forge_storage_sqlite::{SqliteBackend, connect};
use forge_types::PlatformId;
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

struct Db {
    backend: Sandboxed<SqliteBackend>,
    raw: SqlitePool,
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
            _dir: dir,
        }
    }

    async fn erase(&self, platform: PlatformId) -> PlatformDataErasure {
        self.backend
            .erase_platform_data(platform)
            .await
            .expect("erasure")
    }

    async fn exec(&self, sql: &'static str, binds: &[&str]) {
        let mut query = sqlx::query(sql);
        for bind in binds {
            query = query.bind(*bind);
        }
        query
            .bind(now_ms())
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
        .bind(now_ms())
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
                (platform, channel_id, viewer_id, viewer_name, banned_at, origin)
             VALUES (?, 'channel', ?, 'viewer', ?, 'forge')",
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
        .bind(now_ms())
        .bind(now_ms() + DAY_MS)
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
        .bind(now_ms())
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
        .bind(now_ms() + DAY_MS)
        .bind(trigger)
        .bind(now_ms())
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
        .bind(now_ms())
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
        .bind(now_ms())
        .execute(&self.raw)
        .await
        .expect("an alias row");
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

fn now_ms() -> i64 {
    let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    i64::try_from(nanos / 1_000_000).expect("a millisecond timestamp")
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[tokio::test]
async fn erasing_a_platform_empties_its_rows_in_every_platform_keyed_store_and_keeps_the_others() {
    let db = Db::open().await;
    db.seed_platform_keyed_rows(TWITCH).await;
    db.seed_platform_keyed_rows(YOUTUBE).await;

    db.erase(PlatformId::Twitch).await;

    for (store, sql) in [
        ("chat_history", "SELECT source FROM chat_history"),
        ("viewers", "SELECT platform FROM viewers"),
        ("ban_ledger", "SELECT platform FROM ban_ledger"),
        ("latest_values", "SELECT platform FROM latest_values"),
        ("follow_knowledge", "SELECT platform FROM follow_knowledge"),
        ("event_log", "SELECT data_origin FROM event_log"),
    ] {
        assert_eq!(db.column(sql).await, names(&[YOUTUBE]), "{store}");
    }
}

#[tokio::test]
async fn erasure_reports_the_rows_removed_from_each_store() {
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
async fn erasure_removes_events_caused_by_the_platform_at_every_depth() {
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
async fn erasure_removes_events_referenced_by_the_platforms_chat_rows_and_their_descendants() {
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

#[tokio::test]
async fn erasure_removes_unattributed_events_and_keeps_other_platforms_events() {
    let db = Db::open().await;
    db.event("core", UNATTRIBUTED, None).await;
    db.event("youtube", YOUTUBE, None).await;
    db.event("kick", KICK, None).await;

    db.erase(PlatformId::Twitch).await;

    assert_eq!(
        db.column("SELECT id FROM event_log").await,
        names(&["youtube", "kick"])
    );
}

#[tokio::test]
async fn erasure_removes_action_runs_rooted_in_the_platform_or_unattributed_and_keeps_the_rest() {
    let db = Db::open().await;
    db.event("twitch-event", TWITCH, None).await;
    db.event("core-event", UNATTRIBUTED, None).await;
    db.event("youtube-event", YOUTUBE, None).await;
    db.action_run("labeled-twitch", None, TWITCH).await;
    db.action_run("triggered-by-twitch", Some("twitch-event"), YOUTUBE)
        .await;
    db.action_run("triggered-by-core", Some("core-event"), KICK)
        .await;
    db.action_run("trigger-evicted", Some("evicted"), UNATTRIBUTED)
        .await;
    db.action_run("quick-action", None, LOCAL).await;
    db.action_run("triggered-by-youtube", Some("youtube-event"), YOUTUBE)
        .await;

    db.erase(PlatformId::Twitch).await;

    assert_eq!(
        db.column("SELECT action_id FROM action_history").await,
        names(&["quick-action", "triggered-by-youtube"])
    );
}

#[tokio::test]
async fn erasure_removes_scheduled_runs_rooted_in_the_platform_or_unattributed_and_keeps_the_rest()
{
    let db = Db::open().await;
    db.event("twitch-event", TWITCH, None).await;
    db.event("core-event", UNATTRIBUTED, None).await;
    db.event("youtube-event", YOUTUBE, None).await;
    db.scheduled_run("labeled-twitch", None, TWITCH).await;
    db.scheduled_run("triggered-by-twitch", Some("twitch-event"), YOUTUBE)
        .await;
    db.scheduled_run("triggered-by-core", Some("core-event"), KICK)
        .await;
    db.scheduled_run("trigger-evicted", Some("evicted"), UNATTRIBUTED)
        .await;
    db.scheduled_run("untriggered", None, LOCAL).await;
    db.scheduled_run("triggered-by-youtube", Some("youtube-event"), YOUTUBE)
        .await;

    db.erase(PlatformId::Twitch).await;

    assert_eq!(
        db.column("SELECT label FROM scheduled_runs").await,
        names(&["untriggered", "triggered-by-youtube"])
    );
}

#[tokio::test]
async fn erasing_the_same_platform_again_removes_nothing() {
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

#[tokio::test]
async fn erasure_advances_the_schedule_revision_only_when_scheduled_runs_went() {
    let db = Db::open().await;
    db.scheduled_run("twitch-run", None, TWITCH).await;
    db.scheduled_run("local-run", None, LOCAL).await;
    let revision = db.backend.scheduled_run_revision();

    let mut advanced = Vec::new();
    for _ in 0..2 {
        let before = revision.current();
        db.erase(PlatformId::Twitch).await;
        advanced.push(revision.current() > before);
    }

    assert_eq!(advanced, [true, false]);
}

#[tokio::test]
async fn erasure_removes_rows_beyond_one_chunk() {
    let db = Db::open().await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
         INSERT INTO viewers (platform, viewer_id, username, first_seen_at, last_seen_at)
         SELECT 'twitch', 'viewer-' || i, 'viewer', ?2, ?2 FROM n",
    )
    .bind(MORE_ROWS_THAN_ONE_ERASE_CHUNK)
    .bind(now_ms())
    .execute(&db.raw)
    .await
    .expect("viewer rows");

    let erased = db.erase(PlatformId::Twitch).await;

    assert_eq!(
        (
            erased.viewers,
            db.column("SELECT viewer_id FROM viewers").await.len()
        ),
        (MORE_ROWS_THAN_ONE_ERASE_CHUNK.unsigned_abs(), 0)
    );
}

#[tokio::test]
async fn erasing_any_platform_removes_every_provisional_user_global_and_keeps_id_keyed_ones() {
    for platform in PlatformId::ALL {
        let db = Db::open().await;
        db.user_global("", "login", true).await;
        for id_keyed in PlatformId::ALL {
            db.user_global(id_keyed.as_str(), "viewer", false).await;
        }

        db.erase(platform).await;

        assert_eq!(
            db.column("SELECT platform FROM user_globals").await,
            names(&[TWITCH, YOUTUBE, KICK]),
            "{platform:?}"
        );
    }
}

#[tokio::test]
async fn erasure_removes_provisional_aliases_scoped_to_the_platform_or_unscoped_and_keeps_the_rest()
{
    let db = Db::open().await;
    db.alias("twitch:login", true).await;
    db.alias("login", true).await;
    db.alias("other:login", true).await;
    db.alias("Twitch:Login", true).await;
    db.alias("youtube:login", true).await;
    db.alias("kick:login", true).await;
    db.alias("twitch:123", false).await;

    db.erase(PlatformId::Twitch).await;

    assert_eq!(
        db.column("SELECT alias_key FROM voice_aliases").await,
        names(&["youtube:login", "kick:login", "twitch:123"])
    );
}

#[tokio::test]
async fn erasure_removes_provisional_aliases_beyond_one_chunk() {
    let db = Db::open().await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
         INSERT INTO voice_aliases (id, alias_key, engine_id, voice_id, unmapped_since)
         SELECT 'alias-' || i, 'twitch:login-' || i, 'piper', 'voice', ?2 FROM n",
    )
    .bind(MORE_ROWS_THAN_ONE_ERASE_CHUNK)
    .bind(now_ms())
    .execute(&db.raw)
    .await
    .expect("alias rows");

    let erased = db.erase(PlatformId::Twitch).await;

    assert_eq!(
        (
            erased.provisional_voice_aliases,
            db.column("SELECT id FROM voice_aliases").await.len()
        ),
        (MORE_ROWS_THAN_ONE_ERASE_CHUNK.unsigned_abs(), 0)
    );
}
