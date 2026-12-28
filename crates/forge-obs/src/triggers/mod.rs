mod audio_source;
mod audio_source_balance_changed;
mod audio_source_mute_changed;
mod audio_source_sync_offset_changed;
mod audio_source_volume_changed;
mod collection_list_changed;
mod connection_auth_failed;
mod connection_connected;
mod connection_disconnected;
mod families;
mod filter_created;
mod filter_enabled_changed;
mod filter_removed;
mod lifecycle;
mod profile_current_changed;
mod profile_list_changed;
mod record_file_changed;
mod record_starting;
mod record_status_changed;
mod scene_collection_changed;
mod scene_collection_changing;
mod scene_created;
mod scene_current_changed;
mod scene_list_changed;
mod scene_preview_changed;
mod scene_removed;
mod scene_renamed;
mod source_input_created;
mod source_input_removed;
mod source_input_renamed;
mod source_scene_item_created;
mod source_scene_item_lock_changed;
mod source_scene_item_removed;
mod source_scene_item_visibility_changed;
mod stream_starting;
mod stream_status_changed;
mod studio_enabled;
mod transition_started;
mod virtualcam_started;
mod virtualcam_status_changed;
mod virtualcam_stopped;

use forge_registry::EventTriggerSpec;
use forge_registry::{RegistryError, TriggerRegistry};

const TRIGGERS: &[&EventTriggerSpec] = &[
    &connection_auth_failed::CONNECTION_AUTH_FAILED,
    &connection_connected::CONNECTION_CONNECTED,
    &connection_disconnected::CONNECTION_DISCONNECTED,
    &scene_current_changed::SCENE_CURRENT_CHANGED,
    &scene_created::SCENE_CREATED,
    &scene_removed::SCENE_REMOVED,
    &scene_renamed::SCENE_RENAMED,
    &audio_source_mute_changed::AUDIO_SOURCE_MUTE_CHANGED,
    &audio_source_volume_changed::AUDIO_SOURCE_VOLUME_CHANGED,
    &audio_source_balance_changed::AUDIO_SOURCE_BALANCE_CHANGED,
    &audio_source_sync_offset_changed::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
    &scene_preview_changed::SCENE_PREVIEW_CHANGED,
    &scene_list_changed::SCENE_LIST_CHANGED,
    &scene_collection_changing::SCENE_COLLECTION_CHANGING,
    &scene_collection_changed::SCENE_COLLECTION_CHANGED,
    &collection_list_changed::COLLECTION_LIST_CHANGED,
    &profile_current_changed::PROFILE_CURRENT_CHANGED,
    &profile_list_changed::PROFILE_LIST_CHANGED,
    &stream_starting::STREAM_STARTING,
    &lifecycle::STREAMING_STARTED,
    &lifecycle::STREAMING_STOPPING,
    &lifecycle::STREAMING_STOPPED,
    &stream_status_changed::STREAM_STATUS_CHANGED,
    &record_starting::RECORD_STARTING,
    &lifecycle::RECORDING_STARTED,
    &lifecycle::RECORDING_STOPPING,
    &lifecycle::RECORDING_STOPPED,
    &lifecycle::RECORDING_PAUSED,
    &lifecycle::RECORDING_RESUMED,
    &record_file_changed::RECORD_FILE_CHANGED,
    &record_status_changed::RECORD_STATUS_CHANGED,
    &source_input_created::SOURCE_INPUT_CREATED,
    &source_input_removed::SOURCE_INPUT_REMOVED,
    &source_input_renamed::SOURCE_INPUT_RENAMED,
    &source_scene_item_created::SOURCE_SCENE_ITEM_CREATED,
    &source_scene_item_removed::SOURCE_SCENE_ITEM_REMOVED,
    &source_scene_item_lock_changed::SOURCE_SCENE_ITEM_LOCK_CHANGED,
    &source_scene_item_visibility_changed::SOURCE_SCENE_ITEM_VISIBILITY_CHANGED,
    &studio_enabled::STUDIO_ENABLED,
    &lifecycle::STUDIO_DISABLED,
    &transition_started::TRANSITION_STARTED,
    &lifecycle::TRANSITION_ENDED,
    &lifecycle::TRANSITION_VIDEO_ENDED,
    &filter_created::FILTER_CREATED,
    &filter_removed::FILTER_REMOVED,
    &filter_enabled_changed::FILTER_ENABLED_CHANGED,
    &virtualcam_started::VIRTUALCAM_STARTED,
    &virtualcam_stopped::VIRTUALCAM_STOPPED,
    &virtualcam_status_changed::VIRTUALCAM_STATUS_CHANGED,
];

