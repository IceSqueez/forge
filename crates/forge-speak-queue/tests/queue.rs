#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use forge_speak_queue::vocabulary::RejectReason;
use forge_speak_queue::{QueueConfig, SpeakCommand, SpeakEvent};

use crate::common::{
    next_matching, recording_bus, recording_sink, request, standard_deps, wait_for,
};

#[tokio::test]
async fn enqueued_request_plays_once() {
    let (sink, play_count) = recording_sink();
    let (handle, mut stream) =
        forge_speak_queue::spawn(QueueConfig::default(), standard_deps(sink));

    let req = request("viewer1", "hello world");
    handle.send(SpeakCommand::Enqueue(req)).await.unwrap();

    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Finished { .. })).await;

    assert_eq!(*play_count.lock().unwrap(), 1);
}

#[tokio::test]
async fn clear_drops_every_waiting_request() {
    let (sink, play_count) = recording_sink();
    let config = QueueConfig {
        max_queue_len: 50,
        per_user_limit: 50,
        ..QueueConfig::default()
    };
    let (handle, mut stream) = forge_speak_queue::spawn(config, standard_deps(sink));

    handle.send(SpeakCommand::Pause).await.unwrap();
    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Paused)).await;

    for i in 0..5 {
        let req = request("viewer1", &format!("message {i}"));
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    }

    handle.send(SpeakCommand::Clear).await.unwrap();
    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Cleared)).await;

    handle.send(SpeakCommand::Resume).await.unwrap();
    let survivor = request("viewer2", "after the clear");
    handle.send(SpeakCommand::Enqueue(survivor)).await.unwrap();
    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Finished { .. })).await;

    assert_eq!(*play_count.lock().unwrap(), 1);
}

#[tokio::test]
async fn rejects_enqueue_at_capacity() {
    let (sink, _plays) = recording_sink();
    let config = QueueConfig {
        max_queue_len: 2,
        per_user_limit: 50,
        ..QueueConfig::default()
    };
    let (handle, mut stream) = forge_speak_queue::spawn(config, standard_deps(sink));

    handle.send(SpeakCommand::Pause).await.unwrap();
    wait_for(&mut stream, |e| matches!(e, SpeakEvent::Paused)).await;

    for i in 0..3 {
        let req = request(&format!("user{i}"), "test");
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    }

    let rejected = next_matching(&mut stream, |e| matches!(e, SpeakEvent::Rejected { .. })).await;
    assert!(
        matches!(
            rejected,
            SpeakEvent::Rejected {
                reason: RejectReason::QueueFull,
                ..
            }
        ),
        "{rejected:?}"
    );
}

mod started_bus_event {
    use super::*;

    async fn started_events_of_one_request() -> Vec<forge_events::Event> {
        let (sink, _plays) = recording_sink();
        let (deps, bus) = recording_bus(standard_deps(sink));
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

        handle
            .send(SpeakCommand::Enqueue(request("nova", "hello chat")))
            .await
            .unwrap();
        wait_for(&mut stream, |e| matches!(e, SpeakEvent::Finished { .. })).await;

        bus.of_kind("speak.started")
    }

    #[tokio::test]
    async fn fires_twice_per_request() {
        let started = started_events_of_one_request().await;

        assert_eq!(started.len(), 2);
    }

    #[tokio::test]
    async fn dequeue_emission_has_no_voice() {
        let started = started_events_of_one_request().await;

        assert!(started[0].payload["voice_id"].is_null());
    }

    #[tokio::test]
    async fn post_synthesis_emission_carries_resolved_voice() {
        let started = started_events_of_one_request().await;

        assert!(started[1].payload["voice_id"].is_string());
    }
}
