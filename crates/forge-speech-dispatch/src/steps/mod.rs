mod alias_set;
mod alias_switch;
mod queue_clear;
mod queue_pause;
mod queue_resume;
mod queue_skip;
mod speak;
mod speak_stop;
mod speak_with_engine;

use alias_set::AliasSetRunner;
use alias_switch::AliasSwitchRunner;
use queue_clear::QueueClearRunner;
use queue_pause::QueuePauseRunner;
use queue_resume::QueueResumeRunner;
use queue_skip::QueueSkipRunner;
pub use speak::SpeakRunner;
use speak_stop::SpeakStopRunner;
use speak_with_engine::SpeakWithEngineRunner;

use std::sync::Arc;

use forge_registry::{
    ConfigProblem, ConfigSpec, DependentSelectField, DynamicSelectField, PickedTextField,
    RegistryError, SubActionRegistry, TextEditor, TextField, TextPicker, ToggleField, TypedField,
};
use forge_speech_types::{ALIAS_OPTIONS_KEY, ENGINE_OPTIONS_KEY, VOICE_OPTIONS_PREFIX};
use forge_types::{ArgStack, SubActionConfig};

use crate::speak_dispatcher::SpeechPorts;
use forge_audience_state::TwitchEmoteLexicon;

const ENGINE_ID_KEY: &str = "engine_id";
const SPEECH_TEXT_KEY: &str = "text";

const ALIAS_NAME_KEY: &str = "alias_name";
const ALIAS_NAME_LABEL: &str = "Alias name";

const ALIAS_NAME: TextField = TextField {
    key: ALIAS_NAME_KEY,
    label: ALIAS_NAME_LABEL,
    editor: TextEditor::Line {
        placeholder: "e.g. %user% or viewer id",
    },
    default: "",
    required: true,
};

const KNOWN_ALIAS: PickedTextField = PickedTextField {
    key: ALIAS_NAME_KEY,
    label: ALIAS_NAME_LABEL,
    picker: TextPicker::Options {
        options_key: ALIAS_OPTIONS_KEY,
    },
    default: "",
    required: true,
};

const ENGINE: DynamicSelectField<String> =
    DynamicSelectField::new(ENGINE_ID_KEY, "Engine ID", ENGINE_OPTIONS_KEY);

const VOICE: DependentSelectField = DependentSelectField {
    key: "voice_id",
    label: "Voice ID",
    options_prefix: VOICE_OPTIONS_PREFIX,
    depends_on: ENGINE_ID_KEY,
};

const ALIAS_SPEC: ConfigSpec = ConfigSpec::new(&[&ALIAS_NAME, &ENGINE, &VOICE]);
const KNOWN_ALIAS_SPEC: ConfigSpec = ConfigSpec::new(&[&KNOWN_ALIAS, &ENGINE, &VOICE]);

