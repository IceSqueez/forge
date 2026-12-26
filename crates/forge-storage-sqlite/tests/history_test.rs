#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::{ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome};
use std::collections::BTreeMap;
use time::OffsetDateTime;

use crate::common;
use common::setup;

fn make_ctx(action_id: ActionId, event_id: EventId) -> ExecutionContext {
    ExecutionContext {
        action_id,
        metadata: ExecutionMetadata::Trigger {
            event_id,
            trigger_kind: None,
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at: OffsetDateTime::now_utc(),
        completed_at: Some(OffsetDateTime::now_utc()),
        telemetry: vec![],
        outcome: ExecutionOutcome::Success,
        data_origin: forge_types::DataOrigin::Unattributed,
    }
}

#[tokio::test]
async fn save_then_recent_for_action_roundtrips() {
    let backend = setup().await;
    let action_id = ActionId::new();
    let event_id = EventId::new();
    let ctx = make_ctx(action_id, event_id);

    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&ctx))
        .await
        .expect("save");

    let records = backend
        .history_repo()
        .recent_for_action(action_id, 10)
        .await
        .expect("recent_for_action");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].action_id, action_id);
    assert!(
        matches!(&records[0].metadata, ExecutionMetadata::Trigger { event_id: eid, .. } if *eid == event_id)
    );
    assert_eq!(records[0].outcome, ExecutionOutcome::Success);
}

#[tokio::test]
async fn recent_for_action_returns_empty_for_unknown_action() {
    let backend = setup().await;
    let records = backend
        .history_repo()
        .recent_for_action(ActionId::new(), 10)
        .await
        .expect("recent_for_action");
    assert!(records.is_empty());
}

#[tokio::test]
async fn recent_for_action_keeps_the_newest_runs_newest_first() {
    let backend = setup().await;
    let action_id = ActionId::new();
    let base = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("a valid instant");
    let mut saved = Vec::new();
    for hour in [2, 0, 4, 1, 3] {
        let mut ctx = make_ctx(action_id, EventId::new());
        ctx.started_at = base + time::Duration::hours(hour);
        backend
            .history_repo()
            .save_batch(std::slice::from_ref(&ctx))
            .await
            .expect("save");
        saved.push((hour, ctx.metadata.clone()));
    }
    saved.sort_by_key(|(hour, _)| std::cmp::Reverse(*hour));
    let expected: Vec<_> = saved.into_iter().take(3).map(|(_, meta)| meta).collect();

    let records = backend
        .history_repo()
        .recent_for_action(action_id, 3)
        .await
        .expect("recent_for_action");

    let kept: Vec<_> = records.into_iter().map(|ctx| ctx.metadata).collect();
    assert_eq!(kept, expected);
}

#[tokio::test]
async fn recent_for_action_scoped_to_action() {
    let backend = setup().await;
    let action_a = ActionId::new();
    let action_b = ActionId::new();

    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&make_ctx(action_a, EventId::new())))
        .await
        .expect("save a");
    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&make_ctx(action_a, EventId::new())))
        .await
        .expect("save a2");
    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&make_ctx(action_b, EventId::new())))
        .await
        .expect("save b");

    let for_a = backend
        .history_repo()
        .recent_for_action(action_a, 100)
        .await
        .expect("recent_for_action a");
    assert_eq!(for_a.len(), 2);
    assert!(for_a.iter().all(|c| c.action_id == action_a));
}

fn make_ctx_at(
    action_id: ActionId,
    event_id: EventId,
    started_at: OffsetDateTime,
) -> ExecutionContext {
    ExecutionContext {
        action_id,
        metadata: ExecutionMetadata::Trigger {
            event_id,
            trigger_kind: None,
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at,
        completed_at: Some(started_at),
        telemetry: vec![],
        outcome: ExecutionOutcome::Success,
        data_origin: forge_types::DataOrigin::Unattributed,
    }
}

fn fixed_instant(offset_secs: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_700_000_000 + offset_secs).expect("valid timestamp")
}

fn make_quick_ctx_at(
    action_id: ActionId,
    builtin_id: &str,
    label: &str,
    started_at: OffsetDateTime,
) -> ExecutionContext {
    ExecutionContext {
        action_id,
        metadata: ExecutionMetadata::QuickAction {
            builtin_id: builtin_id.to_owned(),
            label: label.to_owned(),
        },
        arg_stack_snapshot: BTreeMap::new(),
        started_at,
        completed_at: Some(started_at),
        telemetry: vec![],
        outcome: ExecutionOutcome::Success,
        data_origin: forge_types::DataOrigin::Unattributed,
    }
}

