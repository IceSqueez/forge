#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_storage::{
    CatalogRevision, DataProvider, MissedRunPolicy, RevisingScheduledRunRepo, RunRefusal,
    ScheduledRun, ScheduledRunId, ScheduledRunOutcome, ScheduledRunRepo, ScheduledRunSpec,
    ScheduledRunState, StorageError, StoreChange,
};
use forge_storage_sqlite::{
    MIGRATIONS, SqliteBackend, SqlitePools, SqliteScheduledRunRepo, apply_migrations, connect,
    connect_pools,
};
use forge_types::{ActionId, EventId, Variant};
use rstest::rstest;
use time::OffsetDateTime;

use crate::common;
use common::{MILLIS_PER_MINUTE, MILLIS_PER_SECOND, TEST_KEY, action_named, setup};

const BASE_UNIX_SECS: i64 = 1_791_115_200;

fn at_ms(offset_ms: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(BASE_UNIX_SECS).unwrap()
        + time::Duration::milliseconds(offset_ms)
}

fn at_min(offset_min: i64) -> OffsetDateTime {
    at_ms(offset_min * MILLIS_PER_MINUTE)
}

fn spec(target: ActionId, due_min: i64, key: Option<&str>) -> ScheduledRunSpec {
    ScheduledRunSpec {
        target_action_id: target,
        due_at: at_min(due_min),
        key: key.map(str::to_owned),
        missed_run_policy: MissedRunPolicy::RunLateOnce,
        args: BTreeMap::new(),
        scheduled_by_action: None,
        scheduled_by_run: None,
        trigger_event_id: None,
        replay: false,
        scheduled_at: at_min(0),
        label: "follow-up".to_owned(),
        data_origin: forge_types::DataOrigin::Local,
    }
}

async fn place(repo: &Arc<dyn ScheduledRunRepo>, spec: &ScheduledRunSpec) -> ScheduledRunId {
    repo.schedule(spec).await.unwrap().id
}

async fn fetch(repo: &Arc<dyn ScheduledRunRepo>, id: ScheduledRunId) -> ScheduledRun {
    repo.get(id).await.unwrap().expect("the run exists")
}

async fn pending_ids(repo: &Arc<dyn ScheduledRunRepo>) -> Vec<ScheduledRunId> {
    repo.list_pending()
        .await
        .unwrap()
        .into_iter()
        .map(|run| run.id)
        .collect()
}

async fn resolved(
    repo: &Arc<dyn ScheduledRunRepo>,
    outcome: ScheduledRunOutcome,
    resolved_ms: i64,
) -> ScheduledRunId {
    let id = place(repo, &spec(ActionId::new(), 1, None)).await;
    assert!(
        repo.settle(id, outcome, None, at_ms(resolved_ms))
            .await
            .unwrap()
    );
    id
}

#[derive(Clone, Copy, Debug)]
enum Resolution {
    Dispatched,
    Cancelled,
    Skipped,
    Failed,
}

async fn run_in(repo: &Arc<dyn ScheduledRunRepo>, resolution: Resolution) -> ScheduledRunId {
    match resolution {
        Resolution::Dispatched => {
            let id = place(repo, &spec(ActionId::new(), 1, None)).await;
            repo.claim(id, at_min(1)).await.unwrap();
            id
        }
        Resolution::Cancelled => {
            let id = place(repo, &spec(ActionId::new(), 1, None)).await;
            repo.cancel(id, at_min(1)).await.unwrap();
            id
        }
        Resolution::Skipped => resolved(repo, ScheduledRunOutcome::Skipped, 0).await,
        Resolution::Failed => resolved(repo, ScheduledRunOutcome::Failed, 0).await,
    }
}

async fn due_ids(repo: &Arc<dyn ScheduledRunRepo>, now: OffsetDateTime) -> Vec<ScheduledRunId> {
    repo.list_due(now)
        .await
        .unwrap()
        .into_iter()
        .map(|run| run.id)
        .collect()
}

fn every_variant_kind() -> BTreeMap<String, Variant> {
    let nested = BTreeMap::from([("inner".to_owned(), Variant::Int(-1))]);
    BTreeMap::from([
        ("int".to_owned(), Variant::Int(i64::MIN)),
        ("float".to_owned(), Variant::Float(-0.125)),
        ("bool".to_owned(), Variant::Bool(true)),
        ("string".to_owned(), Variant::String("привіт 🎉".to_owned())),
        (
            "datetime".to_owned(),
            Variant::Datetime(at_ms(0) + time::Duration::nanoseconds(123_456_789)),
        ),
        (
            "array".to_owned(),
            Variant::Array(vec![Variant::Int(1), Variant::String(String::new())]),
        ),
        ("object".to_owned(), Variant::Object(nested)),
    ])
}

async fn saved_actions(backend: &SqliteBackend) -> (ActionId, ActionId) {
    let queue_id = backend.queue_repo().list().await.unwrap()[0].id;
    let doomed = action_named("doomed", queue_id);
    let kept = action_named("kept", queue_id);
    backend.action_repo().save(&doomed).await.unwrap();
    backend.action_repo().save(&kept).await.unwrap();
    (doomed.id, kept.id)
}

fn whole_second(at: OffsetDateTime) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(at.unix_timestamp()).unwrap()
}

async fn migrated_pools() -> (SqlitePools, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let url = common::database_url(&dir);
    let pools = connect_pools(&url).await.unwrap();
    apply_migrations(pools.writer()).await.unwrap();
    (pools, dir)
}

const INSERT_ROW: &str = "INSERT INTO scheduled_runs (
        target_action_id, due_at, key, missed_policy, skip_late_ms, args,
        scheduled_at, label, state, resolved_at
    ) VALUES ('a', 0, ?, ?, ?, '{}', 0, 'l', ?, ?)";

