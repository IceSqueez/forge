#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use common::{
    FakeObs, Recorder, Reply, SCENE_UUID, Seen, completes_every_handshake, connect_to, event_frame,
    settle_until, settle_until_async, spawn_fake_obs, standard_reply,
};
use forge_obs::vocabulary::event_kinds::AUDIO_SOURCE_MUTE_CHANGED;
use forge_obs::{ObsClient, ObsSink};
use forge_platform_core::{
    BuiltinOptionSource, CollectionOutcome, CollectionRevisions, OptionEntry, OptionListId,
    RevisionWait,
};
use futures_util::FutureExt as _;
use rstest::rstest;
use serde_json::{Value, json};

const SCENE_NAMES: &str = "obs.scene_names";
const SOURCE_NAMES: &str = "obs.source_names";
const INPUT_NAMES: &str = "obs.input_names";
const AUDIO_INPUTS: &str = "obs.audio_inputs";
const AUDIO_INPUT_NAMES: &str = "obs.audio_input_names";
const HANG_GUARD: Duration = Duration::from_secs(90);

const STUDIO_SCENES: [&str; 3] = ["Main", "Broken", "Outro"];

fn listed_scene(seen: Seen<'_>) -> &'static str {
    STUDIO_SCENES[seen.nth % STUDIO_SCENES.len()]
}

fn scene_list() -> Reply {
    let scenes: Vec<Value> = STUDIO_SCENES
        .iter()
        .enumerate()
        .map(|(index, name)| {
            json!({ "sceneName": name, "sceneUuid": SCENE_UUID, "sceneIndex": index })
        })
        .collect();
    Reply::Answer(json!({ "scenes": scenes }))
}

fn camera_of(scene: &str) -> Reply {
    Reply::Answer(json!({
        "sceneItems": [{
            "sceneItemId": 1,
            "sceneItemIndex": 0,
            "sourceName": format!("{scene} Camera"),
            "sourceType": "OBS_SOURCE_TYPE_INPUT",
            "inputKind": "browser_source",
            "isGroup": null,
        }],
    }))
}

fn audio_inputs() -> Reply {
    let inputs: Vec<Value> = ["Mic", "Desktop Audio"]
        .iter()
        .map(|name| {
            json!({
                "inputName": name,
                "inputUuid": SCENE_UUID,
                "inputKind": "pulse_input_capture",
                "unversionedInputKind": "pulse_input_capture",
            })
        })
        .collect();
    Reply::Answer(json!({ "inputs": inputs }))
}

fn healthy_studio(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "GetSceneList" => scene_list(),
        "GetInputList" => audio_inputs(),
        "GetSceneItemList" => camera_of(listed_scene(seen)),
        other => standard_reply(other),
    }
}

async fn resolved(client: &ObsClient, list: &str) -> CollectionOutcome<Vec<OptionEntry>> {
    client
        .resolve(&OptionListId::new(list), &BTreeMap::new())
        .await
}

async fn names(client: &ObsClient, list: &str) -> Vec<String> {
    resolved(client, list)
        .await
        .map(|entries| entries.into_iter().map(|entry| entry.value).collect())
        .unwrap_or_default()
}

async fn catalog_reached(client: &ObsClient, ready_list: &str) {
    settle_until_async("the catalog reached the option source", || async {
        !names(client, ready_list).await.is_empty()
    })
    .await;
}

async fn loaded_studio(
    script: fn(Seen<'_>) -> Reply,
    ready_list: &str,
) -> (FakeObs, Arc<ObsClient>) {
    let fake = spawn_fake_obs(completes_every_handshake, Arc::new(script)).await;
    let client = connect_to(&fake, &Recorder::default()).await;
    catalog_reached(&client, ready_list).await;
    (fake, client)
}

fn rejecting_scene_list(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "GetSceneList" => Reply::Reject,
        _ => healthy_studio(seen),
    }
}

fn rejecting_input_list(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "GetInputList" => Reply::Reject,
        _ => healthy_studio(seen),
    }
}

fn rejecting_broken_scene_items(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "GetSceneItemList" if listed_scene(seen) == "Broken" => Reply::Reject,
        _ => healthy_studio(seen),
    }
}

fn moved(revisions: &mut CollectionRevisions) -> bool {
    revisions.changed().now_or_never() == Some(RevisionWait::Changed)
}

fn mute_changed() -> Value {
    event_frame(
        "InputMuteStateChanged",
        json!({ "inputName": "Mic", "inputUuid": SCENE_UUID, "inputMuted": true }),
    )
}

fn scene_created() -> Value {
    event_frame(
        "SceneCreated",
        json!({ "sceneName": "Created", "sceneUuid": SCENE_UUID, "isGroup": false }),
    )
}