fn run_labels(records: &[ExecutionContext]) -> Vec<String> {
    records
        .iter()
        .map(|c| match &c.metadata {
            ExecutionMetadata::QuickAction { builtin_id, label } => format!("{builtin_id}/{label}"),
            ExecutionMetadata::Trigger { .. } => "trigger".to_owned(),
            ExecutionMetadata::Scheduled { .. } => "scheduled".to_owned(),
            ExecutionMetadata::Rehearsal { .. } => "rehearsal".to_owned(),
        })
        .collect()
}

#[tokio::test]
async fn recent_for_builtin_returns_only_that_builtins_quick_runs_newest_first() {
    let backend = setup().await;
    let repo = backend.history_repo();

    repo.save_batch(std::slice::from_ref(&make_ctx_at(
        ActionId::new(),
        EventId::new(),
        fixed_instant(0),
    )))
    .await
    .expect("save trigger run");
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        ActionId::new(),
        "twitch",
        "Send message",
        fixed_instant(10),
    )))
    .await
    .expect("save twitch older");
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        ActionId::new(),
        "obs",
        "Send message",
        fixed_instant(20),
    )))
    .await
    .expect("save obs");
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        ActionId::new(),
        "twitch",
        "Run ad",
        fixed_instant(30),
    )))
    .await
    .expect("save twitch newer");

    let records = repo
        .recent_for_builtin("twitch", 100)
        .await
        .expect("recent_for_builtin");

    assert_eq!(
        run_labels(&records),
        vec!["twitch/Run ad", "twitch/Send message"],
        "only twitch quick runs, newest first"
    );
}

#[tokio::test]
async fn recent_for_builtin_limit_caps_result_to_the_newest_rows() {
    let backend = setup().await;
    let repo = backend.history_repo();
    for (label, secs) in [("a", 10), ("b", 20), ("c", 30)] {
        repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
            ActionId::new(),
            "twitch",
            label,
            fixed_instant(secs),
        )))
        .await
        .expect("save quick run");
    }

    for (limit, expected) in [
        (0u32, vec![]),
        (1, vec!["twitch/c"]),
        (2, vec!["twitch/c", "twitch/b"]),
        (3, vec!["twitch/c", "twitch/b", "twitch/a"]),
        (4, vec!["twitch/c", "twitch/b", "twitch/a"]),
    ] {
        let records = repo
            .recent_for_builtin("twitch", limit)
            .await
            .expect("recent_for_builtin");
        assert_eq!(run_labels(&records), expected, "limit {limit} of 3 rows");
    }
}

#[tokio::test]
async fn recent_for_builtin_returns_empty_for_unknown_builtin() {
    let backend = setup().await;
    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&make_quick_ctx_at(
            ActionId::new(),
            "twitch",
            "Run ad",
            fixed_instant(0),
        )))
        .await
        .expect("save quick run");

    let records = backend
        .history_repo()
        .recent_for_builtin("obs", 10)
        .await
        .expect("recent_for_builtin");
    assert!(records.is_empty());
}

async fn seed_mixed_runs(backend: &SqliteBackend) -> ActionId {
    let repo = backend.history_repo();
    let triggered = ActionId::new();

    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        ActionId::new(),
        "twitch",
        "oldest",
        fixed_instant(10),
    )))
    .await
    .expect("save quick run");
    repo.save_batch(std::slice::from_ref(&make_ctx_at(
        triggered,
        EventId::new(),
        fixed_instant(20),
    )))
    .await
    .expect("save trigger run");
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        ActionId::new(),
        "obs",
        "newest",
        fixed_instant(30),
    )))
    .await
    .expect("save quick run");

    triggered
}

#[tokio::test]
async fn recent_interleaves_action_and_builtin_runs_newest_first() {
    let backend = setup().await;
    seed_mixed_runs(&backend).await;

    let records = backend.history_repo().recent(100).await.expect("recent");

    assert_eq!(
        run_labels(&records),
        vec!["obs/newest", "trigger", "twitch/oldest"],
        "a builtin run and an action run share one newest-first ordering"
    );
}

#[tokio::test]
async fn recent_limit_keeps_the_newest_rows_and_zero_keeps_none() {
    let backend = setup().await;
    seed_mixed_runs(&backend).await;

    for (limit, expected) in [
        (0u32, vec![]),
        (1, vec!["obs/newest"]),
        (2, vec!["obs/newest", "trigger"]),
        (3, vec!["obs/newest", "trigger", "twitch/oldest"]),
        (u32::MAX, vec!["obs/newest", "trigger", "twitch/oldest"]),
    ] {
        let records = backend.history_repo().recent(limit).await.expect("recent");
        assert_eq!(run_labels(&records), expected, "limit {limit} of 3 rows");
    }
}

#[tokio::test]
async fn recent_returns_empty_when_nothing_has_run() {
    let backend = setup().await;

    let records = backend.history_repo().recent(25).await.expect("recent");

    assert!(records.is_empty());
}