async fn insert_raw(
    pools: &SqlitePools,
    key: Option<&str>,
    policy: &str,
    skip_late_ms: Option<i64>,
    state: &str,
    resolved_at: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(INSERT_ROW)
        .bind(key)
        .bind(policy)
        .bind(skip_late_ms)
        .bind(state)
        .bind(resolved_at)
        .execute(pools.writer())
        .await
        .map(|_| ())
}

const UNREADABLE: RunRefusal = RunRefusal::Unreadable;

async fn insert_unreadable(
    pools: &SqlitePools,
    due_at: OffsetDateTime,
    state: &str,
    resolved_at: Option<i64>,
) -> ScheduledRunId {
    let inserted = sqlx::query(
        "INSERT INTO scheduled_runs (
            target_action_id, due_at, missed_policy, args, scheduled_at, label, state, resolved_at
        ) VALUES ('not-an-action-id', ?, 'run_late_once', '{}', 0, 'l', ?, ?)",
    )
    .bind(due_at.unix_timestamp() * MILLIS_PER_SECOND)
    .bind(state)
    .bind(resolved_at)
    .execute(pools.writer())
    .await
    .unwrap();
    ScheduledRunId::new(inserted.last_insert_rowid())
}

struct UnreadableFixture {
    pools: SqlitePools,
    _dir: tempfile::TempDir,
    repo: Arc<dyn ScheduledRunRepo>,
    revision: CatalogRevision,
    due_unreadable: ScheduledRunId,
    future_unreadable: ScheduledRunId,
    dispatched_unreadable: ScheduledRunId,
    due_readable: ScheduledRunId,
}

async fn unreadable_fixture() -> UnreadableFixture {
    let (pools, dir) = migrated_pools().await;
    let revision = CatalogRevision::new();
    let repo = RevisingScheduledRunRepo::wrap(
        Arc::new(SqliteScheduledRunRepo::new(pools.clone())),
        revision.clone(),
    );
    let due_unreadable = insert_unreadable(&pools, at_min(-5), "pending", None).await;
    let future_unreadable = insert_unreadable(&pools, at_min(60), "pending", None).await;
    let dispatched_unreadable = insert_unreadable(&pools, at_min(-5), "dispatched", Some(1)).await;
    let due_readable = place(&repo, &spec(ActionId::new(), 1, None)).await;
    UnreadableFixture {
        pools,
        _dir: dir,
        repo,
        revision,
        due_unreadable,
        future_unreadable,
        dispatched_unreadable,
        due_readable,
    }
}

async fn raw_state(
    pools: &SqlitePools,
    id: ScheduledRunId,
) -> (String, Option<String>, Option<i64>) {
    sqlx::query_as("SELECT state, outcome_reason, resolved_at FROM scheduled_runs WHERE id = ?")
        .bind(id.get())
        .fetch_one(pools.reader())
        .await
        .unwrap()
}

const VERSION_BEFORE_SCHEDULED_RUN_REPLAY: i64 = 53;

mod schedule {
    use super::*;

    #[tokio::test]
    async fn supersedes_pending_run_with_same_key() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let first = place(&repo, &spec(target, 10, Some("vip:alice"))).await;
        let mut replacement = spec(target, 20, Some("vip:alice"));
        replacement.scheduled_at = at_min(5);

        let placement = repo.schedule(&replacement).await.unwrap();