const SCENE_SWITCH_THAT_CREATES_A_SCENE: usize = 2;

fn events_on_each_scene_switch(seen: Seen<'_>) -> Reply {
    if seen.request_type != "SetCurrentProgramScene" {
        return healthy_studio(seen);
    }
    let event = if seen.nth == SCENE_SWITCH_THAT_CREATES_A_SCENE {
        scene_created()
    } else {
        mute_changed()
    };
    Reply::EventsFirst(vec![event], Box::new(Reply::Answer(Value::Null)))
}

async fn wait_for_mutes(recorder: &Recorder, count: usize) {
    settle_until("the mute events reached the bus", || {
        recorder
            .kinds()
            .iter()
            .filter(|kind| *kind == AUDIO_SOURCE_MUTE_CHANGED)
            .count()
            >= count
    })
    .await;
}

mod editor_lists {
    use super::*;

    #[tokio::test]
    async fn resolve_names_when_connected() {
        let (_fake, client) = loaded_studio(healthy_studio, SCENE_NAMES).await;
        let lists = [
            SCENE_NAMES,
            SOURCE_NAMES,
            INPUT_NAMES,
            AUDIO_INPUTS,
            AUDIO_INPUT_NAMES,
        ];

        let mut resolved_names = Vec::new();
        for list in lists {
            resolved_names.push((list, names(&client, list).await));
        }

        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(
            resolved_names,
            vec![
                (SCENE_NAMES, owned(&["Main", "Broken", "Outro"])),
                (
                    SOURCE_NAMES,
                    owned(&["Main Camera", "Broken Camera", "Outro Camera"])
                ),
                (
                    INPUT_NAMES,
                    owned(&[
                        "Main Camera",
                        "Broken Camera",
                        "Outro Camera",
                        "Mic",
                        "Desktop Audio"
                    ])
                ),
                (AUDIO_INPUTS, owned(&["Mic", "Desktop Audio"])),
                (AUDIO_INPUT_NAMES, owned(&["Mic", "Desktop Audio"])),
            ]
        );
    }

    #[rstest]
    #[case::scene_list_rejected(
        rejecting_scene_list,
        SCENE_NAMES,
        AUDIO_INPUT_NAMES,
        vec!["Mic", "Desktop Audio"]
    )]
    #[case::input_list_rejected(
        rejecting_input_list,
        AUDIO_INPUT_NAMES,
        SCENE_NAMES,
        vec!["Main", "Broken", "Outro"]
    )]
    #[tokio::test]
    async fn survive_rejected_listing(
        #[case] script: fn(Seen<'_>) -> Reply,
        #[case] rejected_list: &str,
        #[case] kept_list: &str,
        #[case] kept_names: Vec<&str>,
    ) {
        let (_fake, client) = loaded_studio(script, kept_list).await;

        assert_eq!(
            (
                resolved(&client, rejected_list).await,
                names(&client, kept_list).await,
            ),
            (
                Ok(Vec::new()),
                kept_names
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            )
        );
    }

    #[tokio::test]
    async fn keep_other_scenes_when_item_list_rejected() {
        let (_fake, client) = loaded_studio(rejecting_broken_scene_items, SOURCE_NAMES).await;

        assert_eq!(
            names(&client, SOURCE_NAMES).await,
            ["Main Camera", "Outro Camera"]
        );
    }
}

mod option_revision {
    use super::*;

    async fn settled_session() -> (FakeObs, Arc<ObsClient>, Recorder) {
        let fake = spawn_fake_obs(
            completes_every_handshake,
            Arc::new(events_on_each_scene_switch),
        )
        .await;
        let recorder = Recorder::default();
        let client = connect_to(&fake, &recorder).await;
        catalog_reached(&client, SCENE_NAMES).await;
        client.set_scene("Main").await.unwrap();
        wait_for_mutes(&recorder, 1).await;
        (fake, client, recorder)
    }

    #[tokio::test]
    async fn stays_when_input_muted() {
        let (_fake, client, recorder) = settled_session().await;
        let mut revisions = client.revisions();

        client.set_scene("Main").await.unwrap();
        wait_for_mutes(&recorder, 2).await;

        assert!(!moved(&mut revisions));
    }

    #[tokio::test]
    async fn moves_when_scene_created() {
        let (_fake, client, recorder) = settled_session().await;
        client.set_scene("Main").await.unwrap();
        wait_for_mutes(&recorder, 2).await;
        let mut revisions = client.revisions();

        client.set_scene("Main").await.unwrap();

        assert_eq!(
            tokio::time::timeout(HANG_GUARD, revisions.changed())
                .await
                .ok(),
            Some(RevisionWait::Changed)
        );
    }
}