#[tokio::test]
async fn stats_summary_omits_actions_whose_only_runs_are_quick_actions() {
    let backend = setup().await;
    let repo = backend.history_repo();
    let triggered = ActionId::new();
    let quick_only = ActionId::new();

    repo.save_batch(std::slice::from_ref(&make_ctx_at(
        triggered,
        EventId::new(),
        fixed_instant(10),
    )))
    .await
    .expect("save trigger run");
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        quick_only,
        "twitch",
        "Run ad",
        fixed_instant(20),
    )))
    .await
    .expect("save quick run");

    let stats = repo
        .stats_summary(fixed_instant(0))
        .await
        .expect("stats_summary");

    assert!(
        stats.contains_key(&triggered),
        "trigger run still aggregated"
    );
    assert!(
        !stats.contains_key(&quick_only),
        "quick run must not form a phantom singleton group"
    );
    assert_eq!(stats.len(), 1);
}

#[tokio::test]
async fn stats_summary_excludes_quick_runs_from_an_actions_counts() {
    let backend = setup().await;
    let repo = backend.history_repo();
    let action_id = ActionId::new();

    repo.save_batch(std::slice::from_ref(&make_ctx_at(
        action_id,
        EventId::new(),
        fixed_instant(-3_600),
    )))
    .await
    .expect("save trigger run before window");
    for secs in [60, 120] {
        repo.save_batch(std::slice::from_ref(&make_ctx_at(
            action_id,
            EventId::new(),
            fixed_instant(secs),
        )))
        .await
        .expect("save trigger run in window");
    }
    repo.save_batch(std::slice::from_ref(&make_quick_ctx_at(
        action_id,
        "twitch",
        "Run ad",
        fixed_instant(600),
    )))
    .await
    .expect("save quick run");

    let stats = repo
        .stats_summary(fixed_instant(0))
        .await
        .expect("stats_summary");
    let entry = stats.get(&action_id).expect("action present");

    assert_eq!(entry.runs_24h, 2, "the quick run is not counted");
}

#[tokio::test]
async fn save_failed_outcome_roundtrips() {
    let backend = setup().await;
    let action_id = ActionId::new();
    let mut ctx = make_ctx(action_id, EventId::new());
    ctx.outcome = ExecutionOutcome::Failed(forge_types::VerbatimText::new("rhai error").into());

    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&ctx))
        .await
        .expect("save");

    let records = backend
        .history_repo()
        .recent_for_action(action_id, 1)
        .await
        .expect("recent_for_action");
    assert_eq!(records.len(), 1);
    assert!(
        matches!(&records[0].outcome, ExecutionOutcome::Failed(msg) if msg.code_or_text() == "rhai error")
    );
}

#[tokio::test]
async fn a_scheduled_run_reads_back_with_its_scheduled_origin() {
    let backend = setup().await;
    let action_id = ActionId::new();
    let mut ctx = make_ctx(action_id, EventId::new());
    ctx.metadata = ExecutionMetadata::Scheduled {
        event_id: EventId::new(),
        scheduled_run_id: 42,
        scheduled_by_action: Some(ActionId::new()),
        scheduled_by_run: Some(forge_types::EventId::new()),
    };

    backend
        .history_repo()
        .save_batch(std::slice::from_ref(&ctx))
        .await
        .expect("save");

    let records = backend
        .history_repo()
        .recent_for_action(action_id, 1)
        .await
        .expect("recent_for_action");
    assert_eq!(
        records.into_iter().map(|c| c.metadata).collect::<Vec<_>>(),
        vec![ctx.metadata]
    );
}

fn make_rehearsal_ctx_at(
    action_id: ActionId,
    rehearsal: forge_types::RehearsalKind,
    started_at: OffsetDateTime,
) -> ExecutionContext {
    ExecutionContext {
        metadata: ExecutionMetadata::Rehearsal {
            event_id: EventId::new(),
            trigger_kind: None,
            rehearsal,
        },
        ..make_ctx_at(action_id, EventId::new(), started_at)
    }
}

#[tokio::test]
async fn stats_summary_counts_no_test_or_replay_run() {
    let backend = setup().await;
    let repo = backend.history_repo();
    let action_id = ActionId::new();
    let runs = [
        make_ctx_at(action_id, EventId::new(), fixed_instant(60)),
        make_rehearsal_ctx_at(
            action_id,
            forge_types::RehearsalKind::TestRun,
            fixed_instant(120),
        ),
        make_rehearsal_ctx_at(
            action_id,
            forge_types::RehearsalKind::Replay,
            fixed_instant(180),
        ),
    ];
    repo.save_batch(&runs).await.expect("save batch");

    let stats = repo
        .stats_summary(fixed_instant(0))
        .await
        .expect("stats_summary");

    assert_eq!(stats.get(&action_id).map(|entry| entry.runs_24h), Some(1));
}
