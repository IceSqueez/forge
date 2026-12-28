#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
mod common;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use common::{
    FakeObs, Recorder, Reply, SCENE, SCENE_UUID, SNAPSHOT_ITEM_ID, SOURCE, Seen,
    completes_every_handshake, connect_to, connect_with_timing, connected, fast_retries,
    page_source_audio_db, spawn_fake_obs, standard_reply,
};
use forge_obs::{ObsClient, ObsError, ObsSink, ObsTiming};
use forge_test_support::settle_until;
use forge_types::{MessageArg, Variant, VerbatimText};
use rstest::rstest;
use serde_json::{Map, Value, json};

const ONE_POLL_PER_CONNECTION: Duration = Duration::from_secs(3600);
const INPUT: &str = "Mic";
const FILTER: &str = "Color";
const TRANSITION: &str = "Fade";
const PROFILE: &str = "Streaming";
const COLLECTION: &str = "Collab";
const CAPTION: &str = "hello chat";
const SCREENSHOT_PATH: &str = "/captures/shot.png";
const SCREENSHOT_FORMAT: &str = "png";
const RECORD_DIRECTORY: &str = "/captures";
const REFRESH_BUTTON: &str = "refreshnocache";
const MEDIA_RESTART: &str = "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_RESTART";
const VOLUME_DB: f64 = -6.5;
const RECORDED_MS: i64 = 1500;
const STREAMED_MS: i64 = 2500;
const OBS_STUDIO_MODE_NOT_ACTIVE: u16 = 506;

type Sent<'a, T> = Pin<Box<dyn Future<Output = Result<T, ObsError>> + Send + 'a>>;
type Command = for<'a> fn(&'a ObsClient) -> Sent<'a, ()>;
type Query = for<'a> fn(&'a ObsClient) -> Sent<'a, Variant>;

fn command(send: Command) -> Command {
    send
}

fn query(send: Query) -> Query {
    send
}

fn zero_output_counters() -> Value {
    json!({ "outputBytes": 0, "outputTimecode": "00:00:00.000" })
}

fn with_output_counters(mut fields: Value) -> Value {
    let counters = zero_output_counters();
    for (key, value) in counters.as_object().unwrap() {
        fields[key] = value.clone();
    }
    fields
}

fn answers(request_type: &str) -> Reply {
    match request_type {
        "StopRecord" => Reply::Answer(json!({ "outputPath": "/captures/run.mkv" })),
        "ToggleRecordPause" => Reply::Answer(json!({ "outputPaused": true })),
        "GetSceneList" => Reply::Answer(json!({
            "currentProgramSceneName": SCENE,
            "currentProgramSceneUuid": SCENE_UUID,
            "scenes": [{ "sceneName": SCENE, "sceneUuid": SCENE_UUID, "sceneIndex": 0 }],
        })),
        "GetCurrentProgramScene" => Reply::Answer(json!({
            "sceneName": SCENE,
            "sceneUuid": SCENE_UUID,
        })),
        "GetInputList" => Reply::Answer(json!({
            "inputs": [{
                "inputName": INPUT,
                "inputUuid": SCENE_UUID,
                "inputKind": "pulse_input_capture",
                "unversionedInputKind": "pulse_input_capture",
            }],
        })),
        "GetRecordStatus" => Reply::Answer(with_output_counters(json!({
            "outputActive": true,
            "outputPaused": false,
            "outputDuration": RECORDED_MS,
        }))),
        "GetStreamStatus" => Reply::Answer(with_output_counters(json!({
            "outputActive": true,
            "outputReconnecting": false,
            "outputDuration": STREAMED_MS,
            "outputCongestion": 0.0,
            "outputSkippedFrames": 0,
            "outputTotalFrames": 0,
        }))),
        "GetInputSettings" => Reply::Answer(json!({
            "inputKind": "browser_source",
            "inputSettings": {
                "url": null,
                "width": 1920,
                "tagged": { "type": "Int", "value": 7 },
            },
        })),
        other if other.starts_with("Get") => standard_reply(other),
        _ => Reply::Answer(Value::Null),
    }
}

