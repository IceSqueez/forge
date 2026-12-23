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