        let old = fetch(&repo, first).await;
        assert_eq!(
            (
                placement.superseded,
                old.state,
                old.outcome_reason.map(RunRefusal::code),
                old.resolved_at,
                pending_ids(&repo).await,
            ),
            (
                Some(first),
                ScheduledRunState::Cancelled,
                Some("superseded"),
                Some(at_min(5)),
                vec![placement.id],
            )
        );
    }

    #[tokio::test]
    async fn ignores_key_held_only_by_resolved_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let claimed = place(&repo, &spec(target, 10, Some("vip:alice"))).await;
        repo.claim(claimed, at_min(10)).await.unwrap();

        let placement = repo
            .schedule(&spec(target, 20, Some("vip:alice")))
            .await
            .unwrap();

        assert_eq!(
            (placement.superseded, fetch(&repo, claimed).await.state),
            (None, ScheduledRunState::Dispatched)
        );
    }

    #[rstest]
    #[case::no_keys(None, None)]
    #[case::different_keys(Some("a"), Some("b"))]
    #[case::first_keyed(Some("a"), None)]
    #[case::second_keyed(None, Some("a"))]
    #[tokio::test]
    async fn keeps_both_runs_without_shared_key(
        #[case] first_key: Option<&str>,
        #[case] second_key: Option<&str>,
    ) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        place(&repo, &spec(target, 10, first_key)).await;

        let placement = repo.schedule(&spec(target, 10, second_key)).await.unwrap();

        assert_eq!(
            (placement.superseded, repo.count_pending().await.unwrap()),
            (None, 2)
        );
    }

    fn oversized_skip_threshold(target: ActionId) -> ScheduledRunSpec {
        let mut oversized = spec(target, 20, Some("vip:alice"));
        oversized.missed_run_policy = MissedRunPolicy::SkipIfLateBy(Duration::MAX);
        oversized
    }

    #[tokio::test]
    async fn rejects_oversized_skip_threshold() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();

        let result = repo
            .schedule(&oversized_skip_threshold(ActionId::new()))
            .await;

        assert!(
            matches!(
                &result,
                Err(StorageError::ValidationFailed { field, .. }) if field == "missed_run_policy"
            ),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn rejected_schedule_keeps_keyed_pending_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let held = place(&repo, &spec(target, 10, Some("vip:alice"))).await;

        repo.schedule(&oversized_skip_threshold(target))
            .await
            .unwrap_err();

        assert_eq!(pending_ids(&repo).await, vec![held]);
    }

    fn non_finite_argument() -> ScheduledRunSpec {
        let mut poisoned = spec(ActionId::new(), 2, None);
        poisoned.args = BTreeMap::from([("ratio".to_owned(), Variant::Float(f64::NAN))]);
        poisoned
    }

    #[tokio::test]
    async fn rejects_non_finite_float_argument() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();

        let scheduled = repo.schedule(&non_finite_argument()).await;

        assert!(matches!(
            scheduled,
            Err(StorageError::ValidationFailed { field, .. }) if field == "args"
        ));
    }

    #[tokio::test]
    async fn rejected_argument_keeps_pending_list_readable() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let healthy = place(&repo, &spec(ActionId::new(), 1, None)).await;

        repo.schedule(&non_finite_argument()).await.unwrap_err();

        assert_eq!(pending_ids(&repo).await, vec![healthy]);
    }

    fn full_spec() -> ScheduledRunSpec {
        ScheduledRunSpec {
            target_action_id: ActionId::new(),
            due_at: at_ms(86_400_123),
            key: Some("vip:алиса".to_owned()),
            missed_run_policy: MissedRunPolicy::SkipIfLateBy(Duration::from_millis(90_123)),
            args: every_variant_kind(),
            scheduled_by_action: Some(ActionId::new()),
            scheduled_by_run: Some(EventId::new()),
            trigger_event_id: Some(EventId::new()),
            replay: true,
            scheduled_at: at_ms(7),
            label: "Remove VIP from алиса".to_owned(),
            data_origin: forge_types::DataOrigin::Platform(forge_types::PlatformId::Kick),
        }
    }

    fn zero_skip_threshold() -> ScheduledRunSpec {
        let mut zero_threshold = spec(ActionId::new(), 1, None);
        zero_threshold.missed_run_policy = MissedRunPolicy::SkipIfLateBy(Duration::ZERO);
        zero_threshold
    }

    #[rstest]
    #[case::full(full_spec())]
    #[case::minimal(spec(ActionId::new(), 1, None))]
    #[case::zero_skip_threshold(zero_skip_threshold())]
    #[tokio::test]
    async fn round_trips_spec(#[case] spec: ScheduledRunSpec) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();

        let id = place(&repo, &spec).await;

        assert_eq!(
            fetch(&repo, id).await,
            ScheduledRun {
                id,
                spec,
                state: ScheduledRunState::Pending,
                outcome_reason: None,
                resolved_at: None,
            }
        );
    }
}

mod claim {
    use super::*;

    #[tokio::test]
    async fn concurrent_claims_have_one_winner() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 10, None)).await;

        let (left, right) = tokio::join!(repo.claim(id, at_min(10)), repo.claim(id, at_min(10)));

        let winners = [left.unwrap(), right.unwrap()]
            .into_iter()
            .flatten()
            .map(|run| (run.id, run.state, run.resolved_at))
            .collect::<Vec<_>>();
        assert_eq!(
            winners,
            vec![(id, ScheduledRunState::Dispatched, Some(at_min(10)))]
        );
    }

    #[tokio::test]
    async fn accepts_run_before_due() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 60, None)).await;

        let claimed = repo.claim(id, at_min(1)).await.unwrap();

        assert_eq!(
            claimed.map(|run| run.state),
            Some(ScheduledRunState::Dispatched)
        );
    }

    #[rstest]
    #[case::dispatched(Resolution::Dispatched)]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::skipped(Resolution::Skipped)]
    #[tokio::test]
    async fn returns_none_for_resolved_run(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;

        assert_eq!(repo.claim(id, at_min(30)).await.unwrap(), None);
    }

    #[rstest]
    #[case::dispatched(Resolution::Dispatched)]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::skipped(Resolution::Skipped)]
    #[tokio::test]
    async fn leaves_resolved_run_unchanged(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;
        let before = fetch(&repo, id).await;

        repo.claim(id, at_min(30)).await.unwrap();

        assert_eq!(fetch(&repo, id).await, before);
    }

    #[tokio::test]
    async fn errors_on_unreadable_run() {
        let fixture = unreadable_fixture().await;

        let claimed = fixture.repo.claim(fixture.due_unreadable, at_min(10)).await;

        assert!(claimed.is_err());
    }

    #[tokio::test]
    async fn leaves_unreadable_run_pending() {
        let fixture = unreadable_fixture().await;

        fixture
            .repo
            .claim(fixture.due_unreadable, at_min(10))
            .await
            .unwrap_err();

        assert_eq!(
            raw_state(&fixture.pools, fixture.due_unreadable).await,
            ("pending".to_owned(), None, None)
        );
    }
}

mod list_pending {
    use super::*;

    #[tokio::test]
    async fn orders_by_due_then_insertion() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let late = place(&repo, &spec(target, 30, None)).await;
        let tie_first = place(&repo, &spec(target, 10, None)).await;
        let middle = place(&repo, &spec(target, 20, None)).await;
        let tie_second = place(&repo, &spec(target, 10, None)).await;

        assert_eq!(
            pending_ids(&repo).await,
            vec![tie_first, tie_second, middle, late]
        );
    }

    #[tokio::test]
    async fn excludes_resolved_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let kept = place(&repo, &spec(target, 10, None)).await;
        let gone = place(&repo, &spec(target, 5, None)).await;
        repo.cancel(gone, at_min(1)).await.unwrap();

        assert_eq!(pending_ids(&repo).await, vec![kept]);
    }
}

mod list_due {
    use super::*;

