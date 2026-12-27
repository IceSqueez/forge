use forge_speak_queue::{
    Priority, QueueConfig, RequestId, SpeakCommand, SpeakEvent, SpeakEventStream, SpeakRequest,
};

use crate::common::{
    first_started_ids, recording_sink, request, request_with_priority, standard_deps, wait_for,
};

fn spawn_standard() -> (forge_speak_queue::SpeakQueueHandle, SpeakEventStream) {
    let (sink, _plays) = recording_sink();
    forge_speak_queue::spawn(QueueConfig::default(), standard_deps(sink))
}

#[tokio::test]
async fn item_moved_ahead_of_anchor_plays_before_it() {
    let (handle, mut stream) = spawn_standard();

    handle.send(SpeakCommand::Pause).await.unwrap();
    let mut ids = Vec::new();
    for name in ["a", "b", "c"] {
        let req: SpeakRequest = request(name, name);
        ids.push(req.request_id.clone());
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    }

    handle
        .send(SpeakCommand::Reorder {
            request_id: ids[2].clone(),
            before: Some(ids[0].clone()),
        })
        .await
        .unwrap();
    handle.send(SpeakCommand::Resume).await.unwrap();

    let played = first_started_ids(&mut stream, 3).await;
    assert_eq!(
        played,
        vec![ids[2].clone(), ids[0].clone(), ids[1].clone()],
        "the reordered item must play ahead of its anchor, not after it",
    );
}

fn order_is(event: &SpeakEvent, expected: &[(&RequestId, bool)]) -> bool {
    let SpeakEvent::QueueChanged { order, .. } = event else {
        return false;
    };
    order.len() == expected.len()
        && order
            .iter()
            .zip(expected)
            .all(|(entry, (id, high))| &entry.request_id == *id && entry.is_high_priority == *high)
}

#[tokio::test]
async fn high_item_without_anchor_moves_to_back_of_high_queue() {
    let (handle, mut stream) = spawn_standard();
    handle.send(SpeakCommand::Pause).await.unwrap();
    let normal = request("n", "normal");
    let first_high = request_with_priority("h1", "first high", Priority::High);
    let second_high = request_with_priority("h2", "second high", Priority::High);
    for req in [&normal, &first_high, &second_high] {
        handle
            .send(SpeakCommand::Enqueue(req.clone()))
            .await
            .unwrap();
    }

    handle
        .send(SpeakCommand::Reorder {
            request_id: first_high.request_id.clone(),
            before: None,
        })
        .await
        .unwrap();

    wait_for(&mut stream, |e| {
        order_is(
            e,
            &[
                (&second_high.request_id, true),
                (&first_high.request_id, true),
                (&normal.request_id, false),
            ],
        )
    })
    .await;
}
