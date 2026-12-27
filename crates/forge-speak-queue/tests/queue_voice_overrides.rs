use std::sync::Arc;

use forge_speak_queue::{QueueConfig, SpeakCommand, SpeakEvent};
use forge_speech_types::AssignmentStrategy;

use crate::common::{
    make_deps, recording_sink, request_with_overrides, standard_registry, wait_for,
    wait_for_resolved_voice,
};

mod voice_override {
    use super::*;

    #[tokio::test]
    async fn reaches_resolver_through_spawned_queue() {
        let (sink, _plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            sink,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

        let req = request_with_overrides("viewer", None, Some("alpha-2"));
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();

        let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
        assert_eq!((voice.as_str(), engine.as_str()), ("alpha-2", "alpha"));
    }

    #[tokio::test]
    async fn skips_without_playing_when_absent_from_catalog() {
        let (sink, plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            Arc::clone(&sink),
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

        let req = request_with_overrides("viewer", None, Some("ghost-voice"));
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();

        wait_for(&mut stream, |e| {
            matches!(
                e,
                SpeakEvent::Skipped { message, .. }
                    if message.code().to_string() == "speak.skipped_voice_override_missing"
            )
        })
        .await;
        assert_eq!(*plays.lock().unwrap(), 0, "skipped item must not play");
    }
}

mod engine_override {
    use super::*;

    #[tokio::test]
    async fn forces_synthesis_of_voice_absent_from_catalog() {
        let (sink, _plays) = recording_sink();
        let deps = make_deps(
            standard_registry(),
            sink,
            AssignmentStrategy::DeterministicByName,
            vec![],
        );
        let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

        let req = request_with_overrides("viewer", Some("beta"), Some("ghost-voice"));
        handle.send(SpeakCommand::Enqueue(req)).await.unwrap();

        let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
        assert_eq!((voice.as_str(), engine.as_str()), ("ghost-voice", "beta"));
    }
}