    #[rstest]
    #[case::one_ms_before_due(999, false)]
    #[case::exactly_due(1_000, true)]
    #[tokio::test]
    async fn includes_run_from_its_due_instant(#[case] now_ms: i64, #[case] included: bool) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let mut on_time = spec(target, 0, None);
        on_time.due_at = at_ms(1_000);
        let mut one_ms_later = spec(target, 0, None);
        one_ms_later.due_at = at_ms(1_001);
        let on_time = place(&repo, &on_time).await;
        place(&repo, &one_ms_later).await;

        let expected = if included { vec![on_time] } else { vec![] };
        assert_eq!(due_ids(&repo, at_ms(now_ms)).await, expected);
    }

    #[tokio::test]
    async fn excludes_resolved_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let claimed = place(&repo, &spec(ActionId::new(), 1, None)).await;
        repo.claim(claimed, at_min(1)).await.unwrap();
        let pending = place(&repo, &spec(ActionId::new(), 2, None)).await;

        assert_eq!(due_ids(&repo, at_min(5)).await, vec![pending]);
    }
}

mod next_due {
    use super::*;

    #[tokio::test]
    async fn returns_none_without_pending_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let claimed = place(&repo, &spec(ActionId::new(), 1, None)).await;
        repo.claim(claimed, at_min(1)).await.unwrap();

        assert_eq!(repo.next_due().await.unwrap(), None);
    }

    #[tokio::test]
    async fn returns_earliest_pending_due_time() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let earliest = place(&repo, &spec(target, 1, None)).await;
        repo.cancel(earliest, at_min(0)).await.unwrap();
        place(&repo, &spec(target, 30, None)).await;
        place(&repo, &spec(target, 15, None)).await;

        assert_eq!(repo.next_due().await.unwrap(), Some(at_min(15)));
    }

    #[tokio::test]
    async fn skips_failed_unreadable_run() {
        let fixture = unreadable_fixture().await;
        assert_eq!(fixture.repo.next_due().await.unwrap(), Some(at_min(-5)));

        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert_eq!(fixture.repo.next_due().await.unwrap(), Some(at_min(1)));
    }
}

mod cancel {
    use super::*;

    #[tokio::test]
    async fn resolves_pending_run_as_cancelled() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 10, None)).await;

        let cancelled = repo.cancel(id, at_min(3)).await.unwrap();

        let run = fetch(&repo, id).await;
        assert_eq!(
            (
                cancelled,
                run.state,
                run.outcome_reason.map(RunRefusal::code),
                run.resolved_at
            ),
            (
                true,
                ScheduledRunState::Cancelled,
                Some("cancelled"),
                Some(at_min(3))
            )
        );
    }

    #[rstest]
    #[case::dispatched(Resolution::Dispatched)]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::failed(Resolution::Failed)]
    #[tokio::test]
    async fn returns_false_for_resolved_run(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;

        assert!(!repo.cancel(id, at_min(30)).await.unwrap());
    }

    #[rstest]
    #[case::dispatched(Resolution::Dispatched)]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::failed(Resolution::Failed)]
    #[tokio::test]
    async fn leaves_resolved_run_unchanged(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;
        let before = fetch(&repo, id).await;

        repo.cancel(id, at_min(30)).await.unwrap();

        assert_eq!(fetch(&repo, id).await, before);
    }
}

mod cancel_by_key {
    use super::*;

    async fn keyed_runs(repo: &Arc<dyn ScheduledRunRepo>) -> (ScheduledRunId, ScheduledRunId) {
        let target = ActionId::new();
        let dispatched = place(repo, &spec(target, 1, Some("vip:alice"))).await;
        repo.claim(dispatched, at_min(1)).await.unwrap();
        let pending = place(repo, &spec(target, 10, Some("vip:alice"))).await;
        (dispatched, pending)
    }

    #[tokio::test]
    async fn cancels_pending_run_holding_key() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (_, pending) = keyed_runs(&repo).await;

        let cancelled = repo.cancel_by_key("vip:alice", at_min(2)).await.unwrap();

        assert_eq!(
            (cancelled, fetch(&repo, pending).await.state),
            (true, ScheduledRunState::Cancelled)
        );
    }

    #[tokio::test]
    async fn keeps_resolved_run_holding_key() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (dispatched, _) = keyed_runs(&repo).await;

        repo.cancel_by_key("vip:alice", at_min(2)).await.unwrap();

        assert_eq!(
            fetch(&repo, dispatched).await.state,
            ScheduledRunState::Dispatched
        );
    }

    #[rstest]
    #[case::key_held_only_by_resolved_run("vip:alice")]
    #[case::empty_key("")]
    #[tokio::test]
    async fn returns_false_when_no_pending_run_holds_key(#[case] key: &str) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let dispatched = place(&repo, &spec(target, 1, Some("vip:alice"))).await;
        repo.claim(dispatched, at_min(1)).await.unwrap();

        assert!(!repo.cancel_by_key(key, at_min(2)).await.unwrap());
    }

    #[tokio::test]
    async fn empty_key_spares_unkeyed_pending_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let unkeyed = place(&repo, &spec(ActionId::new(), 10, None)).await;

        repo.cancel_by_key("", at_min(2)).await.unwrap();

        assert_eq!(pending_ids(&repo).await, vec![unkeyed]);
    }
}

mod settle {
    use super::*;

