mod capture_screenshot;
mod commands;
mod fields;
mod filter_set_enabled;
mod path_field;
mod query_input_list;
mod query_input_settings;
mod query_record_status;
mod query_scene_list;
mod query_stream_status;
mod record_set_directory;
mod set_input_settings;
mod set_locked;
mod set_mute;
mod set_visible;
mod set_volume;
pub(crate) mod step_failure;
mod stream_send_caption;
mod studio_set_enabled;
mod switch_current;

#[cfg(test)]
pub(crate) mod test_support;

use std::sync::Arc;

use forge_registry::{RegistryError, SubActionRegistry};

pub(crate) use capture_screenshot::CaptureScreenshotRunner;
pub(crate) use filter_set_enabled::FilterSetEnabledRunner;
pub(crate) use query_input_list::QueryInputListRunner;
pub(crate) use query_input_settings::QueryInputSettingsRunner;
pub(crate) use query_record_status::QueryRecordStatusRunner;
pub(crate) use query_scene_list::QuerySceneListRunner;
pub(crate) use query_stream_status::QueryStreamStatusRunner;
pub(crate) use record_set_directory::RecordSetDirectoryRunner;
pub(crate) use set_input_settings::SetInputSettingsRunner;
pub(crate) use set_locked::SetLockedRunner;
pub(crate) use set_mute::SetMuteRunner;
pub(crate) use set_visible::SetVisibleRunner;
pub(crate) use set_volume::SetVolumeRunner;
pub(crate) use stream_send_caption::StreamSendCaptionRunner;
pub(crate) use studio_set_enabled::StudioSetEnabledRunner;
pub(crate) use switch_current::SwitchCurrentSceneRunner;

use crate::ObsSink;