const SPEECH_TEXT: TextField = TextField {
    key: SPEECH_TEXT_KEY,
    label: "Text",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const WAIT_FOR_COMPLETION: ToggleField = ToggleField {
    key: "wait_for_completion",
    label: "Wait for completion",
    default: true,
};

struct AliasTarget {
    alias_name: String,
    engine_id: String,
    voice_id: String,
}

fn read_alias(config: &SubActionConfig, args: &ArgStack) -> Result<AliasTarget, ConfigProblem> {
    Ok(AliasTarget {
        alias_name: ALIAS_NAME.read(config, args)?,
        engine_id: ENGINE.read(config, args)?,
        voice_id: VOICE.read(config, args)?,
    })
}

pub fn register_speech_sub_actions(
    reg: &mut SubActionRegistry,
    ports: SpeechPorts,
    reward_emotes: TwitchEmoteLexicon,
) -> Result<(), RegistryError> {
    let SpeechPorts {
        speech,
        queue,
        aliases,
    } = ports;
    reg.register(Box::new(
        SpeakRunner::new(Arc::clone(&speech)).with_reward_emotes(reward_emotes),
    ))?;
    reg.register(Box::new(SpeakWithEngineRunner::new(speech)))?;
    reg.register(Box::new(SpeakStopRunner::new(Arc::clone(&queue))))?;
    reg.register(Box::new(QueuePauseRunner::new(Arc::clone(&queue))))?;
    reg.register(Box::new(QueueResumeRunner::new(Arc::clone(&queue))))?;
    reg.register(Box::new(QueueClearRunner::new(Arc::clone(&queue))))?;
    reg.register(Box::new(QueueSkipRunner::new(queue)))?;
    reg.register(Box::new(AliasSetRunner::new(Arc::clone(&aliases))))?;
    reg.register(Box::new(AliasSwitchRunner::new(aliases)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use forge_registry::{CancelSignal, FormField, RunContext, SubActionRunner};
    use forge_types::{
        ArgStack, EventId, MessageCode, MessageRef, SubActionConfig, SubActionOutcome, Variant,
    };

    use super::*;
    use crate::speak_dispatcher::{
        SpeakDispatcher, SpeakQueueControl, SpeakingViewer, SpeechOrigin, SpeechPorts,
        SpeechRequest, SpeechVoice, VoiceAliasWriter, VoiceDescriptor,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum DispatchCall {
        SpeakWithEngine {
            text: String,
            engine_id: String,
            origin: SpeechOrigin,
        },
        StopCurrent,
        Pause,
        Resume,
        SkipCurrent,
        ClearKeepCurrent,
        AliasSet {
            viewer_id: String,
            viewer_name: String,
            engine_id: String,
            voice_id: String,
        },
        AliasSwitch {
            viewer_id: String,
            engine_id: String,
            voice_id: String,
        },
    }

    struct RecordingDispatcher {
        calls: Mutex<Vec<DispatchCall>>,
        fail: bool,
    }

    impl RecordingDispatcher {
        fn ok() -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                fail: false,
            })
        }

        fn failing() -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                fail: true,
            })
        }

        fn record(&self, call: DispatchCall) -> Result<(), MessageRef> {
            self.calls.lock().unwrap().push(call);
            if self.fail {
                Err(MessageRef::new(MessageCode::from_static(
                    "speak",
                    "queue_stopped",
                )))
            } else {
                Ok(())
            }
        }

        fn calls(&self) -> Vec<DispatchCall> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl SpeakDispatcher for RecordingDispatcher {
        async fn speak(&self, request: SpeechRequest) -> Result<(), MessageRef> {
            match request.voice {
                SpeechVoice::Engine(engine_id) => self.record(DispatchCall::SpeakWithEngine {
                    text: request.text,
                    engine_id,
                    origin: request.origin,
                }),
                SpeechVoice::Chosen(_) => Ok(()),
            }
        }

        async fn speak_queued_for_run(
            &self,
            request: SpeechRequest,
            _run: CancelSignal,
        ) -> Result<(), MessageRef> {
            self.speak(request).await
        }

        async fn speak_and_wait(
            &self,
            request: SpeechRequest,
            _cancel: CancelSignal,
        ) -> Result<(), MessageRef> {
            self.speak(request).await
        }

        async fn available_voices(&self) -> Vec<VoiceDescriptor> {
            Vec::new()
        }
    }

    #[async_trait]
    impl SpeakQueueControl for RecordingDispatcher {
        async fn stop_current(&self) -> Result<(), MessageRef> {
            self.record(DispatchCall::StopCurrent)
        }

        async fn pause(&self) -> Result<(), MessageRef> {
            self.record(DispatchCall::Pause)
        }

        async fn resume(&self) -> Result<(), MessageRef> {
            self.record(DispatchCall::Resume)
        }

        async fn skip_current(&self) -> Result<(), MessageRef> {
            self.record(DispatchCall::SkipCurrent)
        }

        async fn clear_keep_current(&self) -> Result<(), MessageRef> {
            self.record(DispatchCall::ClearKeepCurrent)
        }
    }

    #[async_trait]
    impl VoiceAliasWriter for RecordingDispatcher {
        async fn alias_set(
            &self,
            viewer_id: String,
            viewer_name: String,
            engine_id: String,
            voice_id: String,
        ) -> Result<(), MessageRef> {
            self.record(DispatchCall::AliasSet {
                viewer_id,
                viewer_name,
                engine_id,
                voice_id,
            })
        }

        async fn alias_switch(
            &self,
            viewer_id: String,
            engine_id: String,
            voice_id: String,
        ) -> Result<(), MessageRef> {
            self.record(DispatchCall::AliasSwitch {
                viewer_id,
                engine_id,
                voice_id,
            })
        }
    }

    fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn config(pairs: &[(&str, Variant)]) -> SubActionConfig {
        let mut cfg = SubActionConfig::new();
        for (k, v) in pairs {
            cfg.insert((*k).to_owned(), v.clone());
        }
        cfg
    }

    type RunnerFactory = fn(Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner>;

    fn speak_stop(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(SpeakStopRunner::new(disp))
    }

    fn queue_pause(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(QueuePauseRunner::new(disp))
    }

    fn queue_resume(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(QueueResumeRunner::new(disp))
    }

    fn queue_skip(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(QueueSkipRunner::new(disp))
    }

    fn queue_clear(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(QueueClearRunner::new(disp))
    }

    fn speak_with_engine(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(SpeakWithEngineRunner::new(disp))
    }

    fn alias_set(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(AliasSetRunner::new(disp))
    }

    fn alias_switch(disp: Arc<RecordingDispatcher>) -> Box<dyn SubActionRunner> {
        Box::new(AliasSwitchRunner::new(disp))
    }

    fn engine_config(engine_id: &str) -> SubActionConfig {
        config(&[
            ("text", Variant::String("Hi %user%".to_owned())),
            ("engine_id", Variant::String(engine_id.to_owned())),
        ])
    }

    fn alias_config(voice_id: &str) -> SubActionConfig {
        config(&[
            ("alias_name", Variant::String("%user%".to_owned())),
            ("engine_id", Variant::String("piper".to_owned())),
            ("voice_id", Variant::String(voice_id.to_owned())),
        ])
    }

    mod control_runner {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::speak_stop(speak_stop, DispatchCall::StopCurrent)]
        #[case::queue_pause(queue_pause, DispatchCall::Pause)]
        #[case::queue_resume(queue_resume, DispatchCall::Resume)]
        #[case::queue_skip(queue_skip, DispatchCall::SkipCurrent)]
        #[tokio::test]
        async fn forwards_to_its_dispatcher_method(
            #[case] factory: RunnerFactory,
            #[case] expected: DispatchCall,
        ) {
            let disp = RecordingDispatcher::ok();
            let runner = factory(disp.clone());
            let stack = ArgStack::new();

            runner
                .execute(&runner.default_config(), &make_ctx(&stack))
                .await;

            assert_eq!(disp.calls(), vec![expected]);
        }
    }

    #[rstest::rstest]
    #[case::speak_stop(speak_stop, SubActionConfig::new())]
    #[case::queue_pause(queue_pause, SubActionConfig::new())]
    #[case::queue_resume(queue_resume, SubActionConfig::new())]
    #[case::queue_skip(queue_skip, SubActionConfig::new())]
    #[case::queue_clear(queue_clear, SubActionConfig::new())]
    #[case::speak_with_engine(speak_with_engine, engine_config("piper"))]
    #[case::alias_set(alias_set, alias_config("en_US-amy-medium"))]
    #[case::alias_switch(alias_switch, alias_config("en_US-amy-medium"))]
    #[tokio::test]
    async fn runner_fails_step_when_dispatcher_refuses(
        #[case] factory: RunnerFactory,
        #[case] cfg: SubActionConfig,
    ) {
        let disp = RecordingDispatcher::failing();
        let runner = factory(disp.clone());
        let stack = ArgStack::new().set("user".to_owned(), Variant::String("Erin".to_owned()));

        let (telemetry, _) = runner.execute(&cfg, &make_ctx(&stack)).await;

        assert!(!disp.calls().is_empty(), "config must reach the dispatcher");
        assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
    }

    mod speak_with_engine {
        use super::*;

        #[tokio::test]
        async fn dispatches_interpolated_text_with_engine_and_chatting_viewer() {
            let disp = RecordingDispatcher::ok();
            let runner = SpeakWithEngineRunner::new(disp.clone());
            let stack = ArgStack::new()
                .set("user".to_owned(), Variant::String("Bob".to_owned()))
                .set("user_id".to_owned(), Variant::String("4411".to_owned()))
                .set("user_name".to_owned(), Variant::String("Bob".to_owned()))
                .set(
                    "user_platform".to_owned(),
                    Variant::String("kick".to_owned()),
                );
            let ctx = make_ctx(&stack);

            runner.execute(&engine_config("azure"), &ctx).await;

            assert_eq!(
                disp.calls(),
                vec![DispatchCall::SpeakWithEngine {
                    text: "Hi Bob".to_owned(),
                    engine_id: "azure".to_owned(),
                    origin: SpeechOrigin {
                        viewer: Some(SpeakingViewer {
                            platform: "kick".to_owned(),
                            id: "4411".to_owned(),
                            name: "Bob".to_owned(),
                        }),
                        caused_by: Some(ctx.parent_event_id),
                        ..Default::default()
                    },
                }]
            );
        }
    }

    mod alias {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn set_sends_interpolated_name_as_viewer_id_and_name() {
            let disp = RecordingDispatcher::ok();
            let runner = AliasSetRunner::new(disp.clone());
            let stack = ArgStack::new().set("user".to_owned(), Variant::String("Carol".to_owned()));

            runner
                .execute(&alias_config("en_US-amy-medium"), &make_ctx(&stack))
                .await;

            assert_eq!(
                disp.calls(),
                vec![DispatchCall::AliasSet {
                    viewer_id: "Carol".to_owned(),
                    viewer_name: "Carol".to_owned(),
                    engine_id: "piper".to_owned(),
                    voice_id: "en_US-amy-medium".to_owned(),
                }]
            );
        }

        #[tokio::test]
        async fn switch_sends_interpolated_name_as_viewer_id() {
            let disp = RecordingDispatcher::ok();
            let runner = AliasSwitchRunner::new(disp.clone());
            let stack = ArgStack::new().set("user".to_owned(), Variant::String("Dave".to_owned()));

            runner
                .execute(&alias_config("en_GB-alan-low"), &make_ctx(&stack))
                .await;

            assert_eq!(
                disp.calls(),
                vec![DispatchCall::AliasSwitch {
                    viewer_id: "Dave".to_owned(),
                    engine_id: "piper".to_owned(),
                    voice_id: "en_GB-alan-low".to_owned(),
                }]
            );
        }

        #[rstest]
        #[case::set(
            alias_set,
            DispatchCall::AliasSet {
                viewer_id: "twitch:Erin".to_owned(),
                viewer_name: "Erin".to_owned(),
                engine_id: "piper".to_owned(),
                voice_id: "en_US-amy-medium".to_owned(),
            }
        )]
        #[case::switch(
            alias_switch,
            DispatchCall::AliasSwitch {
                viewer_id: "twitch:Erin".to_owned(),
                engine_id: "piper".to_owned(),
                voice_id: "en_US-amy-medium".to_owned(),
            }
        )]
        #[tokio::test]
        async fn keys_alias_by_triggering_platform(
            #[case] factory: RunnerFactory,
            #[case] expected: DispatchCall,
        ) {
            let disp = RecordingDispatcher::ok();
            let runner = factory(disp.clone());
            let stack = ArgStack::new()
                .set("user".to_owned(), Variant::String("Erin".to_owned()))
                .set(
                    "user_platform".to_owned(),
                    Variant::String("twitch".to_owned()),
                );

            runner
                .execute(&alias_config("en_US-amy-medium"), &make_ctx(&stack))
                .await;

            assert_eq!(disp.calls(), vec![expected]);
        }

        fn field(kind_id: &str, key: &str) -> FormField {
            speech_registry()
                .get(kind_id)
                .unwrap_or_else(|| panic!("{kind_id} is not registered"))
                .config_fields()
                .into_iter()
                .find(|f| f.key() == key)
                .unwrap_or_else(|| panic!("{kind_id} declares no {key} field"))
        }

        #[rstest]
        #[case::set("tts.alias.set")]
        #[case::switch("tts.alias.switch_active")]
        fn engine_field_reads_engine_option_map(#[case] kind_id: &str) {
            assert!(matches!(
                field(kind_id, "engine_id"),
                FormField::DynamicSelect { options_key, .. } if options_key == "tts.engine_ids"
            ));
        }

        #[rstest]
        #[case::set("tts.alias.set")]
        #[case::switch("tts.alias.switch_active")]
        fn voice_field_reads_voices_keyed_by_engine(#[case] kind_id: &str) {
            assert!(matches!(
                field(kind_id, "voice_id"),
                FormField::DependentSelect { options_prefix, depends_on, .. }
                    if options_prefix == "tts.voices" && depends_on == "engine_id"
            ));
        }

        #[test]
        fn set_takes_typed_viewer_name_as_free_text() {
            assert!(matches!(
                field("tts.alias.set", "alias_name"),
                FormField::Text { .. }
            ));
        }

        #[test]
        fn switch_picks_alias_name_from_known_alias_keys() {
            assert!(matches!(
                field("tts.alias.switch_active", "alias_name"),
                FormField::DynamicSelect { options_key, .. } if options_key == "tts.alias_keys"
            ));
        }
    }

    mod queue_clear {
        use super::*;

        #[tokio::test]
        async fn keep_current_makes_single_clear_call() {
            let disp = RecordingDispatcher::ok();
            let runner = QueueClearRunner::new(disp.clone());
            let stack = ArgStack::new();

            runner
                .execute(&runner.default_config(), &make_ctx(&stack))
                .await;

            assert_eq!(disp.calls(), vec![DispatchCall::ClearKeepCurrent]);
        }

        #[tokio::test]
        async fn without_keep_current_stops_then_clears() {
            let disp = RecordingDispatcher::ok();
            let runner = QueueClearRunner::new(disp.clone());
            let stack = ArgStack::new();
            let cfg = config(&[("keep_current", Variant::Bool(false))]);

            runner.execute(&cfg, &make_ctx(&stack)).await;

            assert_eq!(
                disp.calls(),
                vec![DispatchCall::StopCurrent, DispatchCall::ClearKeepCurrent]
            );
        }

        #[tokio::test]
        async fn stop_failure_skips_clear() {
            let disp = RecordingDispatcher::failing();
            let runner = QueueClearRunner::new(disp.clone());
            let stack = ArgStack::new();
            let cfg = config(&[("keep_current", Variant::Bool(false))]);

            runner.execute(&cfg, &make_ctx(&stack)).await;

            assert_eq!(disp.calls(), vec![DispatchCall::StopCurrent]);
        }
    }

    fn speech_registry() -> forge_registry::SubActionRegistry {
        let mut reg = forge_registry::SubActionRegistry::new();
        register_speech_sub_actions(
            &mut reg,
            SpeechPorts::from_shared(RecordingDispatcher::ok()),
            forge_audience_state::TwitchEmoteLexicon::default(),
        )
        .unwrap();
        reg
    }

    #[test]
    fn dependent_field_names_sibling_of_its_own_schema() {
        let reg = speech_registry();
        let mut checked = 0;

        for runner in reg.all() {
            let fields = runner.config_fields();
            let keys: Vec<&str> = fields.iter().map(FormField::key).collect();
            for field in &fields {
                let FormField::DependentSelect {
                    key, depends_on, ..
                } = field
                else {
                    continue;
                };
                assert!(
                    keys.contains(depends_on),
                    "{}: field {key:?} depends on {depends_on:?}, which no field of its own schema declares",
                    runner.id()
                );
                assert!(
                    runner.default_config().contains_key(*depends_on),
                    "{}: {depends_on:?} drives {key:?} but has no default slot to read a value from",
                    runner.id()
                );
                checked += 1;
            }
        }

        assert!(
            checked >= 2,
            "expected the alias runners to declare dependent fields, found {checked}"
        );
    }

    #[derive(Default)]
    struct RunScopedEngine {
        queued: Mutex<Option<CancelSignal>>,
    }

    #[async_trait]
    impl SpeakDispatcher for RunScopedEngine {
        async fn speak(&self, _request: SpeechRequest) -> Result<(), MessageRef> {
            panic!("a queued step must stay tied to its run");
        }

        async fn speak_queued_for_run(
            &self,
            _request: SpeechRequest,
            run: CancelSignal,
        ) -> Result<(), MessageRef> {
            *self.queued.lock().unwrap() = Some(run);
            Ok(())
        }

        async fn speak_and_wait(
            &self,
            _request: SpeechRequest,
            _cancel: CancelSignal,
        ) -> Result<(), MessageRef> {
            panic!("a queued step must stay tied to its run");
        }

        async fn available_voices(&self) -> Vec<VoiceDescriptor> {
            Vec::new()
        }
    }

    #[tokio::test]
    async fn speak_with_engine_hands_run_signal_to_queue_when_not_waiting() {
        let speaker = Arc::new(RunScopedEngine::default());
        let runner = SpeakWithEngineRunner::new(speaker.clone());
        let stack = ArgStack::new();
        let ctx = make_ctx(&stack);
        let mut cfg = engine_config("azure");
        cfg.insert("wait_for_completion".to_owned(), Variant::Bool(false));

        runner.execute(&cfg, &ctx).await;
        ctx.cancel.cancel();

        assert!(
            speaker
                .queued
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .is_cancelled()
        );
    }
}