    #[rstest]
    #[case::skipped(ScheduledRunOutcome::Skipped, ScheduledRunState::Skipped)]
    #[case::failed(ScheduledRunOutcome::Failed, ScheduledRunState::Failed)]
    #[tokio::test]
    async fn records_outcome_with_reason(
        #[case] outcome: ScheduledRunOutcome,
        #[case] state: ScheduledRunState,
        #[values(None, Some(RunRefusal::ActionDisabled))] reason: Option<RunRefusal>,
    ) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 1, None)).await;

        let settled = repo.settle(id, outcome, reason, at_min(7)).await.unwrap();

        let run = fetch(&repo, id).await;
        assert_eq!(
            (settled, run.state, run.outcome_reason, run.resolved_at),
            (true, state, reason, Some(at_min(7)))
        );
    }

    #[tokio::test]
    async fn fails_claimed_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 1, None)).await;
        repo.claim(id, at_min(1)).await.unwrap();

        let settled = repo
            .settle(
                id,
                ScheduledRunOutcome::Failed,
                Some(RunRefusal::QueueOverflow),
                at_min(2),
            )
            .await
            .unwrap();

        let run = fetch(&repo, id).await;
        assert_eq!(
            (settled, run.state, run.outcome_reason.map(RunRefusal::code)),
            (
                true,
                ScheduledRunState::Failed,
                Some("queue_pending_overflow")
            )
        );
    }

    async fn settle_as_missed(repo: &Arc<dyn ScheduledRunRepo>, id: ScheduledRunId) -> bool {
        repo.settle(
            id,
            ScheduledRunOutcome::Failed,
            Some(RunRefusal::Missed),
            at_min(9),
        )
        .await
        .unwrap()
    }

    #[rstest]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::skipped(Resolution::Skipped)]
    #[case::failed(Resolution::Failed)]
    #[tokio::test]
    async fn returns_false_for_terminal_run(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;

        assert!(!settle_as_missed(&repo, id).await);
    }

    #[rstest]
    #[case::cancelled(Resolution::Cancelled)]
    #[case::skipped(Resolution::Skipped)]
    #[case::failed(Resolution::Failed)]
    #[tokio::test]
    async fn leaves_terminal_run_unchanged(#[case] resolution: Resolution) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = run_in(&repo, resolution).await;
        let before = fetch(&repo, id).await;

        settle_as_missed(&repo, id).await;

        assert_eq!(fetch(&repo, id).await, before);
    }
}

mod count_pending {
    use super::*;

    #[derive(Clone, Copy)]
    enum Target {
        Busy,
        Quiet,
        Unknown,
    }

    async fn runs_for_two_targets(repo: &Arc<dyn ScheduledRunRepo>) -> (ActionId, ActionId) {
        let busy = ActionId::new();
        let quiet = ActionId::new();
        place(repo, &spec(busy, 1, None)).await;
        place(repo, &spec(busy, 2, None)).await;
        let cancelled = place(repo, &spec(busy, 3, None)).await;
        repo.cancel(cancelled, at_min(0)).await.unwrap();
        place(repo, &spec(quiet, 1, None)).await;
        (busy, quiet)
    }

    #[tokio::test]
    async fn counts_only_pending_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        runs_for_two_targets(&repo).await;

        assert_eq!(repo.count_pending().await.unwrap(), 3);
    }

    #[rstest]
    #[case::busy(Target::Busy, 2)]
    #[case::quiet(Target::Quiet, 1)]
    #[case::unknown(Target::Unknown, 0)]
    #[tokio::test]
    async fn for_action_counts_only_its_pending_runs(
        #[case] target: Target,
        #[case] expected: u64,
    ) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (busy, quiet) = runs_for_two_targets(&repo).await;
        let action = match target {
            Target::Busy => busy,
            Target::Quiet => quiet,
            Target::Unknown => ActionId::new(),
        };

        assert_eq!(
            repo.count_pending_for_action(action).await.unwrap(),
            expected
        );
    }
}

mod list_recent_resolved {
    use super::*;

    #[rstest]
    #[case::zero(0, &[])]
    #[case::three(3, &[3, 1, 2])]
    #[case::unbounded(usize::MAX, &[3, 1, 2, 0])]
    #[tokio::test]
    async fn lists_newest_resolution_first_within_limit(
        #[case] limit: usize,
        #[case] expected: &[usize],
    ) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let runs = [
            resolved(&repo, ScheduledRunOutcome::Failed, 1_000).await,
            resolved(&repo, ScheduledRunOutcome::Skipped, 3_000).await,
            resolved(&repo, ScheduledRunOutcome::Failed, 2_000).await,
            resolved(&repo, ScheduledRunOutcome::Skipped, 3_000).await,
        ];
        place(&repo, &spec(ActionId::new(), 1, None)).await;

        let listed: Vec<_> = repo
            .list_recent_resolved(limit)
            .await
            .unwrap()
            .into_iter()
            .map(|run| run.id)
            .collect();

        assert_eq!(
            listed,
            expected
                .iter()
                .map(|&index| runs[index])
                .collect::<Vec<_>>()
        );
    }
}

mod prune {
    use super::*;

    async fn runs_around_cutoff(repo: &Arc<dyn ScheduledRunRepo>) -> [ScheduledRunId; 4] {
        let before = resolved(repo, ScheduledRunOutcome::Failed, 4_999).await;
        let on_cutoff = resolved(repo, ScheduledRunOutcome::Skipped, 5_000).await;
        let after = resolved(repo, ScheduledRunOutcome::Failed, 5_001).await;
        let mut long_overdue = spec(ActionId::new(), 0, None);
        long_overdue.due_at = at_ms(-1_000_000);
        long_overdue.scheduled_at = at_ms(-2_000_000);
        let pending = place(repo, &long_overdue).await;
        [before, on_cutoff, after, pending]
    }

