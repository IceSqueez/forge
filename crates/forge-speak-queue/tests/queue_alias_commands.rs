#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;

use forge_speak_queue::{QueueConfig, SpeakCommand, SpeakRequest};
use forge_speech_types::{AliasId, AssignmentStrategy};
use forge_speech_types::{EngineId, VoiceId};

use common::{
    alias, make_deps, recording_sink, request, standard_registry, wait_for_resolved_voice,
};

#[tokio::test]
async fn set_alias_inserts_alias_that_subsequent_speak_resolves_through() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SetAlias(alias("v1", "beta", "beta-1")))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!((voice.as_str(), engine.as_str()), ("beta-1", "beta"));
}

#[tokio::test]
async fn set_alias_replaces_existing_alias_for_same_viewer_id() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![alias("v1", "alpha", "alpha-1")],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SetAlias(alias("v1", "beta", "beta-1")))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!((voice.as_str(), engine.as_str()), ("beta-1", "beta"));
}

#[tokio::test]
async fn switch_alias_repoints_existing_viewer_alias() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![alias("v1", "alpha", "alpha-1")],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SwitchAlias {
            viewer_id: "v1".into(),
            engine_id: EngineId("beta".into()),
            voice_id: VoiceId("beta-1".into()),
        })
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!((voice.as_str(), engine.as_str()), ("beta-1", "beta"));
}

#[tokio::test]
async fn switch_alias_is_noop_when_viewer_has_no_alias() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-1".into()),
            engine_id: EngineId("alpha".into()),
        },
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SwitchAlias {
            viewer_id: "v2".into(),
            engine_id: EngineId("beta".into()),
            voice_id: VoiceId("beta-1".into()),
        })
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v2", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!(
        (voice.as_str(), engine.as_str()),
        ("alpha-1", "alpha"),
        "SwitchAlias must not create an alias for a viewer that had none",
    );
}

#[tokio::test]
async fn set_strategy_repoints_live_fallback_for_aliasless_viewers() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-1".into()),
            engine_id: EngineId("alpha".into()),
        },
        vec![],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SetStrategy(AssignmentStrategy::Single {
            voice_id: VoiceId("beta-1".into()),
            engine_id: EngineId("beta".into()),
        }))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!(
        (voice.as_str(), engine.as_str()),
        ("beta-1", "beta"),
        "SetStrategy must repoint the live resolver's fallback strategy",
    );
}

#[tokio::test]
async fn remove_alias_drops_matching_alias_so_fallback_resolves() {
    let (sink, _plays) = recording_sink();
    let target = alias("v1", "beta", "beta-1");
    let target_id = target.id.clone();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-1".into()),
            engine_id: EngineId("alpha".into()),
        },
        vec![target],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::RemoveAlias(target_id))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!(
        (voice.as_str(), engine.as_str()),
        ("alpha-1", "alpha"),
        "after RemoveAlias, v1 must fall back to the strategy voice",
    );
}

#[tokio::test]
async fn remove_alias_with_absent_id_leaves_existing_alias_intact() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-1".into()),
            engine_id: EngineId("alpha".into()),
        },
        vec![alias("v1", "beta", "beta-1")],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::RemoveAlias(AliasId::generate()))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    assert_eq!(
        (voice.as_str(), engine.as_str()),
        ("beta-1", "beta"),
        "RemoveAlias with an absent id must be a no-op",
    );
}

#[tokio::test]
async fn replace_aliases_drops_aliases_missing_from_the_new_set_and_adds_the_new_ones() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-1".into()),
            engine_id: EngineId("alpha".into()),
        },
        vec![alias("v1", "beta", "beta-1")],
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::ReplaceAliases(vec![alias(
            "v2", "beta", "beta-1",
        )]))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();
    let dropped = wait_for_resolved_voice(&mut stream).await;
    handle
        .send(SpeakCommand::Enqueue(request("v2", "hello")))
        .await
        .unwrap();
    let added = wait_for_resolved_voice(&mut stream).await;

    assert_eq!(
        (dropped, added),
        (
            ("alpha-1".to_owned(), "alpha".to_owned()),
            ("beta-1".to_owned(), "beta".to_owned())
        )
    );
}

fn viewer_request(viewer_id: &str, viewer_name: &str) -> SpeakRequest {
    SpeakRequest {
        viewer_id: viewer_id.into(),
        viewer_name: viewer_name.into(),
        ..request(viewer_id, "hello")
    }
}

async fn voice_after_switch(
    aliases: Vec<forge_speech_types::VoiceAlias>,
    switch_key: &str,
    speaker: SpeakRequest,
) -> (String, String) {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::Single {
            voice_id: VoiceId("alpha-2".into()),
            engine_id: EngineId("alpha".into()),
        },
        aliases,
    );
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SwitchAlias {
            viewer_id: switch_key.into(),
            engine_id: EngineId("beta".into()),
            voice_id: VoiceId("beta-1".into()),
        })
        .await
        .unwrap();
    handle.send(SpeakCommand::Enqueue(speaker)).await.unwrap();

    wait_for_resolved_voice(&mut stream).await
}

