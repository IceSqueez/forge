use forge_storage::DataProvider;
use forge_types::{DEFAULT_QUEUE_ID, Queue, QueueId};

use crate::common;
use common::setup;

fn make_queue(name: &str, concurrency: u32) -> Queue {
    Queue {
        id: QueueId::new(),
        name: name.to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::new(concurrency).unwrap_or(std::num::NonZeroU32::MIN),
    }
}

#[tokio::test]
async fn migrations_seed_default_queue() {
    let backend = setup().await;
    let got = backend
        .queue_repo()
        .get(DEFAULT_QUEUE_ID)
        .await
        .expect("get")
        .map(|q| q.name);
    assert_eq!(got.as_deref(), Some("Default"));
}

#[tokio::test]
async fn save_round_trips_queue() {
    let backend = setup().await;
    let queue = Queue {
        description: "Fast lane".to_owned(),
        ..make_queue("priority", 3)
    };
    backend.queue_repo().save(&queue).await.expect("save");
    let got = backend.queue_repo().get(queue.id).await.expect("get");
    assert_eq!(got, Some(queue));
}

#[tokio::test]
async fn get_by_name_returns_saved_queue() {
    let backend = setup().await;
    let queue = make_queue("slow", 8);
    backend.queue_repo().save(&queue).await.expect("save");
    let got = backend
        .queue_repo()
        .get_by_name("slow")
        .await
        .expect("get_by_name")
        .map(|q| q.id);
    assert_eq!(got, Some(queue.id));
}

#[tokio::test]
async fn save_overwrites_existing_queue() {
    let backend = setup().await;
    let mut queue = make_queue("updatable", 8);
    backend.queue_repo().save(&queue).await.expect("save 1");

    queue.concurrency = std::num::NonZeroU32::MIN;
    backend.queue_repo().save(&queue).await.expect("save 2");

    let got = backend.queue_repo().get(queue.id).await.expect("get");
    assert_eq!(got, Some(queue));
}

#[tokio::test]
async fn list_returns_saved_queues() {
    let backend = setup().await;
    let first = make_queue("q1", 8);
    let second = make_queue("q2", 1);
    backend.queue_repo().save(&first).await.expect("save q1");
    backend.queue_repo().save(&second).await.expect("save q2");
    let mut ids: Vec<QueueId> = backend
        .queue_repo()
        .list()
        .await
        .expect("list")
        .into_iter()
        .map(|q| q.id)
        .collect();
    ids.sort();
    let mut expected = vec![DEFAULT_QUEUE_ID, first.id, second.id];
    expected.sort();
    assert_eq!(ids, expected);
}
