#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::DataProvider;
use forge_storage_sqlite::SqliteBackend;
use forge_types::{ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome};
use std::collections::BTreeMap;
use time::OffsetDateTime;

use crate::common;
use common::setup;

fn fixed_instant(offset_secs: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_700_000_000 + offset_secs).expect("valid timestamp")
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

fn make_ctx(action_id: ActionId) -> ExecutionContext {
    make_ctx_at(action_id, EventId::new(), fixed_instant(0))
}

fn make_quick_ctx_at(
    builtin_id: &str,
    label: &str,
    started_at: OffsetDateTime,
) -> ExecutionContext {
    ExecutionContext {
        metadata: ExecutionMetadata::QuickAction {
            builtin_id: builtin_id.to_owned(),
            label: label.to_owned(),
        },
        ..make_ctx_at(ActionId::new(), EventId::new(), started_at)
    }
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

async fn save(backend: &SqliteBackend, ctx: &ExecutionContext) {
    backend
        .history_repo()
        .save_batch(std::slice::from_ref(ctx))
        .await
        .expect("save");
}

mod round_trip {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::trigger(ExecutionMetadata::Trigger {
        event_id: EventId::new(),
        trigger_kind: None,
    })]
    #[case::scheduled(ExecutionMetadata::Scheduled {
        event_id: EventId::new(),
        scheduled_run_id: 42,
        scheduled_by_action: Some(ActionId::new()),
        scheduled_by_run: Some(EventId::new()),
    })]
    #[tokio::test]
    async fn keeps_metadata(#[case] metadata: ExecutionMetadata) {
        let backend = setup().await;
        let action_id = ActionId::new();
        let ctx = ExecutionContext {
            metadata: metadata.clone(),
            ..make_ctx(action_id)
        };
        save(&backend, &ctx).await;

        let records = backend
            .history_repo()
            .recent_for_action(action_id, 10)
            .await
            .expect("recent_for_action");

        assert_eq!(
            records.into_iter().map(|c| c.metadata).collect::<Vec<_>>(),
            vec![metadata]
        );
    }

    #[rstest]
    #[case::success(ExecutionOutcome::Success)]
    #[case::failed(ExecutionOutcome::Failed(
        forge_types::VerbatimText::new("rhai error").into()
    ))]
    #[tokio::test]
    async fn keeps_outcome(#[case] outcome: ExecutionOutcome) {
        let backend = setup().await;
        let action_id = ActionId::new();
        let ctx = ExecutionContext {
            outcome: outcome.clone(),
            ..make_ctx(action_id)
        };
        save(&backend, &ctx).await;

        let records = backend
            .history_repo()
            .recent_for_action(action_id, 10)
            .await
            .expect("recent_for_action");

        assert_eq!(
            records.into_iter().map(|c| c.outcome).collect::<Vec<_>>(),
            vec![outcome]
        );
    }
}

mod recent_for_action {
    use super::*;

    #[tokio::test]
    async fn returns_empty_when_action_unknown() {
        let backend = setup().await;
        save(&backend, &make_ctx(ActionId::new())).await;

        let records = backend
            .history_repo()
            .recent_for_action(ActionId::new(), 10)
            .await
            .expect("recent_for_action");

        assert!(records.is_empty());
    }

