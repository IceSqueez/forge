#![expect(clippy::expect_used, reason = "test fixtures")]
use std::sync::Arc;

use forge_storage::MockActionRepo;
use forge_storage::{CatalogRevision, RevisingActionRepo};
use forge_types::ActionId;
use rstest::rstest;

async fn archive_reporting(cancelled: Option<u64>) -> (bool, CatalogRevision) {
    let mut inner = MockActionRepo::new();
    inner
        .expect_archive_reporting_cancelled_runs()
        .returning(move |_| Ok(cancelled));
    let runs = CatalogRevision::new();
    let repo = RevisingActionRepo::wrap_cascading_scheduled_runs(
        Arc::new(inner),
        CatalogRevision::new(),
        runs.clone(),
    );
    let archived = repo
        .archive(ActionId::new())
        .await
        .expect("archive succeeds");
    (archived, runs)
}

mod revising_action_repo {
    use super::*;

    #[rstest]
    #[case::two_cancelled(Some(2), true)]
    #[case::zero_cancelled(Some(0), false)]
    #[case::not_archived(None, false)]
    #[tokio::test]
    async fn archive_advances_run_revision_only_when_runs_cancelled(
        #[case] cancelled: Option<u64>,
        #[case] advances: bool,
    ) {
        let (_, runs) = archive_reporting(cancelled).await;

        assert_eq!(runs.current() > 0, advances);
    }

    #[rstest]
    #[case::archived(Some(0), true)]
    #[case::not_archived(None, false)]
    #[tokio::test]
    async fn archive_reports_whether_inner_repo_archived(
        #[case] cancelled: Option<u64>,
        #[case] expected: bool,
    ) {
        let (archived, _) = archive_reporting(cancelled).await;

        assert_eq!(archived, expected);
    }
}
