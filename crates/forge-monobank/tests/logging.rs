mod support;

use forge_test_support::log_capture::{CapturedLine, LogRecording};
use rstest::rstest;
use serde_json::json;
use support::{Bank, Harness, JAR, TOKEN, now_unix, top_up};
use tracing::Level;

async fn lines_after_rejected_and_accepted_top_up() -> Vec<CapturedLine> {
    let recording = LogRecording::start(Level::TRACE);
    let bank = Bank::new(&[JAR]);
    let mut rejected = top_up("BAD", now_unix() - 20);
    rejected["currencyCode"] = json!(643);
    rejected["counterName"] = json!("donor BAD");
    bank.add(JAR, rejected);
    bank.add(JAR, top_up("GOOD", now_unix() - 10));
    let mut h = Harness::start(bank).await;
    assert!(h.next().await.is_ok(), "precondition: accepted top-up");
    let _rejection = h.next().await;
    h.wait_for("baseline poll", |s| s.last_poll_at.is_some())
        .await;
    recording.lines()
}

#[tokio::test]
async fn logs_record_skipped_transaction_id() {
    let lines = lines_after_rejected_and_accepted_top_up().await;

    assert!(lines.iter().any(|line| line.mentions("BAD")), "{lines:?}");
}

#[rstest]
#[case::token(TOKEN)]
#[case::accepted_donor("donor GOOD")]
#[case::accepted_comment("comment GOOD")]
#[case::rejected_donor("donor BAD")]
#[case::rejected_comment("comment BAD")]
#[tokio::test]
async fn logs_omit_secret(#[case] secret: &str) {
    let lines = lines_after_rejected_and_accepted_top_up().await;

    assert!(lines.iter().all(|line| !line.mentions(secret)), "{lines:?}");
}