pub fn register_obs_sub_actions(
    reg: &mut SubActionRegistry,
    sink: Arc<dyn ObsSink>,
) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::OBS_INTEGRATION.id);
    for runner in commands::command_runners(&sink) {
        reg.register(runner)?;
    }
    reg.register(Box::new(QueryInputListRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(QueryInputSettingsRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(QueryRecordStatusRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(QuerySceneListRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(QueryStreamStatusRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SwitchCurrentSceneRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SetVisibleRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SetLockedRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SetMuteRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(StreamSendCaptionRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SetVolumeRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SetInputSettingsRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(StudioSetEnabledRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(FilterSetEnabledRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(CaptureScreenshotRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(RecordSetDirectoryRunner::new(Arc::clone(&sink))))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_types::{ArgStack, SubActionOutcome, Variant};
    use rstest::rstest;

    use super::*;
    use forge_registry::{ConfigProblem, ConfigReason};

    use crate::ObsError;
    use crate::runners::test_support::{MockSink, RecordingSink, make_ctx, rejected_field};

    fn registry_with(sink: Arc<dyn ObsSink>) -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        register_obs_sub_actions(&mut reg, sink).unwrap();
        reg
    }

    async fn calls_after(
        id: &str,
        config: BTreeMap<String, Variant>,
        stack: ArgStack,
    ) -> Vec<String> {
        let sink = RecordingSink::new();
        let reg = registry_with(Arc::clone(&sink) as Arc<dyn ObsSink>);
        reg.get(id)
            .unwrap()
            .execute(&config, &make_ctx(&stack))
            .await;
        sink.calls()
    }

    fn scene_item(flag_key: &str, flag: bool) -> BTreeMap<String, Variant> {
        BTreeMap::from([
            ("scene".to_owned(), Variant::String("Gameplay".to_owned())),
            ("source".to_owned(), Variant::String("Face Cam".to_owned())),
            (flag_key.to_owned(), Variant::Bool(flag)),
        ])
    }

    fn on_flag(on: bool) -> BTreeMap<String, Variant> {
        BTreeMap::from([("on".to_owned(), Variant::Bool(on))])
    }

    fn one_string(key: &str, value: &str) -> BTreeMap<String, Variant> {
        strings(&[(key, value)])
    }

    fn strings(pairs: &[(&str, &str)]) -> BTreeMap<String, Variant> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Variant::String((*v).to_owned())))
            .collect()
    }

    mod register_obs_sub_actions {
        use super::*;

        #[test]
        fn registers_every_runner_id() {
            let reg = registry_with(Arc::new(MockSink));
            for id in &[
                "obs.scene.get_list",
                "obs.source.get_list",
                "obs.recording.get_status",
                "obs.streaming.get_status",
                "obs.source.get_input_settings",
                "obs.scene.switch_current",
                "obs.scene.set_preview",
                "obs.scene.set_transition",
                "obs.source.set_visible",
                "obs.source.set_locked",
                "obs.source.set_input_settings",
                "obs.audio.set_mute",
                "obs.audio.set_volume",
                "obs.recording.start",
                "obs.recording.stop",
                "obs.recording.pause",
                "obs.recording.resume",
                "obs.recording.toggle_pause",
                "obs.streaming.start",
                "obs.streaming.stop",
                "obs.streaming.send_caption",
                "obs.replay.start",
                "obs.replay.stop",
                "obs.replay.save",
                "obs.studio.enable",
                "obs.studio.disable",
                "obs.studio.trigger_transition",
                "obs.studio.set_enabled",
                "obs.streaming.set_active",
                "obs.recording.set_active",
                "obs.virtualcam.set_active",
                "obs.replay.set_active",
                "obs.filter.set_enabled",
                "obs.browser.refresh",
                "obs.media.restart",
                "obs.capture.screenshot",
                "obs.recording.set_directory",
                "obs.profile.switch",
                "obs.collection.switch",
            ] {
                assert!(reg.get(id).is_some(), "missing runner: {id}");
            }
        }
    }

    mod signal_runners {
        use super::*;

        #[rstest]
        #[case::recording_start("obs.recording.start", "start_record")]
        #[case::recording_stop("obs.recording.stop", "stop_record")]
        #[case::recording_pause("obs.recording.pause", "pause_record")]
        #[case::recording_resume("obs.recording.resume", "resume_record")]
        #[case::recording_toggle_pause("obs.recording.toggle_pause", "toggle_record_pause")]
        #[case::streaming_start("obs.streaming.start", "start_stream")]
        #[case::streaming_stop("obs.streaming.stop", "stop_stream")]
        #[case::replay_start("obs.replay.start", "start_replay_buffer")]
        #[case::replay_stop("obs.replay.stop", "stop_replay_buffer")]
        #[case::replay_save("obs.replay.save", "save_replay_buffer")]
        #[case::studio_enable("obs.studio.enable", "set_studio_mode(true)")]
        #[case::studio_disable("obs.studio.disable", "set_studio_mode(false)")]
        #[case::studio_trigger_transition(
            "obs.studio.trigger_transition",
            "trigger_studio_transition"
        )]
        #[tokio::test]
        async fn send_matching_sink_call(#[case] id: &str, #[case] call: &str) {
            let sink = RecordingSink::new();
            let reg = registry_with(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack = ArgStack::new();

            let (telemetry, produced) = reg
                .get(id)
                .unwrap()
                .execute(&BTreeMap::new(), &make_ctx(&stack))
                .await;

            assert_eq!(
                (
                    sink.calls(),
                    telemetry.kind,
                    telemetry.outcome,
                    produced.is_none()
                ),
                (
                    vec![call.to_owned()],
                    id.to_owned(),
                    SubActionOutcome::Success,
                    true
                )
            );
        }
    }

    mod failing_sink {
        use super::*;

        #[rstest]
        #[case::recording_start("obs.recording.start", BTreeMap::new())]
        #[case::recording_stop("obs.recording.stop", BTreeMap::new())]
        #[case::recording_pause("obs.recording.pause", BTreeMap::new())]
        #[case::recording_resume("obs.recording.resume", BTreeMap::new())]
        #[case::recording_toggle_pause("obs.recording.toggle_pause", BTreeMap::new())]
        #[case::streaming_start("obs.streaming.start", BTreeMap::new())]
        #[case::streaming_stop("obs.streaming.stop", BTreeMap::new())]
        #[case::replay_start("obs.replay.start", BTreeMap::new())]
        #[case::replay_stop("obs.replay.stop", BTreeMap::new())]
        #[case::replay_save("obs.replay.save", BTreeMap::new())]
        #[case::studio_enable("obs.studio.enable", BTreeMap::new())]
        #[case::studio_disable("obs.studio.disable", BTreeMap::new())]
        #[case::studio_trigger_transition("obs.studio.trigger_transition", BTreeMap::new())]
        #[case::streaming_set_active("obs.streaming.set_active", on_flag(true))]
        #[case::recording_set_active("obs.recording.set_active", on_flag(false))]
        #[case::virtualcam_set_active("obs.virtualcam.set_active", on_flag(true))]
        #[case::replay_set_active("obs.replay.set_active", on_flag(false))]
        #[case::studio_set_enabled("obs.studio.set_enabled", on_flag(true))]
        #[case::source_set_visible("obs.source.set_visible", scene_item("visible", true))]
        #[case::source_set_locked("obs.source.set_locked", scene_item("locked", true))]
        #[case::browser_refresh("obs.browser.refresh", one_string("source", "Overlay"))]
        #[case::media_restart("obs.media.restart", one_string("source", "Intro Video"))]
        #[case::recording_set_directory(
            "obs.recording.set_directory",
            one_string("path", "/tmp/rec")
        )]
        #[case::profile_switch("obs.profile.switch", one_string("name", "Streaming"))]
        #[case::collection_switch("obs.collection.switch", one_string("name", "Main"))]
        #[case::filter_set_enabled("obs.filter.set_enabled", strings(&[("source", "Cam"), ("filter", "Blur")]))]
        #[case::capture_screenshot("obs.capture.screenshot", strings(&[("source", "Cam"), ("path", "/tmp/a.png")]))]
        #[tokio::test]
        async fn reports_catalogued_failure(
            #[case] id: &str,
            #[case] config: BTreeMap<String, Variant>,
        ) {
            let reg = registry_with(RecordingSink::failing() as Arc<dyn ObsSink>);
            let stack = ArgStack::new();

            let (telemetry, extra) = reg
                .get(id)
                .unwrap()
                .execute(&config, &make_ctx(&stack))
                .await;

            assert_eq!(
                (telemetry.kind, telemetry.outcome, extra.is_none()),
                (
                    id.to_owned(),
                    step_failure::failed(&ObsError::NotConnected),
                    true
                )
            );
        }
    }

    mod set_active_runners {
        use super::*;

        #[rstest]
        #[case::streaming_set_active_on("obs.streaming.set_active", true, "start_stream")]
        #[case::streaming_set_active_off("obs.streaming.set_active", false, "stop_stream")]
        #[case::recording_set_active_on("obs.recording.set_active", true, "start_record")]
        #[case::recording_set_active_off("obs.recording.set_active", false, "stop_record")]
        #[case::virtualcam_set_active_on("obs.virtualcam.set_active", true, "start_virtual_cam")]
        #[case::virtualcam_set_active_off("obs.virtualcam.set_active", false, "stop_virtual_cam")]
        #[case::replay_set_active_on("obs.replay.set_active", true, "start_replay_buffer")]
        #[case::replay_set_active_off("obs.replay.set_active", false, "stop_replay_buffer")]
        #[case::studio_set_enabled_on("obs.studio.set_enabled", true, "set_studio_mode(true)")]
        #[case::studio_set_enabled_off("obs.studio.set_enabled", false, "set_studio_mode(false)")]
        #[tokio::test]
        async fn route_on_flag(#[case] id: &str, #[case] on: bool, #[case] call: &str) {
            assert_eq!(
                calls_after(id, on_flag(on), ArgStack::new()).await,
                vec![call.to_owned()]
            );
        }
    }

    mod single_string_runners {
        use super::*;

        #[rstest]
        #[case::browser_refresh("obs.browser.refresh", "source", "refresh_browser_source")]
        #[case::media_restart("obs.media.restart", "source", "restart_media_input")]
        #[case::scene_set_preview("obs.scene.set_preview", "scene", "set_preview_scene")]
        #[case::scene_set_transition(
            "obs.scene.set_transition",
            "transition",
            "set_current_scene_transition"
        )]
        #[case::recording_set_directory(
            "obs.recording.set_directory",
            "path",
            "set_record_directory"
        )]
        #[case::profile_switch("obs.profile.switch", "name", "set_current_profile")]
        #[case::collection_switch("obs.collection.switch", "name", "set_current_scene_collection")]
        #[tokio::test]
        async fn forward_interpolated_value(
            #[case] id: &str,
            #[case] key: &str,
            #[case] call: &str,
        ) {
            let stack = ArgStack::new().set(
                "picked".to_owned(),
                Variant::String("Late Night".to_owned()),
            );

            assert_eq!(
                calls_after(id, one_string(key, "%picked% Setup"), stack).await,
                vec![format!("{call}(Late Night Setup)")]
            );
        }
    }

    mod required_fields {
        use super::*;

        fn rejected_key(id: &str, config: &BTreeMap<String, Variant>) -> Option<String> {
            registry_with(Arc::new(MockSink))
                .get(id)
                .unwrap()
                .validate_config(config)
                .err()
                .and_then(|error| error.into_config_problem().field)
        }

        #[rstest]
        #[case::browser_refresh_source("obs.browser.refresh", "source", &[])]
        #[case::media_restart_source("obs.media.restart", "source", &[])]
        #[case::profile_switch_name("obs.profile.switch", "name", &[])]
        #[case::collection_switch_name("obs.collection.switch", "name", &[])]
        #[case::recording_set_directory_path("obs.recording.set_directory", "path", &[])]
        #[case::scene_switch_current_scene("obs.scene.switch_current", "scene", &[])]
        #[case::scene_set_preview_scene("obs.scene.set_preview", "scene", &[])]
        #[case::scene_set_transition_transition("obs.scene.set_transition", "transition", &[])]
        #[case::audio_set_mute_source("obs.audio.set_mute", "source", &[])]
        #[case::audio_set_volume_source("obs.audio.set_volume", "source", &[("volume_db", "-6.0")])]
        #[case::source_get_input_settings_source("obs.source.get_input_settings", "source", &[])]
        #[case::streaming_send_caption_caption_text("obs.streaming.send_caption", "caption_text", &[])]
        #[case::source_set_input_settings_source("obs.source.set_input_settings", "source", &[("settings_json", "{}")])]
        #[case::source_set_visible_scene("obs.source.set_visible", "scene", &[("source", "Cam")])]
        #[case::source_set_visible_source("obs.source.set_visible", "source", &[("scene", "Gameplay")])]
        #[case::source_set_locked_scene("obs.source.set_locked", "scene", &[("source", "Cam")])]
        #[case::source_set_locked_source("obs.source.set_locked", "source", &[("scene", "Gameplay")])]
        #[case::filter_set_enabled_source("obs.filter.set_enabled", "source", &[("filter", "Blur")])]
        #[case::filter_set_enabled_filter("obs.filter.set_enabled", "filter", &[("source", "Cam")])]
        #[case::capture_screenshot_source("obs.capture.screenshot", "source", &[("path", "/tmp/shot.png")])]
        #[case::capture_screenshot_path("obs.capture.screenshot", "path", &[("source", "Cam")])]
        fn accept_usable_name(
            #[case] id: &str,
            #[case] key: &str,
            #[case] siblings: &[(&str, &str)],
        ) {
            let mut config = strings(siblings);
            config.insert(key.to_owned(), Variant::String("Late Night".to_owned()));

            assert_eq!(rejected_key(id, &config), None);
        }

        #[rstest]
        #[case::browser_refresh_source("obs.browser.refresh", "source", &[])]
        #[case::media_restart_source("obs.media.restart", "source", &[])]
        #[case::profile_switch_name("obs.profile.switch", "name", &[])]
        #[case::collection_switch_name("obs.collection.switch", "name", &[])]
        #[case::recording_set_directory_path("obs.recording.set_directory", "path", &[])]
        #[case::scene_switch_current_scene("obs.scene.switch_current", "scene", &[])]
        #[case::scene_set_preview_scene("obs.scene.set_preview", "scene", &[])]
        #[case::scene_set_transition_transition("obs.scene.set_transition", "transition", &[])]
        #[case::audio_set_mute_source("obs.audio.set_mute", "source", &[])]
        #[case::audio_set_volume_source("obs.audio.set_volume", "source", &[("volume_db", "-6.0")])]
        #[case::source_get_input_settings_source("obs.source.get_input_settings", "source", &[])]
        #[case::streaming_send_caption_caption_text("obs.streaming.send_caption", "caption_text", &[])]
        #[case::source_set_input_settings_source("obs.source.set_input_settings", "source", &[("settings_json", "{}")])]
        #[case::source_set_visible_scene("obs.source.set_visible", "scene", &[("source", "Cam")])]
        #[case::source_set_visible_source("obs.source.set_visible", "source", &[("scene", "Gameplay")])]
        #[case::source_set_locked_scene("obs.source.set_locked", "scene", &[("source", "Cam")])]
        #[case::source_set_locked_source("obs.source.set_locked", "source", &[("scene", "Gameplay")])]
        #[case::filter_set_enabled_source("obs.filter.set_enabled", "source", &[("filter", "Blur")])]
        #[case::filter_set_enabled_filter("obs.filter.set_enabled", "filter", &[("source", "Cam")])]
        #[case::capture_screenshot_source("obs.capture.screenshot", "source", &[("path", "/tmp/shot.png")])]
        #[case::capture_screenshot_path("obs.capture.screenshot", "path", &[("source", "Cam")])]
        fn reject_missing_on_own_key(
            #[case] id: &str,
            #[case] key: &str,
            #[case] siblings: &[(&str, &str)],
        ) {
            assert_eq!(rejected_key(id, &strings(siblings)).as_deref(), Some(key));
        }
    }

    mod scene_item_runners {
        use super::*;

        #[rstest]
        #[case::set_visible_on("obs.source.set_visible", "visible", true, "set_source_visible")]
        #[case::set_visible_off("obs.source.set_visible", "visible", false, "set_source_visible")]
        #[case::set_locked_on("obs.source.set_locked", "locked", true, "set_source_locked")]
        #[case::set_locked_off("obs.source.set_locked", "locked", false, "set_source_locked")]
        #[tokio::test]
        async fn forward_interpolated_names_and_flag(
            #[case] id: &str,
            #[case] flag_key: &str,
            #[case] flag: bool,
            #[case] call: &str,
        ) {
            let stack = ArgStack::new()
                .set("where".to_owned(), Variant::String("Gameplay".to_owned()))
                .set("what".to_owned(), Variant::String("Face Cam".to_owned()));
            let mut config = scene_item(flag_key, flag);
            config.insert("scene".to_owned(), Variant::String("%where%".to_owned()));
            config.insert("source".to_owned(), Variant::String("%what%".to_owned()));

            assert_eq!(
                calls_after(id, config, stack).await,
                vec![format!("{call}(Gameplay,Face Cam,{flag})")]
            );
        }
    }

    mod flag_runners {
        use super::*;

        struct FlagRunner {
            flag_key: &'static str,
            base: BTreeMap<String, Variant>,
            on_call: &'static str,
        }

        fn flag_runner(id: &str) -> FlagRunner {
            let (flag_key, base, on_call) = match id {
                "obs.streaming.set_active" => ("on", BTreeMap::new(), "start_stream"),
                "obs.recording.set_active" => ("on", BTreeMap::new(), "start_record"),
                "obs.virtualcam.set_active" => ("on", BTreeMap::new(), "start_virtual_cam"),
                "obs.replay.set_active" => ("on", BTreeMap::new(), "start_replay_buffer"),
                "obs.studio.set_enabled" => ("on", BTreeMap::new(), "set_studio_mode(true)"),
                "obs.source.set_visible" => (
                    "visible",
                    strings(&[("scene", "Gameplay"), ("source", "Face Cam")]),
                    "set_source_visible(Gameplay,Face Cam,true)",
                ),
                "obs.source.set_locked" => (
                    "locked",
                    strings(&[("scene", "Gameplay"), ("source", "Face Cam")]),
                    "set_source_locked(Gameplay,Face Cam,true)",
                ),
                "obs.audio.set_mute" => (
                    "muted",
                    one_string("source", "Mic"),
                    "set_input_mute(Mic,true)",
                ),
                "obs.filter.set_enabled" => (
                    "enabled",
                    strings(&[("source", "Cam"), ("filter", "Blur")]),
                    "set_source_filter_enabled(Cam,Blur,true)",
                ),
                "obs.source.set_input_settings" => (
                    "overlay",
                    strings(&[("source", "Webcam"), ("settings_json", "{}")]),
                    "",
                ),
                other => panic!("no flag runner fixture for {other}"),
            };
            FlagRunner {
                flag_key,
                base,
                on_call,
            }
        }

        #[rstest]
        #[case::streaming_set_active("obs.streaming.set_active")]
        #[case::recording_set_active("obs.recording.set_active")]
        #[case::virtualcam_set_active("obs.virtualcam.set_active")]
        #[case::replay_set_active("obs.replay.set_active")]
        #[case::studio_set_enabled("obs.studio.set_enabled")]
        #[case::source_set_visible("obs.source.set_visible")]
        #[case::source_set_locked("obs.source.set_locked")]
        #[case::audio_set_mute("obs.audio.set_mute")]
        #[case::filter_set_enabled("obs.filter.set_enabled")]
        #[tokio::test]
        async fn default_to_on_when_flag_absent(#[case] id: &str) {
            let runner = flag_runner(id);

            assert_eq!(
                calls_after(id, runner.base, ArgStack::new()).await,
                vec![runner.on_call.to_owned()]
            );
        }

        #[rstest]
        #[case::streaming_set_active("obs.streaming.set_active")]
        #[case::recording_set_active("obs.recording.set_active")]
        #[case::virtualcam_set_active("obs.virtualcam.set_active")]
        #[case::replay_set_active("obs.replay.set_active")]
        #[case::studio_set_enabled("obs.studio.set_enabled")]
        #[case::source_set_visible("obs.source.set_visible")]
        #[case::source_set_locked("obs.source.set_locked")]
        #[case::audio_set_mute("obs.audio.set_mute")]
        #[case::filter_set_enabled("obs.filter.set_enabled")]
        #[tokio::test]
        async fn read_template_as_flag(#[case] id: &str) {
            let runner = flag_runner(id);
            let mut config = runner.base;
            config.insert(
                runner.flag_key.to_owned(),
                Variant::String("%flag%".to_owned()),
            );
            let stack = ArgStack::new().set("flag".to_owned(), Variant::Bool(true));

            assert_eq!(
                calls_after(id, config, stack).await,
                vec![runner.on_call.to_owned()]
            );
        }

        #[rstest]
        #[case::streaming_set_active("obs.streaming.set_active")]
        #[case::recording_set_active("obs.recording.set_active")]
        #[case::virtualcam_set_active("obs.virtualcam.set_active")]
        #[case::replay_set_active("obs.replay.set_active")]
        #[case::studio_set_enabled("obs.studio.set_enabled")]
        #[case::source_set_visible("obs.source.set_visible")]
        #[case::source_set_locked("obs.source.set_locked")]
        #[case::audio_set_mute("obs.audio.set_mute")]
        #[case::filter_set_enabled("obs.filter.set_enabled")]
        #[case::source_set_input_settings("obs.source.set_input_settings")]
        #[tokio::test]
        async fn make_no_sink_call_when_flag_is_invalid(#[case] id: &str) {
            let runner = flag_runner(id);
            let mut config = runner.base;
            config.insert(
                runner.flag_key.to_owned(),
                Variant::String("yes".to_owned()),
            );
            let sink = RecordingSink::new();
            let reg = registry_with(Arc::clone(&sink) as Arc<dyn ObsSink>);
            let stack = ArgStack::new();

            let (telemetry, _) = reg
                .get(id)
                .unwrap()
                .execute(&config, &make_ctx(&stack))
                .await;

            let failed_field = match &telemetry.outcome {
                SubActionOutcome::Failed(reason) => rejected_field(reason),
                _ => None,
            };
            assert_eq!(
                (failed_field, sink.calls().is_empty()),
                (Some(runner.flag_key), true)
            );
        }
    }

    mod stack_runners {
        use super::*;

        async fn executed(id: &str) -> ArgStack {
            let reg = registry_with(Arc::new(MockSink));
            let runner = reg.get(id).unwrap();
            let mut config = runner.default_config();
            config.insert("source".to_owned(), Variant::String("Mic".to_owned()));
            let seed =
                ArgStack::new().set("earlier".to_owned(), Variant::String("kept".to_owned()));
            let (_, stack) = runner.execute(&config, &make_ctx(&seed)).await;
            stack.unwrap()
        }

        #[rstest]
        #[case::scene_get_list("obs.scene.get_list")]
        #[case::source_get_list("obs.source.get_list")]
        #[case::source_get_input_settings("obs.source.get_input_settings")]
        #[case::recording_get_status("obs.recording.get_status")]
        #[case::streaming_get_status("obs.streaming.get_status")]
        #[tokio::test]
        async fn keep_earlier_variables(#[case] id: &str) {
            assert_eq!(
                executed(id).await.get("earlier"),
                Some(&Variant::String("kept".to_owned()))
            );
        }

        #[rstest]
        #[case::scene_get_list("obs.scene.get_list")]
        #[case::source_get_list("obs.source.get_list")]
        #[case::source_get_input_settings("obs.source.get_input_settings")]
        #[case::recording_get_status("obs.recording.get_status")]
        #[case::streaming_get_status("obs.streaming.get_status")]
        #[tokio::test]
        async fn produce_declared_outputs(#[case] id: &str) {
            let declared: BTreeSet<String> = registry_with(Arc::new(MockSink))
                .get(id)
                .unwrap()
                .scope_io()
                .fixed_outputs
                .into_iter()
                .collect();

            let produced: BTreeSet<String> = executed(id)
                .await
                .snapshot()
                .into_keys()
                .filter(|key| key != "earlier")
                .collect();

            assert_eq!(produced, declared);
        }

        #[tokio::test]
        async fn are_only_query_runners() {
            let reg = registry_with(Arc::new(MockSink));
            let stack = ArgStack::new();
            let mut returning = BTreeSet::new();
            for runner in reg.all() {
                let mut config = runner.default_config();
                config.insert("source".to_owned(), Variant::String("Mic".to_owned()));
                if runner.execute(&config, &make_ctx(&stack)).await.1.is_some() {
                    returning.insert(runner.id().to_owned());
                }
            }

            assert_eq!(
                returning,
                [
                    "obs.scene.get_list",
                    "obs.source.get_list",
                    "obs.source.get_input_settings",
                    "obs.recording.get_status",
                    "obs.streaming.get_status",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect::<BTreeSet<_>>(),
            );
        }
    }

    mod default_config {
        use super::*;

        #[rstest]
        #[case::audio_set_mute(
            "obs.audio.set_mute",
            r#"{"muted":{"type":"bool","value":true},"source":{"type":"string","value":""}}"#
        )]
        #[case::audio_set_volume("obs.audio.set_volume", r#"{"source":{"type":"string","value":""},"volume_db":{"type":"string","value":"0.0"}}"#)]
        #[case::browser_refresh(
            "obs.browser.refresh",
            r#"{"source":{"type":"string","value":""}}"#
        )]
        #[case::capture_screenshot(
            "obs.capture.screenshot",
            r#"{"path":{"type":"string","value":""},"source":{"type":"string","value":""}}"#
        )]
        #[case::collection_switch(
            "obs.collection.switch",
            r#"{"name":{"type":"string","value":""}}"#
        )]
        #[case::filter_set_enabled("obs.filter.set_enabled", r#"{"enabled":{"type":"bool","value":true},"filter":{"type":"string","value":""},"source":{"type":"string","value":""}}"#)]
        #[case::media_restart("obs.media.restart", r#"{"source":{"type":"string","value":""}}"#)]
        #[case::profile_switch("obs.profile.switch", r#"{"name":{"type":"string","value":""}}"#)]
        #[case::recording_get_status("obs.recording.get_status", r#"{}"#)]
        #[case::recording_pause("obs.recording.pause", r#"{}"#)]
        #[case::recording_resume("obs.recording.resume", r#"{}"#)]
        #[case::recording_set_active(
            "obs.recording.set_active",
            r#"{"on":{"type":"bool","value":true}}"#
        )]
        #[case::recording_set_directory(
            "obs.recording.set_directory",
            r#"{"path":{"type":"string","value":""}}"#
        )]
        #[case::recording_start("obs.recording.start", r#"{}"#)]
        #[case::recording_stop("obs.recording.stop", r#"{}"#)]
        #[case::recording_toggle_pause("obs.recording.toggle_pause", r#"{}"#)]
        #[case::replay_save("obs.replay.save", r#"{}"#)]
        #[case::replay_set_active(
            "obs.replay.set_active",
            r#"{"on":{"type":"bool","value":true}}"#
        )]
        #[case::replay_start("obs.replay.start", r#"{}"#)]
        #[case::replay_stop("obs.replay.stop", r#"{}"#)]
        #[case::scene_get_list("obs.scene.get_list", r#"{}"#)]
        #[case::scene_set_preview(
            "obs.scene.set_preview",
            r#"{"scene":{"type":"string","value":""}}"#
        )]
        #[case::scene_set_transition(
            "obs.scene.set_transition",
            r#"{"transition":{"type":"string","value":""}}"#
        )]
        #[case::scene_switch_current(
            "obs.scene.switch_current",
            r#"{"scene":{"type":"string","value":""}}"#
        )]
        #[case::source_get_input_settings(
            "obs.source.get_input_settings",
            r#"{"source":{"type":"string","value":""}}"#
        )]
        #[case::source_get_list("obs.source.get_list", r#"{}"#)]
        #[case::source_set_input_settings("obs.source.set_input_settings", r#"{"overlay":{"type":"bool","value":true},"settings_json":{"type":"string","value":"{}"},"source":{"type":"string","value":""}}"#)]
        #[case::source_set_locked("obs.source.set_locked", r#"{"locked":{"type":"bool","value":true},"scene":{"type":"string","value":""},"source":{"type":"string","value":""}}"#)]
        #[case::source_set_visible("obs.source.set_visible", r#"{"scene":{"type":"string","value":""},"source":{"type":"string","value":""},"visible":{"type":"bool","value":true}}"#)]
        #[case::streaming_get_status("obs.streaming.get_status", r#"{}"#)]
        #[case::streaming_send_caption(
            "obs.streaming.send_caption",
            r#"{"caption_text":{"type":"string","value":""}}"#
        )]
        #[case::streaming_set_active(
            "obs.streaming.set_active",
            r#"{"on":{"type":"bool","value":true}}"#
        )]
        #[case::streaming_start("obs.streaming.start", r#"{}"#)]
        #[case::streaming_stop("obs.streaming.stop", r#"{}"#)]
        #[case::studio_disable("obs.studio.disable", r#"{}"#)]
        #[case::studio_enable("obs.studio.enable", r#"{}"#)]
        #[case::studio_set_enabled(
            "obs.studio.set_enabled",
            r#"{"on":{"type":"bool","value":true}}"#
        )]
        #[case::studio_trigger_transition("obs.studio.trigger_transition", r#"{}"#)]
        #[case::virtualcam_set_active(
            "obs.virtualcam.set_active",
            r#"{"on":{"type":"bool","value":true}}"#
        )]
        fn matches_stored_format(#[case] id: &str, #[case] stored: &str) {
            let runner = registry_with(Arc::new(MockSink));
            let expected: serde_json::Value = serde_json::from_str(stored).unwrap();

            assert_eq!(
                serde_json::to_value(runner.get(id).unwrap().default_config()).unwrap(),
                expected
            );
        }

        #[test]
        fn fails_only_on_blank_required_name() {
            let reg = registry_with(Arc::new(MockSink));
            let incomplete: BTreeMap<String, String> = reg
                .all()
                .filter_map(|runner| {
                    let problem = runner.validate_config(&runner.default_config()).err()?;
                    Some((
                        runner.id().to_owned(),
                        problem.into_config_problem().to_string(),
                    ))
                })
                .collect();
            let expected: BTreeMap<String, String> = [
                ("obs.audio.set_mute", "source"),
                ("obs.audio.set_volume", "source"),
                ("obs.browser.refresh", "source"),
                ("obs.capture.screenshot", "source"),
                ("obs.collection.switch", "name"),
                ("obs.filter.set_enabled", "source"),
                ("obs.media.restart", "source"),
                ("obs.profile.switch", "name"),
                ("obs.recording.set_directory", "path"),
                ("obs.scene.set_preview", "scene"),
                ("obs.scene.set_transition", "transition"),
                ("obs.scene.switch_current", "scene"),
                ("obs.source.get_input_settings", "source"),
                ("obs.source.set_input_settings", "source"),
                ("obs.source.set_locked", "scene"),
                ("obs.source.set_visible", "scene"),
                ("obs.streaming.send_caption", "caption_text"),
            ]
            .into_iter()
            .map(|(id, key)| {
                (
                    id.to_owned(),
                    ConfigProblem::field(key, ConfigReason::Required).to_string(),
                )
            })
            .collect();
            assert_eq!(incomplete, expected);
        }
    }
}