async fn session_answering(script: fn(Seen<'_>) -> Reply) -> (FakeObs, Arc<ObsClient>) {
    let fake = spawn_fake_obs(completes_every_handshake, Arc::new(script)).await;
    let client = connect_to(&fake, &Recorder::default()).await;
    connected(&client).await;
    (fake, client)
}

async fn answering_session() -> (FakeObs, Arc<ObsClient>) {
    let fake = spawn_fake_obs(
        completes_every_handshake,
        Arc::new(|seen: Seen<'_>| answers(seen.request_type)),
    )
    .await;
    let timing = ObsTiming {
        stats_poll_interval: ONE_POLL_PER_CONNECTION,
        ..fast_retries()
    };
    let client = connect_with_timing(&fake, &Recorder::default(), timing).await;
    connected(&client).await;
    settle_until(
        "the connect-time catalog load and first stats poll finished",
        || {
            fake.log.count(0, "GetStats") >= 1
                && fake.log.count(0, "GetStreamStatus") >= 2
                && fake.log.count(0, "GetRecordStatus") >= 2
        },
    )
    .await;
    (fake, client)
}

async fn sole_request_data<T>(
    fake: &FakeObs,
    request_type: &str,
    work: impl Future<Output = Result<T, ObsError>>,
) -> (T, Value) {
    let before = fake.log.count(0, request_type);
    let outcome = work
        .await
        .unwrap_or_else(|error| panic!("{request_type} failed: {error:?}"));
    let requests = fake.log.requests_of(0, &[request_type]);
    let [(_, data)] = &requests[before..] else {
        panic!("{request_type} went out {} times", requests.len() - before);
    };
    (outcome, data.clone())
}

fn settings_with_null_and_a_type_value_object() -> Map<String, Value> {
    let Value::Object(settings) = json!({
        "url": null,
        "tagged": { "type": "Int", "value": 7 },
        "nested": { "keep": null, "items": [1, null] },
    }) else {
        unreachable!("the literal is an object");
    };
    settings
}

fn object(fields: impl IntoIterator<Item = (&'static str, Variant)>) -> Variant {
    Variant::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn names(values: Vec<String>) -> Variant {
    Variant::Array(values.into_iter().map(Variant::String).collect())
}

fn rejecting(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "SetCurrentProgramScene"
        | "SetSceneItemEnabled"
        | "GetSceneItemId"
        | "SetInputVolume"
        | "SetInputSettings"
        | "GetRecordStatus"
        | "GetInputSettings"
        | "SetCurrentProfile"
        | "SetCurrentSceneCollection"
        | "StartStream"
        | "SaveReplayBuffer"
        | "StartVirtualCam"
        | "SetSourceFilterEnabled"
        | "TriggerMediaInputAction"
        | "SaveSourceScreenshot"
        | "SetCurrentSceneTransition"
        | "SendStreamCaption" => Reply::Reject,
        "SetCurrentPreviewScene" | "TriggerStudioModeTransition" => {
            Reply::RejectWith(OBS_STUDIO_MODE_NOT_ACTIVE)
        }
        other => answers(other),
    }
}

mod commands {
    use super::*;

    #[tokio::test]
    async fn send_documented_request() {
        let commands: [(Command, &str, Value); 29] = [
            (
                command(|c| c.set_scene(SCENE)),
                "SetCurrentProgramScene",
                json!({ "sceneName": SCENE }),
            ),
            (
                command(|c| c.set_preview_scene(SCENE)),
                "SetCurrentPreviewScene",
                json!({ "sceneName": SCENE }),
            ),
            (
                command(|c| c.set_source_visible(SCENE, SOURCE, false)),
                "SetSceneItemEnabled",
                json!({
                    "sceneName": SCENE,
                    "sceneItemId": SNAPSHOT_ITEM_ID,
                    "sceneItemEnabled": false,
                }),
            ),
            (
                command(|c| c.set_source_locked(SCENE, SOURCE, true)),
                "SetSceneItemLocked",
                json!({
                    "sceneName": SCENE,
                    "sceneItemId": SNAPSHOT_ITEM_ID,
                    "sceneItemLocked": true,
                }),
            ),
            (
                command(|c| c.set_input_mute(INPUT, true)),
                "SetInputMute",
                json!({ "inputName": INPUT, "inputMuted": true }),
            ),
            (
                command(|c| c.set_input_volume_db(INPUT, VOLUME_DB)),
                "SetInputVolume",
                json!({ "inputName": INPUT, "inputVolumeDb": VOLUME_DB }),
            ),
            (
                command(|c| c.set_current_scene_transition(TRANSITION)),
                "SetCurrentSceneTransition",
                json!({ "transitionName": TRANSITION }),
            ),
            (
                command(|c| c.send_stream_caption(CAPTION)),
                "SendStreamCaption",
                json!({ "captionText": CAPTION }),
            ),
            (
                command(|c| c.set_studio_mode(true)),
                "SetStudioModeEnabled",
                json!({ "studioModeEnabled": true }),
            ),
            (
                command(|c| c.set_source_filter_enabled(SOURCE, FILTER, true)),
                "SetSourceFilterEnabled",
                json!({ "sourceName": SOURCE, "filterName": FILTER, "filterEnabled": true }),
            ),
            (
                command(|c| c.refresh_browser_source(INPUT)),
                "PressInputPropertiesButton",
                json!({ "inputName": INPUT, "propertyName": REFRESH_BUTTON }),
            ),
            (
                command(|c| c.restart_media_input(INPUT)),
                "TriggerMediaInputAction",
                json!({ "inputName": INPUT, "mediaAction": MEDIA_RESTART }),
            ),
            (
                command(|c| c.save_source_screenshot(SOURCE, SCREENSHOT_PATH, SCREENSHOT_FORMAT)),
                "SaveSourceScreenshot",
                json!({
                    "sourceName": SOURCE,
                    "imageFormat": SCREENSHOT_FORMAT,
                    "imageFilePath": SCREENSHOT_PATH,
                }),
            ),
            (
                command(|c| c.set_record_directory(RECORD_DIRECTORY)),
                "SetRecordDirectory",
                json!({ "recordDirectory": RECORD_DIRECTORY }),
            ),
            (
                command(|c| c.set_current_profile(PROFILE)),
                "SetCurrentProfile",
                json!({ "profileName": PROFILE }),
            ),
            (
                command(|c| c.set_current_scene_collection(COLLECTION)),
                "SetCurrentSceneCollection",
                json!({ "sceneCollectionName": COLLECTION }),
            ),
            (command(|c| c.start_record()), "StartRecord", Value::Null),
            (command(|c| c.stop_record()), "StopRecord", Value::Null),
            (command(|c| c.pause_record()), "PauseRecord", Value::Null),
            (command(|c| c.resume_record()), "ResumeRecord", Value::Null),
            (
                command(|c| c.toggle_record_pause()),
                "ToggleRecordPause",
                Value::Null,
            ),
            (command(|c| c.start_stream()), "StartStream", Value::Null),
            (command(|c| c.stop_stream()), "StopStream", Value::Null),
            (
                command(|c| c.start_replay_buffer()),
                "StartReplayBuffer",
                Value::Null,
            ),
            (
                command(|c| c.stop_replay_buffer()),
                "StopReplayBuffer",
                Value::Null,
            ),
            (
                command(|c| c.save_replay_buffer()),
                "SaveReplayBuffer",
                Value::Null,
            ),
            (
                command(|c| c.trigger_studio_transition()),
                "TriggerStudioModeTransition",
                Value::Null,
            ),
            (
                command(|c| c.start_virtual_cam()),
                "StartVirtualCam",
                Value::Null,
            ),
            (
                command(|c| c.stop_virtual_cam()),
                "StopVirtualCam",
                Value::Null,
            ),
        ];
        let (fake, client) = answering_session().await;

        let mut sent = Vec::new();
        for (send, request_type, _) in &commands {
            let ((), data) = sole_request_data(&fake, request_type, send(&client)).await;
            sent.push((*request_type, data));
        }

        let expected: Vec<(&str, Value)> = commands
            .into_iter()
            .map(|(_, request_type, data)| (request_type, data))
            .collect();
        assert_eq!(sent, expected);
    }
}

mod queries {
    use super::*;

    #[rstest]
    #[case::get_scene_list(query(|c| {
                Box::pin(async move {
                    let scenes = c.get_scene_list().await?;
                    Ok(object([
                        ("all_names", names(scenes.names)),
                        ("current", Variant::String(scenes.current)),
                    ]))
                })
            }), "GetSceneList", Value::Null, object([
                ("all_names", Variant::Array(vec![text(SCENE)])),
                ("current", text(SCENE)),
            ]))]
    #[case::get_input_list(query(|c| {
                Box::pin(
                    async move { Ok(object([("all_names", names(c.get_input_list().await?))])) },
                )
            }), "GetInputList", json!({}), object([("all_names", Variant::Array(vec![text(INPUT)]))]))]
    #[case::get_record_status(query(|c| {
                Box::pin(async move {
                    let status = c.get_record_status().await?;
                    Ok(object([
                        ("is_active", Variant::Bool(status.active)),
                        ("is_paused", Variant::Bool(status.paused)),
                        ("duration_ms", Variant::Int(status.duration_ms)),
                    ]))
                })
            }), "GetRecordStatus", Value::Null, object([
                ("is_active", Variant::Bool(true)),
                ("is_paused", Variant::Bool(false)),
                ("duration_ms", Variant::Int(RECORDED_MS)),
            ]))]
    #[case::get_stream_status(query(|c| {
                Box::pin(async move {
                    let status = c.get_stream_status().await?;
                    Ok(object([
                        ("is_active", Variant::Bool(status.active)),
                        ("duration_ms", Variant::Int(status.duration_ms)),
                    ]))
                })
            }), "GetStreamStatus", Value::Null, object([
                ("is_active", Variant::Bool(true)),
                ("duration_ms", Variant::Int(STREAMED_MS)),
            ]))]
    #[case::get_current_program_scene(query(|c| {
                Box::pin(async move {
                    let scene = c.get_current_scene().await?;
                    Ok(Variant::String(scene))
                })
            }), "GetCurrentProgramScene", Value::Null, text(SCENE))]
    #[case::get_input_settings(query(|c| {
                Box::pin(async move {
                    let input = c.get_input_settings(INPUT).await?;
                    Ok(object([
                        ("settings", input.settings),
                        ("kind", Variant::String(input.kind)),
                    ]))
                })
            }), "GetInputSettings", json!({ "inputName": INPUT }), object([
                (
                    "settings",
                    object([
                        ("width", Variant::Int(1920)),
                        (
                            "tagged",
                            object([("type", text("Int")), ("value", Variant::Int(7))]),
                        ),
                    ]),
                ),
                ("kind", text("browser_source")),
            ]))]
    #[tokio::test]
    async fn round_trip_documented_request(
        #[case] send: Query,
        #[case] request_type: &str,
        #[case] expected_data: Value,
        #[case] expected_result: Variant,
    ) {
        let (fake, client) = answering_session().await;

        let (result, sent) = sole_request_data(&fake, request_type, send(&client)).await;

        assert_eq!((sent, result), (expected_data, expected_result));
    }
}

