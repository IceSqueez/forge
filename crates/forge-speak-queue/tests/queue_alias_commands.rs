#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use forge_speak_queue::{
    QueueConfig, SpeakCommand, SpeakEventStream, SpeakQueueHandle, SpeakRequest,
};
use forge_speech_types::{AliasId, AssignmentStrategy, VoiceAlias};
use forge_speech_types::{EngineId, VoiceId};
use rstest::rstest;

use crate::common::{
    alias, make_deps, recording_sink, request, standard_registry, wait_for_resolved_voice,
};

const ALPHA: (&str, &str) = ("alpha-1", "alpha");
const BETA: (&str, &str) = ("beta-1", "beta");

fn single(voice: &str, engine: &str) -> AssignmentStrategy {
    AssignmentStrategy::Single {
        voice_id: VoiceId(voice.into()),
        engine_id: EngineId(engine.into()),
    }
}

fn spawn_with(
    strategy: AssignmentStrategy,
    aliases: Vec<VoiceAlias>,
) -> (SpeakQueueHandle, SpeakEventStream) {
    let (sink, _plays) = recording_sink();
    let deps = make_deps(standard_registry(), sink, strategy, aliases);
    forge_speak_queue::spawn(QueueConfig::default(), deps)
}

async fn voice_for(
    handle: &SpeakQueueHandle,
    stream: &mut SpeakEventStream,
    speaker: SpeakRequest,
) -> (String, String) {
    handle.send(SpeakCommand::Enqueue(speaker)).await.unwrap();
    wait_for_resolved_voice(stream).await
}

async fn voice_after(
    strategy: AssignmentStrategy,
    aliases: Vec<VoiceAlias>,
    commands: Vec<SpeakCommand>,
    speaker: SpeakRequest,
) -> (String, String) {
    let (handle, mut stream) = spawn_with(strategy, aliases);
    for command in commands {
        handle.send(command).await.unwrap();
    }
    voice_for(&handle, &mut stream, speaker).await
}

fn as_pair(resolved: &(String, String)) -> (&str, &str) {
    (resolved.0.as_str(), resolved.1.as_str())
}

fn switch_to_beta(key: &str) -> SpeakCommand {
    SpeakCommand::SwitchAlias {
        viewer_id: key.into(),
        engine_id: EngineId("beta".into()),
        voice_id: VoiceId("beta-1".into()),
    }
}

fn viewer_request(viewer_id: &str, viewer_name: &str) -> SpeakRequest {
    SpeakRequest {
        viewer_id: viewer_id.into(),
        viewer_name: viewer_name.into(),
        ..request(viewer_id, "hello")
    }
}

async fn voice_after_switch(
    aliases: Vec<VoiceAlias>,
    switch_key: &str,
    speaker: SpeakRequest,
) -> (String, String) {
    voice_after(
        single("alpha-2", "alpha"),
        aliases,
        vec![switch_to_beta(switch_key)],
        speaker,
    )
    .await
}

mod set_alias {
    use super::*;

    #[tokio::test]
    async fn speak_resolves_through_inserted_alias() {
        let resolved = voice_after(
            AssignmentStrategy::DeterministicByName,
            vec![],
            vec![SpeakCommand::SetAlias(alias("v1", "beta", "beta-1"))],
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), BETA);
    }

    #[tokio::test]
    async fn replaces_existing_alias_for_same_viewer_id() {
        let resolved = voice_after(
            AssignmentStrategy::DeterministicByName,
            vec![alias("v1", "alpha", "alpha-1")],
            vec![SpeakCommand::SetAlias(alias("v1", "beta", "beta-1"))],
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), BETA);
    }
}

mod switch_alias {
    use super::*;

