#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures assert directly"
)]
use std::num::NonZeroUsize;

use forge_speak_queue::{
    PipelineConfigHandle, QueueConfig, SpeakCommand, SpeakEvent, SpeakEventStream, SpeakQueueHandle,
};
use forge_speech_types::AssignmentStrategy;
use rstest::rstest;

use crate::common::{
    make_deps, neutral_pipeline, outcome_of, recording_sink, request, standard_registry,
};

fn window(size: usize) -> NonZeroUsize {
    NonZeroUsize::new(size).unwrap()
}

fn spawn_skipping_repeats(repeat_window: NonZeroUsize) -> (SpeakQueueHandle, SpeakEventStream) {
    let (sink, _plays) = recording_sink();
    let mut deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let mut pipeline = neutral_pipeline();
    pipeline.skip_rules.repeat_of_recent = true;
    deps.pipeline = PipelineConfigHandle::new(pipeline);
    forge_speak_queue::spawn(
        QueueConfig {
            repeat_window,
            ..QueueConfig::default()
        },
        deps,
    )
}

async fn is_spoken(handle: &SpeakQueueHandle, stream: &mut SpeakEventStream, text: &str) -> bool {
    let req = request("viewer", text);
    let id = req.request_id.clone();
    handle.send(SpeakCommand::Enqueue(req)).await.unwrap();
    match outcome_of(stream, &id).await {
        SpeakEvent::Finished { .. } => true,
        SpeakEvent::Skipped { .. } => false,
        failure => panic!("{text:?} failed: {failure:?}"),
    }
}

async fn third_message_spoken(handle: &SpeakQueueHandle, stream: &mut SpeakEventStream) -> bool {
    assert!(is_spoken(handle, stream, "first").await);
    assert!(is_spoken(handle, stream, "second").await);
    is_spoken(handle, stream, "first").await
}

#[rstest]
#[case::window_one_speaks_repeat(1, true)]
#[case::window_two_skips_repeat(2, false)]
#[case::window_three_skips_repeat(3, false)]
#[tokio::test]
async fn skips_repeat_only_while_earlier_message_is_inside_window(
    #[case] size: usize,
    #[case] expected_spoken: bool,
) {
    let (handle, mut stream) = spawn_skipping_repeats(window(size));

    let spoken = third_message_spoken(&handle, &mut stream).await;

    assert_eq!(spoken, expected_spoken);
}

mod set_repeat_window {
    use super::*;

    #[tokio::test]
    async fn growing_widens_window_for_later_messages() {
        let (handle, mut stream) = spawn_skipping_repeats(window(1));
        handle
            .send(SpeakCommand::SetRepeatWindow(window(2)))
            .await
            .unwrap();

        let spoken = third_message_spoken(&handle, &mut stream).await;

        assert!(!spoken);
    }

    #[tokio::test]
    async fn shrinking_mid_stream_applies_to_next_message() {
        let (handle, mut stream) = spawn_skipping_repeats(window(3));
        assert!(is_spoken(&handle, &mut stream, "first").await);
        assert!(is_spoken(&handle, &mut stream, "second").await);
        handle
            .send(SpeakCommand::SetRepeatWindow(window(1)))
            .await
            .unwrap();

        let spoken = is_spoken(&handle, &mut stream, "first").await;

        assert!(spoken, "only \"second\" is inside a window of one");
    }
}