    #[rstest]
    #[case::resolved_before_cutoff(0, false)]
    #[case::resolved_on_cutoff(1, true)]
    #[case::resolved_after_cutoff(2, true)]
    #[case::overdue_pending(3, true)]
    #[tokio::test]
    async fn removes_only_resolved_runs_before_cutoff(#[case] run: usize, #[case] kept: bool) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let runs = runs_around_cutoff(&repo).await;

        repo.prune_resolved_before(at_ms(5_000), u32::MAX)
            .await
            .unwrap();

        assert_eq!(repo.get(runs[run]).await.unwrap().is_some(), kept);
    }

    #[tokio::test]
    async fn reports_pruned_row_count() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        runs_around_cutoff(&repo).await;

        let pruned = repo
            .prune_resolved_before(at_ms(5_000), u32::MAX)
            .await
            .unwrap();

        assert_eq!(pruned, 1);
    }
}

mod action_delete {
    use super::*;

    #[tokio::test]
    async fn drops_pending_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (doomed, _) = saved_actions(&backend).await;
        let pending = place(&repo, &spec(doomed, 10, Some("vip:alice"))).await;

        backend
            .commit_changes(&[StoreChange::DeleteAction(doomed)])
            .await
            .unwrap();

        assert_eq!(repo.get(pending).await.unwrap(), None);
    }

    #[tokio::test]
    async fn keeps_resolved_runs() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (doomed, _) = saved_actions(&backend).await;
        let dispatched = place(&repo, &spec(doomed, 1, None)).await;
        repo.claim(dispatched, at_min(1)).await.unwrap();

        backend
            .commit_changes(&[StoreChange::DeleteAction(doomed)])
            .await
            .unwrap();

        assert_eq!(
            fetch(&repo, dispatched).await.state,
            ScheduledRunState::Dispatched
        );
    }

    #[tokio::test]
    async fn keeps_pending_runs_of_other_actions() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (doomed, kept) = saved_actions(&backend).await;
        place(&repo, &spec(doomed, 10, None)).await;
        let kept_pending = place(&repo, &spec(kept, 10, None)).await;

        backend
            .commit_changes(&[StoreChange::DeleteAction(doomed)])
            .await
            .unwrap();

        assert_eq!(pending_ids(&repo).await, vec![kept_pending]);
    }

    #[tokio::test]
    async fn keeps_runs_cancelled_by_archive() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        let run = place(&repo, &spec(archived, 10, None)).await;
        assert!(backend.action_repo().archive(archived).await.unwrap());

        backend
            .commit_changes(&[StoreChange::DeleteAction(archived)])
            .await
            .unwrap();

        assert_eq!(
            fetch(&repo, run).await.outcome_reason.map(RunRefusal::code),
            Some("action_removed")
        );
    }
}

mod action_archive {
    use super::*;

    #[rstest]
    #[case::keyed(Some("vip:alice"))]
    #[case::unkeyed(None)]
    #[tokio::test]
    async fn cancels_pending_run_as_action_removed_at_archive_time(#[case] key: Option<&str>) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        let id = place(&repo, &spec(archived, 10, key)).await;
        let before = whole_second(OffsetDateTime::now_utc());

        assert!(backend.action_repo().archive(archived).await.unwrap());

        let after = OffsetDateTime::now_utc();
        let run = fetch(&repo, id).await;
        let resolved_at = run
            .resolved_at
            .expect("a cancelled run carries its resolution time");
        assert_eq!(
            (
                run.state,
                run.outcome_reason.map(RunRefusal::code),
                (before..=after).contains(&resolved_at),
            ),
            (ScheduledRunState::Cancelled, Some("action_removed"), true)
        );
    }

    #[tokio::test]
    async fn keeps_dispatched_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        let dispatched = place(&repo, &spec(archived, 1, None)).await;
        repo.claim(dispatched, at_min(1)).await.unwrap();

        assert!(backend.action_repo().archive(archived).await.unwrap());

        let run = fetch(&repo, dispatched).await;
        assert_eq!(
            (run.state, run.resolved_at),
            (ScheduledRunState::Dispatched, Some(at_min(1)))
        );
    }

    #[tokio::test]
    async fn keeps_cancelled_run_reason() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        let cancelled = place(&repo, &spec(archived, 10, None)).await;
        repo.cancel(cancelled, at_min(2)).await.unwrap();

        assert!(backend.action_repo().archive(archived).await.unwrap());

        let run = fetch(&repo, cancelled).await;
        assert_eq!(
            (run.outcome_reason.map(RunRefusal::code), run.resolved_at),
            (Some("cancelled"), Some(at_min(2)))
        );
    }

    #[tokio::test]
    async fn keeps_pending_runs_of_other_actions() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, kept) = saved_actions(&backend).await;
        place(&repo, &spec(archived, 10, None)).await;
        let kept_pending = place(&repo, &spec(kept, 10, None)).await;

        assert!(backend.action_repo().archive(archived).await.unwrap());

        assert_eq!(pending_ids(&repo).await, vec![kept_pending]);
    }

    #[tokio::test]
    async fn rearchive_keeps_new_pending_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        assert!(backend.action_repo().archive(archived).await.unwrap());
        let pending = place(&repo, &spec(archived, 10, None)).await;

        backend.action_repo().archive(archived).await.unwrap();

        assert_eq!(
            fetch(&repo, pending).await.state,
            ScheduledRunState::Pending
        );
    }

    #[tokio::test]
    async fn missing_action_keeps_its_pending_run() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let missing = ActionId::new();
        let pending = place(&repo, &spec(missing, 10, None)).await;

        backend.action_repo().archive(missing).await.unwrap();

        assert_eq!(
            fetch(&repo, pending).await.state,
            ScheduledRunState::Pending
        );
    }

    #[derive(Clone, Copy)]
    enum Archived {
        Missing,
        WithoutRuns,
        WithRuns,
    }

    #[rstest]
    #[case::missing_action_with_pending_run(Archived::Missing, false)]
    #[case::action_without_pending_runs(Archived::WithoutRuns, false)]
    #[case::action_with_pending_run(Archived::WithRuns, true)]
    #[tokio::test]
    async fn advances_schedule_revision_only_when_pending_run_cancelled(
        #[case] archived: Archived,
        #[case] advances: bool,
    ) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (with_runs, without_runs) = saved_actions(&backend).await;
        let missing = ActionId::new();
        place(&repo, &spec(with_runs, 10, None)).await;
        place(&repo, &spec(missing, 10, None)).await;
        let target = match archived {
            Archived::Missing => missing,
            Archived::WithoutRuns => without_runs,
            Archived::WithRuns => with_runs,
        };
        let revision = backend.scheduled_run_revision();
        let before = revision.current();

        backend.action_repo().archive(target).await.unwrap();

        assert_eq!(revision.current() > before, advances);
    }

    #[tokio::test]
    async fn rearchive_keeps_schedule_revision() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        place(&repo, &spec(archived, 10, None)).await;
        backend.action_repo().archive(archived).await.unwrap();
        let revision = backend.scheduled_run_revision();
        let before = revision.current();

        backend.action_repo().archive(archived).await.unwrap();

        assert_eq!(revision.current(), before);
    }
}