    #[tokio::test]
    async fn repoints_existing_viewer_alias() {
        let resolved = voice_after(
            AssignmentStrategy::DeterministicByName,
            vec![alias("v1", "alpha", "alpha-1")],
            vec![switch_to_beta("v1")],
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), BETA);
    }

    #[tokio::test]
    async fn creates_no_alias_when_viewer_has_none() {
        let resolved = voice_after(
            single("alpha-1", "alpha"),
            vec![],
            vec![switch_to_beta("v2")],
            request("v2", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), ALPHA);
    }

    mod scoped_key {
        use super::*;

        #[tokio::test]
        async fn repoints_scoped_alias() {
            let resolved = voice_after_switch(
                vec![alias("twitch:alice", "alpha", "alpha-1")],
                "twitch:alice",
                viewer_request("twitch:1", "alice"),
            )
            .await;

            assert_eq!(as_pair(&resolved), BETA);
        }

        #[tokio::test]
        async fn repoints_bare_alias_when_no_scoped_one_exists() {
            let resolved = voice_after_switch(
                vec![alias("alice", "alpha", "alpha-1")],
                "twitch:alice",
                viewer_request("kick:1", "alice"),
            )
            .await;

            assert_eq!(
                as_pair(&resolved),
                BETA,
                "with no scoped alias the bare one is repointed, so every platform hears the switch",
            );
        }

        #[rstest]
        #[case::bare_listed_first(true)]
        #[case::scoped_listed_first(false)]
        #[tokio::test]
        async fn leaves_bare_alias_when_scoped_one_exists(#[case] bare_first: bool) {
            let mut aliases = vec![
                alias("alice", "alpha", "alpha-1"),
                alias("twitch:alice", "alpha", "alpha-1"),
            ];
            if !bare_first {
                aliases.reverse();
            }

            let resolved =
                voice_after_switch(aliases, "twitch:alice", viewer_request("kick:1", "alice"))
                    .await;

            assert_eq!(as_pair(&resolved), ALPHA);
        }

        #[tokio::test]
        async fn repoints_its_platform_when_bare_and_scoped_both_exist() {
            let resolved = voice_after_switch(
                vec![
                    alias("alice", "alpha", "alpha-1"),
                    alias("twitch:alice", "alpha", "alpha-1"),
                ],
                "twitch:alice",
                viewer_request("twitch:1", "alice"),
            )
            .await;

            assert_eq!(as_pair(&resolved), BETA);
        }
    }

    #[rstest]
    #[case::bare_name_ignores_case(
        vec![alias("Alice", "alpha", "alpha-1")],
        "twitch:alice",
        viewer_request("kick:1", "alice"),
        BETA
    )]
    #[case::scoped_name_ignores_case(
        vec![alias("alice", "alpha", "alpha-1"), alias("twitch:Alice", "alpha", "alpha-1")],
        "twitch:ALICE",
        viewer_request("twitch:1", "alice"),
        BETA
    )]
    #[case::scoped_name_spares_other_platform(
        vec![alias("alice", "alpha", "alpha-1"), alias("twitch:Alice", "alpha", "alpha-1")],
        "twitch:ALICE",
        viewer_request("kick:1", "alice"),
        ALPHA
    )]
    #[case::exact_id_of_other_case_untouched(
        vec![alias("youtube:UCabc", "alpha", "alpha-1"), alias("youtube:ucabc", "alpha", "alpha-1")],
        "youtube:ucabc",
        viewer_request("youtube:UCabc", "nobody"),
        ALPHA
    )]
    #[case::exact_id_of_same_case_repointed(
        vec![alias("youtube:UCabc", "alpha", "alpha-1"), alias("youtube:ucabc", "alpha", "alpha-1")],
        "youtube:ucabc",
        viewer_request("youtube:ucabc", "nobody"),
        BETA
    )]
    #[tokio::test]
    async fn key_matches_ignoring_case_except_exact_id(
        #[case] aliases: Vec<VoiceAlias>,
        #[case] key: &str,
        #[case] speaker: SpeakRequest,
        #[case] expected: (&str, &str),
    ) {
        let resolved = voice_after_switch(aliases, key, speaker).await;

        assert_eq!(as_pair(&resolved), expected);
    }
}

#[tokio::test]
async fn set_strategy_repoints_live_fallback_for_aliasless_viewers() {
    let resolved = voice_after(
        single("alpha-1", "alpha"),
        vec![],
        vec![SpeakCommand::SetStrategy(single("beta-1", "beta"))],
        request("v1", "hello"),
    )
    .await;

    assert_eq!(as_pair(&resolved), BETA);
}

mod remove_alias {
    use super::*;

    #[tokio::test]
    async fn falls_back_to_strategy_voice_once_alias_is_removed() {
        let target = alias("v1", "beta", "beta-1");
        let target_id = target.id.clone();

        let resolved = voice_after(
            single("alpha-1", "alpha"),
            vec![target],
            vec![SpeakCommand::RemoveAlias(target_id)],
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), ALPHA);
    }

    #[tokio::test]
    async fn leaves_existing_alias_when_id_is_absent() {
        let resolved = voice_after(
            single("alpha-1", "alpha"),
            vec![alias("v1", "beta", "beta-1")],
            vec![SpeakCommand::RemoveAlias(AliasId::generate())],
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), BETA);
    }
}

mod replace_aliases {
    use super::*;

    #[rstest]
    #[case::drops_alias_missing_from_new_set("v1", ALPHA)]
    #[case::adds_alias_from_new_set("v2", BETA)]
    #[tokio::test]
    async fn resolves_viewer_against_new_set(#[case] viewer: &str, #[case] expected: (&str, &str)) {
        let resolved = voice_after(
            single("alpha-1", "alpha"),
            vec![alias("v1", "beta", "beta-1")],
            vec![SpeakCommand::ReplaceAliases(vec![alias(
                "v2", "beta", "beta-1",
            )])],
            request(viewer, "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), expected);
    }
}

mod command_order {
    use super::*;

    fn set_remove_set() -> Vec<SpeakCommand> {
        let first = alias("v1", "beta", "beta-1");
        let first_id = first.id.clone();
        vec![
            SpeakCommand::SetAlias(first),
            SpeakCommand::RemoveAlias(first_id),
            SpeakCommand::SetAlias(alias("v1", "alpha", "alpha-1")),
        ]
    }

    #[tokio::test]
    async fn speak_resolves_through_last_sent_alias() {
        let resolved = voice_after(
            AssignmentStrategy::DeterministicByName,
            vec![],
            set_remove_set(),
            request("v1", "hello"),
        )
        .await;

        assert_eq!(as_pair(&resolved), ALPHA);
    }

    #[tokio::test]
    async fn resolver_snapshot_holds_only_last_sent_alias() {
        let (handle, mut stream) = spawn_with(AssignmentStrategy::DeterministicByName, vec![]);
        for command in set_remove_set() {
            handle.send(command).await.unwrap();
        }
        voice_for(&handle, &mut stream, request("v1", "hello")).await;

        let kept: Vec<String> = handle
            .resolver_snapshot()
            .aliases()
            .iter()
            .map(|a| a.voice_id.0.clone())
            .collect();
        assert_eq!(kept, vec!["alpha-1".to_owned()]);
    }
}
