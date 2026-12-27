mod support;

use forge_test_support::log_capture::{CapturedLine, LogRecording};
use rstest::rstest;
use serde_json::json;
use support::{Harness, Order, donate};
use tracing::Level;

async fn lines_after_good_and_rejected_donation() -> Vec<CapturedLine> {
    let recording = LogRecording::start(Level::TRACE);
    let mut rejected = donate("BAD", "2026-07-01 10:00:00");
    rejected["currency"] = json!("UAHX");
    let mut h = Harness::start(
        Order::NewestFirst,
        vec![donate("GOOD", "2026-07-01 10:01:00"), rejected],
    )
    .await;
    assert!(h.next().await.is_ok());
    let _rejection = h.next().await;
    h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
        .await;
    recording.lines()
}

#[tokio::test]
async fn logs_record_skipped_donation_id() {
    let lines = lines_after_good_and_rejected_donation().await;

    assert!(lines.iter().any(|line| line.mentions("BAD")), "{lines:?}");
}

#[rstest]
#[case::good_donor("donor GOOD")]
#[case::good_message("message GOOD")]
#[case::rejected_donor("donor BAD")]
#[case::rejected_message("message BAD")]
#[tokio::test]
async fn logs_omit_donor_data(#[case] pii: &str) {
    let lines = lines_after_good_and_rejected_donation().await;

    assert!(lines.iter().all(|line| !line.mentions(pii)), "{lines:?}");
}