pub fn register_obs_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::OBS_INTEGRATION.id);
    for spec in TRIGGERS {
        reg.register(Box::new((*spec).clone()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::{Event, EventSource};
    use forge_registry::TriggerKindDescriptor;
    use forge_types::{TriggerConfig, Variant};
    use rstest::rstest;
    use serde_json::{Value, json};

    fn event(kind: &str, payload: Value) -> Event {
        Event::new(EventSource::Obs, kind, payload)
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn texts(values: &[&str]) -> Variant {
        Variant::Array(values.iter().map(|value| text(value)).collect())
    }

    mod register_obs_triggers {
        use super::*;

        #[test]
        fn registers_every_obs_trigger_id() {
            let mut reg = TriggerRegistry::new();
            register_obs_triggers(&mut reg).unwrap();
            for id in [
                "obs.audio.source_mute_changed",
                "obs.audio.source_volume_changed",
                "obs.audio.source_balance_changed",
                "obs.audio.source_sync_offset_changed",
                "obs.scene.changed",
                "obs.scene.created",
                "obs.scene.removed",
                "obs.scene.renamed",
                "obs.scene.preview_changed",
                "obs.scene.list_changed",
                "obs.collection.changing",
                "obs.collection.changed",
                "obs.collection.list_changed",
                "obs.profile.current_changed",
                "obs.profile.list_changed",
                "obs.streaming.starting",
                "obs.streaming.started",
                "obs.streaming.stopping",
                "obs.streaming.stopped",
                "obs.streaming.status_changed",
                "obs.recording.starting",
                "obs.recording.started",
                "obs.recording.stopping",
                "obs.recording.stopped",
                "obs.recording.paused",
                "obs.recording.resumed",
                "obs.recording.file_changed",
                "obs.recording.status_changed",
                "obs.source.input_created",
                "obs.source.input_removed",
                "obs.source.input_renamed",
                "obs.source.scene_item_created",
                "obs.source.scene_item_removed",
                "obs.source.lock_changed",
                "obs.source.visibility_changed",
                "obs.studio.enabled",
                "obs.studio.disabled",
                "obs.transition.started",
                "obs.transition.ended",
                "obs.transition.video_ended",
                "obs.filter.created",
                "obs.filter.removed",
                "obs.filter.enabled_changed",
                "obs.virtualcam.started",
                "obs.virtualcam.stopped",
                "obs.virtualcam.status_changed",
                "obs.connection.connected",
                "obs.connection.disconnected",
                "obs.connection.auth_failed",
            ] {
                assert!(reg.get(id).is_some(), "missing trigger: {id}");
            }
        }
    }

    mod declared_kind {
        use super::*;

        #[test]
        fn every_trigger_matches_its_own_kind() {
            let specs: [(&EventTriggerSpec, &str); 44] = [
                (
                    &connection_connected::CONNECTION_CONNECTED,
                    "obs.connection.connected",
                ),
                (
                    &connection_disconnected::CONNECTION_DISCONNECTED,
                    "obs.connection.disconnected",
                ),
                (
                    &connection_auth_failed::CONNECTION_AUTH_FAILED,
                    "obs.connection.auth_failed",
                ),
                (&scene_created::SCENE_CREATED, "obs.scene.created"),
                (&scene_removed::SCENE_REMOVED, "obs.scene.removed"),
                (&scene_renamed::SCENE_RENAMED, "obs.scene.renamed"),
                (
                    &scene_list_changed::SCENE_LIST_CHANGED,
                    "obs.scene.list_changed",
                ),
                (
                    &scene_collection_changing::SCENE_COLLECTION_CHANGING,
                    "obs.collection.changing",
                ),
                (
                    &scene_collection_changed::SCENE_COLLECTION_CHANGED,
                    "obs.collection.changed",
                ),
                (
                    &collection_list_changed::COLLECTION_LIST_CHANGED,
                    "obs.collection.list_changed",
                ),
                (
                    &profile_current_changed::PROFILE_CURRENT_CHANGED,
                    "obs.profile.current_changed",
                ),
                (
                    &profile_list_changed::PROFILE_LIST_CHANGED,
                    "obs.profile.list_changed",
                ),
                (
                    &audio_source_mute_changed::AUDIO_SOURCE_MUTE_CHANGED,
                    "obs.audio.source_mute_changed",
                ),
                (
                    &audio_source_volume_changed::AUDIO_SOURCE_VOLUME_CHANGED,
                    "obs.audio.source_volume_changed",
                ),
                (
                    &audio_source_balance_changed::AUDIO_SOURCE_BALANCE_CHANGED,
                    "obs.audio.source_balance_changed",
                ),
                (
                    &audio_source_sync_offset_changed::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
                    "obs.audio.source_sync_offset_changed",
                ),
                (&stream_starting::STREAM_STARTING, "obs.streaming.starting"),
                (&lifecycle::STREAMING_STARTED, "obs.streaming.started"),
                (&lifecycle::STREAMING_STOPPING, "obs.streaming.stopping"),
                (&lifecycle::STREAMING_STOPPED, "obs.streaming.stopped"),
                (&record_starting::RECORD_STARTING, "obs.recording.starting"),
                (&lifecycle::RECORDING_STARTED, "obs.recording.started"),
                (&lifecycle::RECORDING_STOPPING, "obs.recording.stopping"),
                (&lifecycle::RECORDING_STOPPED, "obs.recording.stopped"),
                (&lifecycle::RECORDING_PAUSED, "obs.recording.paused"),
                (&lifecycle::RECORDING_RESUMED, "obs.recording.resumed"),
                (
                    &record_file_changed::RECORD_FILE_CHANGED,
                    "obs.recording.file_changed",
                ),
                (
                    &source_input_created::SOURCE_INPUT_CREATED,
                    "obs.source.input_created",
                ),
                (
                    &source_input_removed::SOURCE_INPUT_REMOVED,
                    "obs.source.input_removed",
                ),
                (
                    &source_input_renamed::SOURCE_INPUT_RENAMED,
                    "obs.source.input_renamed",
                ),
                (
                    &source_scene_item_created::SOURCE_SCENE_ITEM_CREATED,
                    "obs.source.scene_item_created",
                ),
                (
                    &source_scene_item_removed::SOURCE_SCENE_ITEM_REMOVED,
                    "obs.source.scene_item_removed",
                ),
                (
                    &source_scene_item_lock_changed::SOURCE_SCENE_ITEM_LOCK_CHANGED,
                    "obs.source.lock_changed",
                ),
                (
                    &source_scene_item_visibility_changed::SOURCE_SCENE_ITEM_VISIBILITY_CHANGED,
                    "obs.source.visibility_changed",
                ),
                (&studio_enabled::STUDIO_ENABLED, "obs.studio.enabled"),
                (&lifecycle::STUDIO_DISABLED, "obs.studio.disabled"),
                (
                    &transition_started::TRANSITION_STARTED,
                    "obs.transition.started",
                ),
                (&lifecycle::TRANSITION_ENDED, "obs.transition.ended"),
                (
                    &lifecycle::TRANSITION_VIDEO_ENDED,
                    "obs.transition.video_ended",
                ),
                (&filter_created::FILTER_CREATED, "obs.filter.created"),
                (&filter_removed::FILTER_REMOVED, "obs.filter.removed"),
                (
                    &filter_enabled_changed::FILTER_ENABLED_CHANGED,
                    "obs.filter.enabled_changed",
                ),
                (
                    &virtualcam_started::VIRTUALCAM_STARTED,
                    "obs.virtualcam.started",
                ),
                (
                    &virtualcam_stopped::VIRTUALCAM_STOPPED,
                    "obs.virtualcam.stopped",
                ),
            ];
            let unmatched: Vec<&str> = specs
                .into_iter()
                .filter(|(spec, kind)| {
                    !spec.matches_trigger(&TriggerConfig::new(), &event(kind, json!({})))
                })
                .map(|(_, kind)| kind)
                .collect();
            assert_eq!(unmatched, Vec::<&str>::new());
        }
    }

    mod arg_stack {
        use super::*;
        use forge_registry::TriggerMatcher;

        fn listened_kind(spec: &EventTriggerSpec) -> &'static str {
            match spec.matcher {
                TriggerMatcher::Kind(kind) | TriggerMatcher::KindWhere(kind, _) => kind,
                TriggerMatcher::Custom(_) => spec.id,
            }
        }

        #[test]
        fn binds_payload_fields_of_every_trigger() {
            let triggers = [
                (
                    &connection_disconnected::CONNECTION_DISCONNECTED,
                    json!({ "reason": "connection reset by peer", "detail": "os error 104" }),
                    vec![
                        ("obs.reason", text("connection reset by peer")),
                        ("obs.detail", text("os error 104")),
                    ],
                ),
                (
                    &connection_auth_failed::CONNECTION_AUTH_FAILED,
                    json!({ "error_message": "authentication rejected" }),
                    vec![("obs.error_message", text("authentication rejected"))],
                ),
                (
                    &scene_current_changed::SCENE_CURRENT_CHANGED,
                    json!({ "from_scene": "Menu", "to_scene": "Gameplay" }),
                    vec![
                        ("obs.scene", text("Gameplay")),
                        ("obs.previous_scene", text("Menu")),
                    ],
                ),
                (
                    &scene_preview_changed::SCENE_PREVIEW_CHANGED,
                    json!({ "scene_name_old": "Menu", "scene_name_new": "Gameplay" }),
                    vec![
                        ("obs.scene", text("Gameplay")),
                        ("obs.previous_scene", text("Menu")),
                    ],
                ),
                (
                    &scene_created::SCENE_CREATED,
                    json!({ "scene_name": "BRB" }),
                    vec![("obs.scene.name", text("BRB"))],
                ),
                (
                    &scene_removed::SCENE_REMOVED,
                    json!({ "scene_name": "Intro" }),
                    vec![("obs.scene.name", text("Intro"))],
                ),
                (
                    &scene_renamed::SCENE_RENAMED,
                    json!({ "scene_name_old": "Old", "scene_name_new": "New" }),
                    vec![
                        ("obs.scene.name_old", text("Old")),
                        ("obs.scene.name_new", text("New")),
                    ],
                ),
                (
                    &scene_list_changed::SCENE_LIST_CHANGED,
                    json!({ "all_names": ["Menu", "Gameplay", "BRB"] }),
                    vec![("obs.scenes.names", texts(&["Menu", "Gameplay", "BRB"]))],
                ),
                (
                    &scene_collection_changing::SCENE_COLLECTION_CHANGING,
                    json!({ "collection_name": "Stream" }),
                    vec![("obs.collection", text("Stream"))],
                ),
                (
                    &scene_collection_changed::SCENE_COLLECTION_CHANGED,
                    json!({ "collection_name": "Stream" }),
                    vec![("obs.collection", text("Stream"))],
                ),
                (
                    &collection_list_changed::COLLECTION_LIST_CHANGED,
                    json!({ "all_names": ["Main", "Alt"] }),
                    vec![("obs.collections.names", texts(&["Main", "Alt"]))],
                ),
                (
                    &profile_current_changed::PROFILE_CURRENT_CHANGED,
                    json!({ "profile_name": "Streaming" }),
                    vec![("obs.profile.name", text("Streaming"))],
                ),
                (
                    &profile_list_changed::PROFILE_LIST_CHANGED,
                    json!({ "all_names": ["Streaming", "Recording"] }),
                    vec![("obs.profiles.names", texts(&["Streaming", "Recording"]))],
                ),
                (
                    &audio_source_mute_changed::AUDIO_SOURCE_MUTE_CHANGED,
                    json!({ "source_name": "Mic", "is_muted": true }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.source.is_muted", Variant::Bool(true)),
                    ],
                ),
                (
                    &audio_source_volume_changed::AUDIO_SOURCE_VOLUME_CHANGED,
                    json!({ "source_name": "Mic", "volume_db": -12.5, "volume_multiplier": 0.25 }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.source.volume_db", Variant::Float(-12.5)),
                        ("obs.source.volume_multiplier", Variant::Float(0.25)),
                    ],
                ),
                (
                    &audio_source_balance_changed::AUDIO_SOURCE_BALANCE_CHANGED,
                    json!({ "source_name": "Mic", "balance": 0.75 }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.source.balance", Variant::Float(0.75)),
                    ],
                ),
                (
                    &audio_source_sync_offset_changed::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
                    json!({ "source_name": "Mic", "sync_offset_ms": -120 }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.source.sync_offset_ms", Variant::Int(-120)),
                    ],
                ),
                (
                    &record_file_changed::RECORD_FILE_CHANGED,
                    json!({ "output_path": "/rec/part2.mkv" }),
                    vec![("obs.record.output_path", text("/rec/part2.mkv"))],
                ),
                (
                    &source_input_created::SOURCE_INPUT_CREATED,
                    json!({ "source_name": "Mic", "source_kind": "wasapi_input_capture" }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.source.kind", text("wasapi_input_capture")),
                    ],
                ),
                (
                    &source_input_removed::SOURCE_INPUT_REMOVED,
                    json!({ "source_name": "Webcam" }),
                    vec![("obs.source.name", text("Webcam"))],
                ),
                (
                    &source_input_renamed::SOURCE_INPUT_RENAMED,
                    json!({ "source_name_old": "Cam", "source_name_new": "Webcam" }),
                    vec![
                        ("obs.source.name_old", text("Cam")),
                        ("obs.source.name_new", text("Webcam")),
                    ],
                ),
                (
                    &source_scene_item_created::SOURCE_SCENE_ITEM_CREATED,
                    json!({ "scene_name": "Gameplay", "source_name": "Webcam", "item_id": 42 }),
                    vec![
                        ("obs.scene.name", text("Gameplay")),
                        ("obs.source.name", text("Webcam")),
                        ("obs.source.item_id", Variant::Int(42)),
                    ],
                ),
                (
                    &source_scene_item_removed::SOURCE_SCENE_ITEM_REMOVED,
                    json!({ "scene_name": "Gameplay", "source_name": "Webcam", "item_id": 42 }),
                    vec![
                        ("obs.scene.name", text("Gameplay")),
                        ("obs.source.name", text("Webcam")),
                        ("obs.source.item_id", Variant::Int(42)),
                    ],
                ),
                (
                    &source_scene_item_lock_changed::SOURCE_SCENE_ITEM_LOCK_CHANGED,
                    json!({ "scene_name": "Main", "source_name": "Cam", "is_locked": true }),
                    vec![
                        ("obs.scene.name", text("Main")),
                        ("obs.source.name", text("Cam")),
                        ("obs.source.is_locked", Variant::Bool(true)),
                    ],
                ),
                (
                    &source_scene_item_visibility_changed::SOURCE_SCENE_ITEM_VISIBILITY_CHANGED,
                    json!({ "scene_name": "Main", "source_name": "Cam", "is_visible": true }),
                    vec![
                        ("obs.scene.name", text("Main")),
                        ("obs.source.name", text("Cam")),
                        ("obs.source.is_visible", Variant::Bool(true)),
                    ],
                ),
                (
                    &transition_started::TRANSITION_STARTED,
                    json!({ "transition_name": "Stinger" }),
                    vec![("obs.transition.name", text("Stinger"))],
                ),
                (
                    &filter_created::FILTER_CREATED,
                    json!({ "source_name": "Mic", "filter_name": "Noise Gate", "filter_kind": "noise_suppress_filter" }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.filter.name", text("Noise Gate")),
                        ("obs.filter.kind", text("noise_suppress_filter")),
                    ],
                ),
                (
                    &filter_removed::FILTER_REMOVED,
                    json!({ "source_name": "Mic", "filter_name": "Noise Gate" }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.filter.name", text("Noise Gate")),
                    ],
                ),
                (
                    &filter_enabled_changed::FILTER_ENABLED_CHANGED,
                    json!({ "source_name": "Mic", "filter_name": "Noise Gate", "is_enabled": true }),
                    vec![
                        ("obs.source.name", text("Mic")),
                        ("obs.filter.name", text("Noise Gate")),
                        ("obs.filter.is_enabled", Variant::Bool(true)),
                    ],
                ),
            ];
            let mut mismatched = Vec::new();
            for (spec, payload, expected) in triggers {
                let stack = spec.build_arg_stack(&event(listened_kind(spec), payload));
                for (name, value) in expected {
                    if stack.get(name) != Some(&value) {
                        mismatched.push((name, stack.get(name).cloned()));
                    }
                }
            }
            assert_eq!(mismatched, Vec::new());
        }

        #[rstest]
        #[case::recording(
            &record_starting::RECORD_STARTING,
            "obs.recording.started",
            json!({ "is_active": true, "output_path": "/rec/a.mkv" }),
            vec![
                ("obs.record.output_state", text("started")),
                ("obs.record.is_active", Variant::Bool(true)),
                ("obs.record.output_path", text("/rec/a.mkv")),
            ],
        )]
        #[case::streaming(
            &stream_starting::STREAM_STARTING,
            "obs.streaming.stopped",
            json!({ "is_active": false }),
            vec![
                ("obs.stream.output_state", text("stopped")),
                ("obs.stream.is_active", Variant::Bool(false)),
            ],
        )]
        #[case::virtualcam(
            &virtualcam_status_changed::VIRTUALCAM_STATUS_CHANGED,
            "obs.virtualcam.started",
            json!({ "is_active": true }),
            vec![
                ("obs.virtualcam.output_state", text("started")),
                ("obs.virtualcam.is_active", Variant::Bool(true)),
            ],
        )]
        #[case::studio_enabled(
            &studio_enabled::STUDIO_ENABLED,
            "obs.studio.enabled",
            json!({}),
            vec![("obs.studio.enabled", Variant::Bool(true))],
        )]
        #[case::studio_disabled(
            &lifecycle::STUDIO_DISABLED,
            "obs.studio.disabled",
            json!({}),
            vec![("obs.studio.enabled", Variant::Bool(false))],
        )]
        fn derives_state_from_event_kind(
            #[case] spec: &EventTriggerSpec,
            #[case] kind: &str,
            #[case] payload: Value,
            #[case] expected: Vec<(&str, Variant)>,
        ) {
            let stack = spec.build_arg_stack(&event(kind, payload));
            for (name, value) in expected {
                assert_eq!(stack.get(name), Some(&value), "{name}");
            }
        }
    }
}