    #[tokio::test]
    async fn returns_newest_started_runs_first_capped_at_limit() {
        let backend = setup().await;
        let action_id = ActionId::new();
        let mut saved = Vec::new();
        for hour in [2, 0, 4, 1, 3] {
            let ctx = make_ctx_at(action_id, EventId::new(), fixed_instant(hour * 3_600));
            save(&backend, &ctx).await;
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
    async fn excludes_other_actions() {
        let backend = setup().await;
        let action_a = ActionId::new();
        let action_b = ActionId::new();
        save(&backend, &make_ctx(action_a)).await;
        save(&backend, &make_ctx(action_a)).await;
        save(&backend, &make_ctx(action_b)).await;

        let for_a = backend
            .history_repo()
            .recent_for_action(action_a, 100)
            .await
            .expect("recent_for_action a");

        assert_eq!(
            for_a.iter().map(|c| c.action_id).collect::<Vec<_>>(),
            vec![action_a, action_a]
        );
    }
}

mod recent_for_builtin {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn returns_only_its_quick_runs_newest_first() {
        let backend = setup().await;
        save(
            &backend,
            &make_ctx_at(ActionId::new(), EventId::new(), fixed_instant(0)),
        )
        .await;
        save(
            &backend,
            &make_quick_ctx_at("twitch", "Send message", fixed_instant(10)),
        )
        .await;
        save(
            &backend,
            &make_quick_ctx_at("obs", "Send message", fixed_instant(20)),
        )
        .await;
        save(
            &backend,
            &make_quick_ctx_at("twitch", "Run ad", fixed_instant(30)),
        )
        .await;

        let records = backend
            .history_repo()
            .recent_for_builtin("twitch", 100)
            .await
            .expect("recent_for_builtin");

        assert_eq!(
            run_labels(&records),
            vec!["twitch/Run ad", "twitch/Send message"]
        );
    }

    #[rstest]
    #[case::zero(0, &[])]
    #[case::one(1, &["twitch/c"])]
    #[case::two(2, &["twitch/c", "twitch/b"])]
    #[case::all(3, &["twitch/c", "twitch/b", "twitch/a"])]
    #[case::over(4, &["twitch/c", "twitch/b", "twitch/a"])]
    #[tokio::test]
    async fn caps_at_limit(#[case] limit: u32, #[case] expected: &[&str]) {
        let backend = setup().await;
        for (label, secs) in [("a", 10), ("b", 20), ("c", 30)] {
            save(
                &backend,
                &make_quick_ctx_at("twitch", label, fixed_instant(secs)),
            )
            .await;
        }

        let records = backend
            .history_repo()
            .recent_for_builtin("twitch", limit)
            .await
            .expect("recent_for_builtin");

        assert_eq!(run_labels(&records), expected);
    }

    #[tokio::test]
    async fn returns_empty_when_builtin_unknown() {
        let backend = setup().await;
        save(
            &backend,
            &make_quick_ctx_at("twitch", "Run ad", fixed_instant(0)),
        )
        .await;

        let records = backend
            .history_repo()
            .recent_for_builtin("obs", 10)
            .await
            .expect("recent_for_builtin");

        assert!(records.is_empty());
    }
}

mod recent {
    use super::*;
    use rstest::rstest;

    async fn seed_mixed_runs(backend: &SqliteBackend) {
        save(
            backend,
            &make_quick_ctx_at("twitch", "oldest", fixed_instant(10)),
        )
        .await;
        save(
            backend,
            &make_ctx_at(ActionId::new(), EventId::new(), fixed_instant(20)),
        )
        .await;
        save(
            backend,
            &make_quick_ctx_at("obs", "newest", fixed_instant(30)),
        )
        .await;
    }

    #[tokio::test]
    async fn orders_action_runs_with_builtin_runs_newest_first() {
        let backend = setup().await;
        seed_mixed_runs(&backend).await;

        let records = backend.history_repo().recent(100).await.expect("recent");

        assert_eq!(
            run_labels(&records),
            vec!["obs/newest", "trigger", "twitch/oldest"]
        );
    }

    #[rstest]
    #[case::zero(0, &[])]
    #[case::one(1, &["obs/newest"])]
    #[case::two(2, &["obs/newest", "trigger"])]
    #[case::all(3, &["obs/newest", "trigger", "twitch/oldest"])]
    #[case::unbounded(u32::MAX, &["obs/newest", "trigger", "twitch/oldest"])]
    #[tokio::test]
    async fn caps_at_limit(#[case] limit: u32, #[case] expected: &[&str]) {
        let backend = setup().await;
        seed_mixed_runs(&backend).await;

        let records = backend.history_repo().recent(limit).await.expect("recent");

        assert_eq!(run_labels(&records), expected);
    }

    #[tokio::test]
    async fn returns_empty_when_no_runs() {
        let backend = setup().await;

        let records = backend.history_repo().recent(25).await.expect("recent");

        assert!(records.is_empty());
    }
}

mod stats_summary {
    use super::*;

    #[tokio::test]
    async fn omits_action_with_only_quick_runs() {
        let backend = setup().await;
        let triggered = ActionId::new();
        let quick_only = ExecutionContext {
            action_id: ActionId::new(),
            ..make_quick_ctx_at("twitch", "Run ad", fixed_instant(20))
        };
        save(
            &backend,
            &make_ctx_at(triggered, EventId::new(), fixed_instant(10)),
        )
        .await;
        save(&backend, &quick_only).await;

        let stats = backend
            .history_repo()
            .stats_summary(fixed_instant(0))
            .await
            .expect("stats_summary");

        assert_eq!(stats.keys().copied().collect::<Vec<_>>(), vec![triggered]);
    }

    #[tokio::test]
    async fn excludes_quick_runs_from_counts() {
        let backend = setup().await;
        let action_id = ActionId::new();
        save(
            &backend,
            &make_ctx_at(action_id, EventId::new(), fixed_instant(-3_600)),
        )
        .await;
        for secs in [60, 120] {
            save(
                &backend,
                &make_ctx_at(action_id, EventId::new(), fixed_instant(secs)),
            )
            .await;
        }
        save(
            &backend,
            &ExecutionContext {
                action_id,
                ..make_quick_ctx_at("twitch", "Run ad", fixed_instant(600))
            },
        )
        .await;

        let stats = backend
            .history_repo()
            .stats_summary(fixed_instant(0))
            .await
            .expect("stats_summary");

        assert_eq!(stats.get(&action_id).map(|entry| entry.runs_24h), Some(2));
    }

    #[tokio::test]
    async fn excludes_rehearsal_runs() {
        let backend = setup().await;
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
        backend
            .history_repo()
            .save_batch(&runs)
            .await
            .expect("save batch");

        let stats = backend
            .history_repo()
            .stats_summary(fixed_instant(0))
            .await
            .expect("stats_summary");

        assert_eq!(stats.get(&action_id).map(|entry| entry.runs_24h), Some(1));
    }
}
