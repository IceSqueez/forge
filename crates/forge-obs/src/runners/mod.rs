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

    mod signal_runners {
        use super::*;

        #[tokio::test]
        async fn send_matching_sink_call() {
            let signals: [(&str, &str); 13] = [
                ("obs.recording.start", "start_record"),
                ("obs.recording.stop", "stop_record"),
                ("obs.recording.pause", "pause_record"),
                ("obs.recording.resume", "resume_record"),
                ("obs.recording.toggle_pause", "toggle_record_pause"),
                ("obs.streaming.start", "start_stream"),
                ("obs.streaming.stop", "stop_stream"),
                ("obs.replay.start", "start_replay_buffer"),
                ("obs.replay.stop", "stop_replay_buffer"),
                ("obs.replay.save", "save_replay_buffer"),
                ("obs.studio.enable", "set_studio_mode(true)"),
                ("obs.studio.disable", "set_studio_mode(false)"),
                ("obs.studio.trigger_transition", "trigger_studio_transition"),
            ];
            let mut sent = Vec::new();
            for (id, _) in signals {
                let sink = RecordingSink::new();
                let reg = registry_with(Arc::clone(&sink) as Arc<dyn ObsSink>);
                let stack = ArgStack::new();
                let (telemetry, produced) = reg
                    .get(id)
                    .unwrap()
                    .execute(&BTreeMap::new(), &make_ctx(&stack))
                    .await;
                sent.push((
                    telemetry.kind,
                    sink.calls(),
                    telemetry.outcome,
                    produced.is_none(),
                ));
            }

            let expected: Vec<_> = signals
                .into_iter()
                .map(|(id, call)| {
                    (
                        id.to_owned(),
                        vec![call.to_owned()],
                        SubActionOutcome::Success,
                        true,
                    )
                })
                .collect();
            assert_eq!(sent, expected);
        }
    }

    mod failing_sink {
        use super::*;

        #[rstest]
        #[case::recording_start("obs.recording.start", BTreeMap::new())]
        #[case::streaming_set_active("obs.streaming.set_active", on_flag(true))]
        #[case::studio_set_enabled("obs.studio.set_enabled", on_flag(true))]
        #[case::source_set_visible("obs.source.set_visible", scene_item("visible", true))]
        #[case::source_set_locked("obs.source.set_locked", scene_item("locked", true))]
        #[case::browser_refresh("obs.browser.refresh", one_string("source", "Overlay"))]
        #[case::recording_set_directory(
            "obs.recording.set_directory",
            one_string("path", "/tmp/rec")
        )]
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

        #[tokio::test]
        async fn route_on_flag() {
            let routes: [(&str, bool, &str); 10] = [
                ("obs.streaming.set_active", true, "start_stream"),
                ("obs.streaming.set_active", false, "stop_stream"),
                ("obs.recording.set_active", true, "start_record"),
                ("obs.recording.set_active", false, "stop_record"),
                ("obs.virtualcam.set_active", true, "start_virtual_cam"),
                ("obs.virtualcam.set_active", false, "stop_virtual_cam"),
                ("obs.replay.set_active", true, "start_replay_buffer"),
                ("obs.replay.set_active", false, "stop_replay_buffer"),
                ("obs.studio.set_enabled", true, "set_studio_mode(true)"),
                ("obs.studio.set_enabled", false, "set_studio_mode(false)"),
            ];
            let mut sent = Vec::new();
            for (id, on, _) in routes {
                sent.push(calls_after(id, on_flag(on), ArgStack::new()).await);
            }

            let expected: Vec<Vec<String>> = routes
                .into_iter()
                .map(|(_, _, call)| vec![call.to_owned()])
                .collect();
            assert_eq!(sent, expected);
        }
    }

    mod single_string_runners {
        use super::*;

        #[tokio::test]
        async fn forward_interpolated_value() {
            let runners: [(&str, &str, &str); 7] = [
                ("obs.browser.refresh", "source", "refresh_browser_source"),
                ("obs.media.restart", "source", "restart_media_input"),
                ("obs.scene.set_preview", "scene", "set_preview_scene"),
                (
                    "obs.scene.set_transition",
                    "transition",
                    "set_current_scene_transition",
                ),
                (
                    "obs.recording.set_directory",
                    "path",
                    "set_record_directory",
                ),
                ("obs.profile.switch", "name", "set_current_profile"),
                (
                    "obs.collection.switch",
                    "name",
                    "set_current_scene_collection",
                ),
            ];
            let mut sent = Vec::new();
            for (id, key, _) in runners {
                let stack = ArgStack::new().set(
                    "picked".to_owned(),
                    Variant::String("Late Night".to_owned()),
                );
                sent.push(calls_after(id, one_string(key, "%picked% Setup"), stack).await);
            }

            let expected: Vec<Vec<String>> = runners
                .into_iter()
                .map(|(_, _, call)| vec![format!("{call}(Late Night Setup)")])
                .collect();
            assert_eq!(sent, expected);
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

        type Siblings = &'static [(&'static str, &'static str)];

        const REQUIRED_FIELDS: [(&str, &str, Siblings); 21] = [
            ("obs.browser.refresh", "source", &[]),
            ("obs.media.restart", "source", &[]),
            ("obs.profile.switch", "name", &[]),
            ("obs.collection.switch", "name", &[]),
            ("obs.recording.set_directory", "path", &[]),
            ("obs.scene.switch_current", "scene", &[]),
            ("obs.scene.set_preview", "scene", &[]),
            ("obs.scene.set_transition", "transition", &[]),
            ("obs.audio.set_mute", "source", &[]),
            ("obs.audio.set_volume", "source", &[("volume_db", "-6.0")]),
            ("obs.source.get_input_settings", "source", &[]),
            ("obs.streaming.send_caption", "caption_text", &[]),
            (
                "obs.source.set_input_settings",
                "source",
                &[("settings_json", "{}")],
            ),
            ("obs.source.set_visible", "scene", &[("source", "Cam")]),
            ("obs.source.set_visible", "source", &[("scene", "Gameplay")]),
            ("obs.source.set_locked", "scene", &[("source", "Cam")]),
            ("obs.source.set_locked", "source", &[("scene", "Gameplay")]),
            ("obs.filter.set_enabled", "source", &[("filter", "Blur")]),
            ("obs.filter.set_enabled", "filter", &[("source", "Cam")]),
            (
                "obs.capture.screenshot",
                "source",
                &[("path", "/tmp/shot.png")],
            ),
            ("obs.capture.screenshot", "path", &[("source", "Cam")]),
        ];

        #[test]
        fn accept_usable_name() {
            let rejected: Vec<(&str, &str, Option<String>)> = REQUIRED_FIELDS
                .into_iter()
                .filter_map(|(id, key, siblings)| {
                    let mut config = strings(siblings);
                    config.insert(key.to_owned(), Variant::String("Late Night".to_owned()));
                    rejected_key(id, &config).map(|field| (id, key, Some(field)))
                })
                .collect();

            assert_eq!(rejected, Vec::new());
        }

        #[test]
        fn reject_missing_on_own_key() {
            let rejected: Vec<(&str, Option<String>)> = REQUIRED_FIELDS
                .into_iter()
                .map(|(id, _, siblings)| (id, rejected_key(id, &strings(siblings))))
                .collect();

            let expected: Vec<(&str, Option<String>)> = REQUIRED_FIELDS
                .into_iter()
                .map(|(id, key, _)| (id, Some(key.to_owned())))
                .collect();
            assert_eq!(rejected, expected);
        }
    }

    mod scene_item_runners {
        use super::*;

        #[rstest]
        #[case::set_visible_on("obs.source.set_visible", "visible", true, "set_source_visible")]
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
        #[case::source_set_visible("obs.source.set_visible")]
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
        #[case::source_set_visible("obs.source.set_visible")]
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

        #[test]
        fn matches_stored_format() {
            let reg = registry_with(Arc::new(MockSink));
            let stored: BTreeMap<String, serde_json::Value> = reg
                .all()
                .map(|runner| {
                    (
                        runner.id().to_owned(),
                        serde_json::to_value(runner.default_config()).unwrap(),
                    )
                })
                .collect();

            let expected: BTreeMap<String, serde_json::Value> = [
                ("obs.audio.set_mute", r#"{"muted":{"type":"bool","value":true},"source":{"type":"string","value":""}}"#),
                ("obs.audio.set_volume", r#"{"source":{"type":"string","value":""},"volume_db":{"type":"string","value":"0.0"}}"#),
                ("obs.browser.refresh", r#"{"source":{"type":"string","value":""}}"#),
                ("obs.capture.screenshot", r#"{"path":{"type":"string","value":""},"source":{"type":"string","value":""}}"#),
                ("obs.collection.switch", r#"{"name":{"type":"string","value":""}}"#),
                ("obs.filter.set_enabled", r#"{"enabled":{"type":"bool","value":true},"filter":{"type":"string","value":""},"source":{"type":"string","value":""}}"#),
                ("obs.media.restart", r#"{"source":{"type":"string","value":""}}"#),
                ("obs.profile.switch", r#"{"name":{"type":"string","value":""}}"#),
                ("obs.recording.get_status", r#"{}"#),
                ("obs.recording.pause", r#"{}"#),
                ("obs.recording.resume", r#"{}"#),
                ("obs.recording.set_active", r#"{"on":{"type":"bool","value":true}}"#),
                ("obs.recording.set_directory", r#"{"path":{"type":"string","value":""}}"#),
                ("obs.recording.start", r#"{}"#),
                ("obs.recording.stop", r#"{}"#),
                ("obs.recording.toggle_pause", r#"{}"#),
                ("obs.replay.save", r#"{}"#),
                ("obs.replay.set_active", r#"{"on":{"type":"bool","value":true}}"#),
                ("obs.replay.start", r#"{}"#),
                ("obs.replay.stop", r#"{}"#),
                ("obs.scene.get_list", r#"{}"#),
                ("obs.scene.set_preview", r#"{"scene":{"type":"string","value":""}}"#),
                ("obs.scene.set_transition", r#"{"transition":{"type":"string","value":""}}"#),
                ("obs.scene.switch_current", r#"{"scene":{"type":"string","value":""}}"#),
                ("obs.source.get_input_settings", r#"{"source":{"type":"string","value":""}}"#),
                ("obs.source.get_list", r#"{}"#),
                ("obs.source.set_input_settings", r#"{"overlay":{"type":"bool","value":true},"settings_json":{"type":"string","value":"{}"},"source":{"type":"string","value":""}}"#),
                ("obs.source.set_locked", r#"{"locked":{"type":"bool","value":true},"scene":{"type":"string","value":""},"source":{"type":"string","value":""}}"#),
                ("obs.source.set_visible", r#"{"scene":{"type":"string","value":""},"source":{"type":"string","value":""},"visible":{"type":"bool","value":true}}"#),
                ("obs.streaming.get_status", r#"{}"#),
                ("obs.streaming.send_caption", r#"{"caption_text":{"type":"string","value":""}}"#),
                ("obs.streaming.set_active", r#"{"on":{"type":"bool","value":true}}"#),
                ("obs.streaming.start", r#"{}"#),
                ("obs.streaming.stop", r#"{}"#),
                ("obs.studio.disable", r#"{}"#),
                ("obs.studio.enable", r#"{}"#),
                ("obs.studio.set_enabled", r#"{"on":{"type":"bool","value":true}}"#),
                ("obs.studio.trigger_transition", r#"{}"#),
                ("obs.virtualcam.set_active", r#"{"on":{"type":"bool","value":true}}"#),
            ]
            .into_iter()
            .map(|(id, json)| (id.to_owned(), serde_json::from_str(json).unwrap()))
            .collect();
            assert_eq!(stored, expected);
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