mod set_input_settings {
    use super::*;

    #[rstest]
    #[case::overlay(true)]
    #[case::replace(false)]
    #[tokio::test]
    async fn sends_settings_verbatim(#[case] overlay: bool) {
        let settings = settings_with_null_and_a_type_value_object();
        let (fake, client) = answering_session().await;

        let work = client.set_input_settings(INPUT, &settings, overlay);
        let ((), sent) = sole_request_data(&fake, "SetInputSettings", work).await;

        assert_eq!(
            sent,
            json!({ "inputName": INPUT, "inputSettings": settings, "overlay": overlay }),
        );
    }
}

mod item_ids {
    use super::*;

    #[tokio::test]
    async fn looks_up_uncached_id_once() {
        const UNCACHED_SOURCE: &str = "Overlay";
        let (fake, client) = answering_session().await;

        for visible in [true, false] {
            client
                .set_source_visible(SCENE, UNCACHED_SOURCE, visible)
                .await
                .unwrap();
        }

        let lookups = fake.log.requests_of(0, &["GetSceneItemId"]);
        assert_eq!(
            lookups,
            [(
                "GetSceneItemId".to_owned(),
                json!({ "sceneName": SCENE, "sourceName": UNCACHED_SOURCE }),
            )]
        );
    }

    #[tokio::test]
    async fn forgets_ids_when_collection_switch_rejected() {
        let script = |seen: Seen<'_>| match seen.request_type {
            "SetCurrentSceneCollection" => Reply::Reject,
            other => answers(other),
        };
        let (fake, client) = session_answering(script).await;