mod action_restore {
    use super::*;

    #[tokio::test]
    async fn keeps_runs_cancelled() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let (archived, _) = saved_actions(&backend).await;
        let run = place(&repo, &spec(archived, 10, None)).await;
        assert!(backend.action_repo().archive(archived).await.unwrap());

        assert!(backend.action_repo().restore(archived).await.unwrap());

        assert_eq!(fetch(&repo, run).await.state, ScheduledRunState::Cancelled);
    }
}

mod revisions {
    use super::*;

    async fn moved_revisions<T, E: std::fmt::Debug>(
        backend: &SqliteBackend,
        op: impl std::future::Future<Output = Result<T, E>>,
    ) -> (bool, bool) {
        let schedule = backend.scheduled_run_revision();
        let catalog = backend.catalog_revision();
        let before = (schedule.current(), catalog.current());
        op.await.expect("operation succeeds");
        (schedule.current() > before.0, catalog.current() != before.1)
    }

    const SCHEDULE_ONLY: (bool, bool) = (true, false);
    const NEITHER: (bool, bool) = (false, false);

    #[tokio::test]
    async fn schedule_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();

        let moved =
            moved_revisions(&backend, repo.schedule(&spec(ActionId::new(), 10, None))).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn replacing_schedule_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let keyed = spec(ActionId::new(), 10, Some("vip:alice"));
        place(&repo, &keyed).await;

        let moved = moved_revisions(&backend, repo.schedule(&keyed)).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn cancel_by_key_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        place(&repo, &spec(ActionId::new(), 10, Some("vip:alice"))).await;

        let moved = moved_revisions(&backend, repo.cancel_by_key("vip:alice", at_min(1))).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn claim_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 10, None)).await;

        let moved = moved_revisions(&backend, repo.claim(id, at_min(1))).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn settle_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 10, None)).await;
        repo.claim(id, at_min(1)).await.unwrap();

        let moved = moved_revisions(
            &backend,
            repo.settle(id, ScheduledRunOutcome::Failed, None, at_min(2)),
        )
        .await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn cancel_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let id = place(&repo, &spec(ActionId::new(), 10, None)).await;

        let moved = moved_revisions(&backend, repo.cancel(id, at_min(1))).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[tokio::test]
    async fn prune_advances_schedule_revision_only() {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        resolved(&repo, ScheduledRunOutcome::Failed, 0).await;

        let moved =
            moved_revisions(&backend, repo.prune_resolved_before(at_min(60), u32::MAX)).await;

        assert_eq!(moved, SCHEDULE_ONLY);
    }

    #[derive(Clone, Copy)]
    enum Read {
        Get,
        ListPending,
        ListDue,
        NextDue,
        ListRecentResolved,
        CountPending,
        CountPendingForAction,
    }

    async fn perform(
        repo: &Arc<dyn ScheduledRunRepo>,
        read: Read,
        id: ScheduledRunId,
        target: ActionId,
    ) -> Result<(), StorageError> {
        match read {
            Read::Get => repo.get(id).await.map(drop),
            Read::ListPending => repo.list_pending().await.map(drop),
            Read::ListDue => repo.list_due(at_min(60)).await.map(drop),
            Read::NextDue => repo.next_due().await.map(drop),
            Read::ListRecentResolved => repo.list_recent_resolved(10).await.map(drop),
            Read::CountPending => repo.count_pending().await.map(drop),
            Read::CountPendingForAction => repo.count_pending_for_action(target).await.map(drop),
        }
    }

    #[rstest]
    #[case::get(Read::Get)]
    #[case::list_pending(Read::ListPending)]
    #[case::list_due(Read::ListDue)]
    #[case::next_due(Read::NextDue)]
    #[case::list_recent_resolved(Read::ListRecentResolved)]
    #[case::count_pending(Read::CountPending)]
    #[case::count_pending_for_action(Read::CountPendingForAction)]
    #[tokio::test]
    async fn read_keeps_both_revisions(#[case] read: Read) {
        let backend = setup().await;
        let repo = backend.scheduled_run_repo();
        let target = ActionId::new();
        let id = place(&repo, &spec(target, 10, None)).await;

        let moved = moved_revisions(&backend, perform(&repo, read, id, target)).await;

        assert_eq!(moved, NEITHER);
    }

    #[tokio::test]
    async fn failing_unreadable_run_advances_schedule_revision() {
        let fixture = unreadable_fixture().await;
        let before = fixture.revision.current();

        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert!(fixture.revision.current() > before);
    }

    #[tokio::test]
    async fn failing_nothing_unreadable_keeps_schedule_revision() {
        let fixture = unreadable_fixture().await;
        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();
        let before = fixture.revision.current();

        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert_eq!(fixture.revision.current(), before);
    }
}