#[tokio::test]
async fn switch_alias_with_scoped_key_repoints_the_scoped_alias() {
    let (voice, engine) = voice_after_switch(
        vec![alias("twitch:alice", "alpha", "alpha-1")],
        "twitch:alice",
        viewer_request("twitch:1", "alice"),
    )
    .await;

    assert_eq!((voice.as_str(), engine.as_str()), ("beta-1", "beta"));
}

#[tokio::test]
async fn switch_alias_with_scoped_key_falls_back_to_the_bare_alias() {
    let (voice, engine) = voice_after_switch(
        vec![alias("alice", "alpha", "alpha-1")],
        "twitch:alice",
        viewer_request("kick:1", "alice"),
    )
    .await;

    assert_eq!(
        (voice.as_str(), engine.as_str()),
        ("beta-1", "beta"),
        "with no scoped alias the bare one is repointed, so every platform hears the switch",
    );
}

#[tokio::test]
async fn switch_alias_with_scoped_key_leaves_the_bare_alias_when_a_scoped_one_exists() {
    for bare_first in [true, false] {
        let mut aliases = vec![
            alias("alice", "alpha", "alpha-1"),
            alias("twitch:alice", "alpha", "alpha-1"),
        ];
        if !bare_first {
            aliases.reverse();
        }

        let (voice, engine) =
            voice_after_switch(aliases, "twitch:alice", viewer_request("kick:1", "alice")).await;

        assert_eq!(
            (voice.as_str(), engine.as_str()),
            ("alpha-1", "alpha"),
            "bare_first={bare_first}: the Kick viewer must keep the bare alias voice",
        );
    }
}

#[tokio::test]
async fn switch_alias_with_scoped_key_applies_to_that_platform_when_both_exist() {
    let (voice, engine) = voice_after_switch(
        vec![
            alias("alice", "alpha", "alpha-1"),
            alias("twitch:alice", "alpha", "alpha-1"),
        ],
        "twitch:alice",
        viewer_request("twitch:1", "alice"),
    )
    .await;

    assert_eq!((voice.as_str(), engine.as_str()), ("beta-1", "beta"));
}

#[tokio::test]
async fn switch_alias_key_matching_is_case_insensitive_except_for_the_exact_id() {
    let alpha = ("alpha-1", "alpha");
    let beta = ("beta-1", "beta");
    let cases = [
        (
            vec![alias("Alice", "alpha", "alpha-1")],
            "twitch:alice",
            viewer_request("kick:1", "alice"),
            beta,
        ),
        (
            vec![
                alias("alice", "alpha", "alpha-1"),
                alias("twitch:Alice", "alpha", "alpha-1"),
            ],
            "twitch:ALICE",
            viewer_request("twitch:1", "alice"),
            beta,
        ),
        (
            vec![
                alias("alice", "alpha", "alpha-1"),
                alias("twitch:Alice", "alpha", "alpha-1"),
            ],
            "twitch:ALICE",
            viewer_request("kick:1", "alice"),
            alpha,
        ),
        (
            vec![
                alias("youtube:UCabc", "alpha", "alpha-1"),
                alias("youtube:ucabc", "alpha", "alpha-1"),
            ],
            "youtube:ucabc",
            viewer_request("youtube:UCabc", "nobody"),
            alpha,
        ),
        (
            vec![
                alias("youtube:UCabc", "alpha", "alpha-1"),
                alias("youtube:ucabc", "alpha", "alpha-1"),
            ],
            "youtube:ucabc",
            viewer_request("youtube:ucabc", "nobody"),
            beta,
        ),
    ];

    for (index, (aliases, key, speaker, expected)) in cases.into_iter().enumerate() {
        let (voice, engine) = voice_after_switch(aliases, key, speaker).await;
        assert_eq!((voice.as_str(), engine.as_str()), expected, "case {index}");
    }
}

#[tokio::test]
async fn alias_commands_apply_in_send_order_and_the_snapshot_follows() {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(
        standard_registry(),
        sink,
        AssignmentStrategy::DeterministicByName,
        vec![],
    );
    let first = alias("v1", "beta", "beta-1");
    let (handle, mut stream) = forge_speak_queue::spawn(QueueConfig::default(), deps);

    handle
        .send(SpeakCommand::SetAlias(first.clone()))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::RemoveAlias(first.id.clone()))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::SetAlias(alias("v1", "alpha", "alpha-1")))
        .await
        .unwrap();
    handle
        .send(SpeakCommand::Enqueue(request("v1", "hello")))
        .await
        .unwrap();

    let (voice, engine) = wait_for_resolved_voice(&mut stream).await;
    let kept: Vec<String> = handle
        .resolver_snapshot()
        .aliases()
        .iter()
        .map(|a| a.voice_id.0.clone())
        .collect();
    assert_eq!(
        ((voice.as_str(), engine.as_str()), kept),
        (("alpha-1", "alpha"), vec!["alpha-1".to_owned()])
    );
}