        let switched = client.set_current_scene_collection(COLLECTION).await;
        assert!(switched.is_err());
        client
            .set_source_visible(SCENE, SOURCE, true)
            .await
            .unwrap();

        assert_eq!(fake.log.count(0, "GetSceneItemId"), 1);
    }
}

mod set_input_volume {
    use super::*;

    #[tokio::test]
    async fn updates_catalog_level_when_accepted() {
        let script = |seen: Seen<'_>| match seen.request_type {
            "GetSceneItemList" => standard_reply("GetSceneItemList"),
            other => answers(other),
        };
        let (_fake, client) = session_answering(script).await;

        client.set_input_volume_db(SOURCE, VOLUME_DB).await.unwrap();

        assert_eq!(
            page_source_audio_db(&client),
            Some(MessageArg::from(VerbatimText::new(format!(
                "{VOLUME_DB:.1}"
            ))))
        );
    }

    #[tokio::test]
    async fn keeps_catalog_level_when_rejected() {
        let (_fake, client) = session_answering(rejecting).await;
        let before = page_source_audio_db(&client);

        let outcome = client.set_input_volume_db(SOURCE, VOLUME_DB).await;

        assert!(outcome.is_err());
        assert_eq!(page_source_audio_db(&client), before);
    }
}

mod rejections {
    use super::*;