mod fail_unreadable_due {
    use super::*;

    #[tokio::test]
    async fn returns_only_due_pending_undecodable_rows() {
        let fixture = unreadable_fixture().await;

        let failed = fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert_eq!(failed, vec![fixture.due_unreadable]);
    }

    #[tokio::test]
    async fn records_reason_with_resolution_time() {
        let fixture = unreadable_fixture().await;

        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert_eq!(
            raw_state(&fixture.pools, fixture.due_unreadable).await,
            (
                "failed".to_owned(),
                Some(UNREADABLE.code().to_owned()),
                Some(at_min(10).unix_timestamp() * MILLIS_PER_SECOND)
            )
        );
    }

    #[derive(Clone, Copy)]
    enum Other {
        FutureUnreadable,
        DispatchedUnreadable,
        DueReadable,
    }

    #[rstest]
    #[case::future_unreadable(Other::FutureUnreadable, "pending")]
    #[case::dispatched_unreadable(Other::DispatchedUnreadable, "dispatched")]
    #[case::due_readable(Other::DueReadable, "pending")]
    #[tokio::test]
    async fn keeps_state_of_other_rows(#[case] other: Other, #[case] state: &str) {
        let fixture = unreadable_fixture().await;
        let id = match other {
            Other::FutureUnreadable => fixture.future_unreadable,
            Other::DispatchedUnreadable => fixture.dispatched_unreadable,
            Other::DueReadable => fixture.due_readable,
        };

        fixture
            .repo
            .fail_unreadable_due(at_min(10), UNREADABLE)
            .await
            .unwrap();

        assert_eq!(raw_state(&fixture.pools, id).await.0, state);
    }
}

mod schema {
    use super::*;

    #[tokio::test]
    async fn accepts_consistent_pending_row() {
        let (pools, _dir) = migrated_pools().await;

        let inserted = insert_raw(&pools, None, "run_late_once", None, "pending", None).await;

        assert!(inserted.is_ok(), "{inserted:?}");
    }

    #[rstest]
    #[case::pending_with_resolution_time("run_late_once", None, "pending", Some(1))]
    #[case::resolved_without_resolution_time("run_late_once", None, "dispatched", None)]
    #[case::skip_policy_without_threshold("skip_if_late_by", None, "pending", None)]
    #[case::run_late_policy_with_threshold("run_late_once", Some(5), "pending", None)]
    #[case::unknown_policy("run_later", None, "pending", None)]
    #[case::unknown_state("run_late_once", None, "running", Some(1))]
    #[tokio::test]
    async fn rejects_inconsistent_row(
        #[case] policy: &str,
        #[case] skip_late_ms: Option<i64>,
        #[case] state: &str,
        #[case] resolved_at: Option<i64>,
    ) {
        let (pools, _dir) = migrated_pools().await;

        let inserted = insert_raw(&pools, None, policy, skip_late_ms, state, resolved_at).await;

        assert!(inserted.is_err());
    }

    #[tokio::test]
    async fn rejects_second_pending_row_per_key() {
        let (pools, _dir) = migrated_pools().await;
        insert_raw(&pools, Some("k"), "run_late_once", None, "pending", None)
            .await
            .unwrap();

        let second = insert_raw(&pools, Some("k"), "run_late_once", None, "pending", None).await;

        assert!(second.is_err());
    }

    #[tokio::test]
    async fn allows_many_resolved_rows_per_key() {
        let (pools, _dir) = migrated_pools().await;
        insert_raw(
            &pools,
            Some("k"),
            "run_late_once",
            None,
            "dispatched",
            Some(1),
        )
        .await
        .unwrap();

        let second = insert_raw(
            &pools,
            Some("k"),
            "run_late_once",
            None,
            "cancelled",
            Some(1),
        )
        .await;

        assert!(second.is_ok(), "{second:?}");
    }

    #[tokio::test]
    async fn allows_pending_row_beside_resolved_one_with_same_key() {
        let (pools, _dir) = migrated_pools().await;
        insert_raw(
            &pools,
            Some("k"),
            "run_late_once",
            None,
            "dispatched",
            Some(1),
        )
        .await
        .unwrap();

        let pending = insert_raw(&pools, Some("k"), "run_late_once", None, "pending", None).await;

        assert!(pending.is_ok(), "{pending:?}");
    }
}

mod migrations {
    use super::*;

    #[tokio::test]
    async fn pre_replay_run_reads_back_as_not_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let url = common::database_url(&dir);
        let pool = connect(&url).await.unwrap();
        MIGRATIONS
            .run_to(VERSION_BEFORE_SCHEDULED_RUN_REPLAY, &pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO scheduled_runs (target_action_id, due_at, missed_policy, args, scheduled_at, label)
             VALUES (?, ?, 'run_late_once', '{}', ?, 'legacy')",
        )
        .bind(ActionId::new().to_string())
        .bind(at_min(1).unix_timestamp() * MILLIS_PER_SECOND)
        .bind(at_min(0).unix_timestamp() * MILLIS_PER_SECOND)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let backend = common::sandboxed_backend_at(&url, TEST_KEY).await;
        let replay_marks: Vec<bool> = backend
            .scheduled_run_repo()
            .list_pending()
            .await
            .unwrap()
            .into_iter()
            .map(|run| run.spec.replay)
            .collect();

        assert_eq!(replay_marks, vec![false]);
    }
}
