#![expect(clippy::expect_used, reason = "test fixtures")]
use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_storage::{DataProvider, EventLogRepo};
use forge_types::EventId;
use time::OffsetDateTime;

use crate::common;
use common::setup;

fn logged(kind: &str) -> Event {
    Event::new(EventSource::Core, kind, serde_json::Value::Null)
}

async fn logged_ids(repo: &dyn EventLogRepo) -> Vec<EventId> {
    repo.recent_since(10, None)
        .await
        .expect("recent")
        .into_iter()
        .map(|event| event.id)
        .collect()
}

#[tokio::test]
async fn get_round_trips_inserted_event() {
    let backend = setup().await;
    let event = Event {
        id: EventId::new(),
        source: EventSource::Obs,
        kind: "scene.changed".to_string(),
        timestamp: OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("instant"),
        payload: serde_json::json!({"from": "Menu", "to": "Gameplay", "nested": {"x": 1}}),
        caused_by: Some(EventId::new()),
        replay: true,
        causation_depth: 0,
        severity: Default::default(),
        data_origin: forge_types::DataOrigin::Unattributed,
    };
    backend
        .event_log_repo()
        .insert_batch(&[Arc::new(event.clone())])
        .await
        .expect("insert");

    let fetched = backend
        .event_log_repo()
        .get(event.id)
        .await
        .expect("get")
        .expect("present");

    assert_eq!(
        (
            fetched.source,
            fetched.kind,
            fetched.timestamp,
            fetched.payload,
            fetched.caused_by,
            fetched.replay,
        ),
        (
            event.source,
            event.kind,
            event.timestamp,
            event.payload,
            event.caused_by,
            event.replay,
        )
    );
}

mod duplicate_id_is_dropped {
    use super::*;

    #[tokio::test]
    async fn on_single_path() {
        let backend = setup().await;
        let repo = backend.event_log_repo();
        let event = logged("test.kind");
        repo.insert_batch(&[Arc::new(event.clone())])
            .await
            .expect("first");

        repo.insert_batch(&[Arc::new(event.clone())])
            .await
            .expect("repeat");

        assert_eq!(logged_ids(repo.as_ref()).await, vec![event.id]);
    }

    #[tokio::test]
    async fn on_batch_path() {
        let backend = setup().await;
        let repo = backend.event_log_repo();
        let event = logged("test.kind");
        let other = logged("test.kind");
        repo.insert_batch(&[Arc::new(event.clone())])
            .await
            .expect("first");

        repo.insert_batch(&[Arc::new(event.clone()), Arc::new(other.clone())])
            .await
            .expect("batch");

        assert_eq!(logged_ids(repo.as_ref()).await, vec![other.id, event.id]);
    }
}