    #[tokio::test]
    async fn name_failing_request() {
        let commands: [(Command, &str); 16] = [
            (command(|c| c.set_scene(SCENE)), "SetCurrentProgramScene"),
            (
                command(|c| c.set_source_visible(SCENE, SOURCE, true)),
                "SetSceneItemEnabled",
            ),
            (
                command(|c| c.set_source_visible(SCENE, "Overlay", true)),
                "GetSceneItemId",
            ),
            (
                command(|c| c.set_input_volume_db(INPUT, VOLUME_DB)),
                "SetInputVolume",
            ),
            (
                command(|c| c.set_current_profile(PROFILE)),
                "SetCurrentProfile",
            ),
            (
                command(|c| c.set_current_scene_collection(COLLECTION)),
                "SetCurrentSceneCollection",
            ),
            (command(|c| c.start_stream()), "StartStream"),
            (command(|c| c.save_replay_buffer()), "SaveReplayBuffer"),
            (command(|c| c.start_virtual_cam()), "StartVirtualCam"),
            (
                command(|c| c.set_source_filter_enabled(SOURCE, FILTER, true)),
                "SetSourceFilterEnabled",
            ),
            (
                command(|c| c.restart_media_input(INPUT)),
                "TriggerMediaInputAction",
            ),
            (
                command(|c| c.save_source_screenshot(SOURCE, SCREENSHOT_PATH, SCREENSHOT_FORMAT)),
                "SaveSourceScreenshot",
            ),
            (
                command(|c| c.set_current_scene_transition(TRANSITION)),
                "SetCurrentSceneTransition",
            ),
            (
                command(|c| c.send_stream_caption(CAPTION)),
                "SendStreamCaption",
            ),
            (
                command(|c| Box::pin(async move { c.get_record_status().await.map(|_| ()) })),
                "GetRecordStatus",
            ),
            (
                command(|c| Box::pin(async move { c.get_input_settings(INPUT).await.map(|_| ()) })),
                "GetInputSettings",
            ),
        ];
        let (_fake, client) = session_answering(rejecting).await;

        let mut named = Vec::new();
        for (send, _) in &commands {
            named.push(match send(&client).await {
                Err(ObsError::Request { request_type, .. }) => Some(request_type),
                _ => None,
            });
        }

        let expected: Vec<Option<String>> = commands
            .into_iter()
            .map(|(_, request_type)| Some(request_type.to_owned()))
            .collect();
        assert_eq!(named, expected);
    }

    #[rstest]
    #[case::set_preview_scene(command(|c| c.set_preview_scene(SCENE)))]
    #[case::trigger_studio_transition(command(|c| c.trigger_studio_transition()))]
    #[tokio::test]
    async fn map_to_studio_mode_inactive(#[case] send: Command) {
        let (_fake, client) = session_answering(rejecting).await;

        let outcome = send(&client).await;

        assert!(
            matches!(outcome, Err(ObsError::StudioModeInactive)),
            "{outcome:?}"
        );
    }
}

mod get_input_settings {
    use super::*;

    #[tokio::test]
    async fn returns_protocol_error_when_settings_not_object() {
        let script = |seen: Seen<'_>| match seen.request_type {
            "GetInputSettings" => Reply::Answer(json!({
                "inputKind": "browser_source",
                "inputSettings": [1, 2],
            })),
            other => answers(other),
        };
        let (_fake, client) = session_answering(script).await;

        let outcome = client.get_input_settings(INPUT).await;

        assert!(
            matches!(outcome, Err(ObsError::Protocol(_))),
            "got {outcome:?}"
        );
    }
}
