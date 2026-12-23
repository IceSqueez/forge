use forge_registry::{StepCardDetail, card_text};
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    BlankableSelectField, ConfigProblem, ConfigSpec, OptionalField, OptionalSwitch, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{
    ArgStack, MessageRef, PlatformId, SubActionConfig, SubActionOutcome, SubActionTelemetry,
};

use super::{SPEECH_TEXT, WAIT_FOR_COMPLETION};
use crate::installed_voice::installed_engine_voice;
use crate::speak_dispatcher::{SpeakDispatcher, SpeechOrigin, SpeechRequest};
use forge_audience_state::TwitchEmoteLexicon;

const SPEAK_KIND_ID: &str = "tts.speak.text";
const VOICE_KEY: &str = "voice";
const REWARD_ID_VARIABLE: &str = "reward.id";

const VOICE: OptionalField<BlankableSelectField<String>> = OptionalField {
    field: BlankableSelectField::new(
        VOICE_KEY,
        "Voice",
        forge_speech_types::ENGINE_VOICE_OPTIONS_KEY,
    ),
    switch: OptionalSwitch::SharedKey {
        label: Some("Voice (leave empty for the default voice)"),
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SPEECH_TEXT, &VOICE, &WAIT_FOR_COMPLETION]);

struct Speech {
    text: String,
    voice: Option<String>,
    wait_for_completion: bool,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<Speech, ConfigProblem> {
    Ok(Speech {
        text: SPEECH_TEXT.read(config, args)?,
        voice: VOICE.read(config, args)?.flatten(),
        wait_for_completion: WAIT_FOR_COMPLETION.read(config, args)?,
    })
}

pub struct SpeakRunner {
    speak: Arc<dyn SpeakDispatcher>,
    reward_emotes: TwitchEmoteLexicon,
}

impl SpeakRunner {
    pub fn new(speak: Arc<dyn SpeakDispatcher>) -> Self {
        Self {
            speak,
            reward_emotes: TwitchEmoteLexicon::default(),
        }
    }

    pub fn with_reward_emotes(mut self, lexicon: TwitchEmoteLexicon) -> Self {
        self.reward_emotes = lexicon;
        self
    }

    async fn installed_voice(&self, stored: Option<String>) -> Result<Option<String>, MessageRef> {
        let Some(stored) = stored else {
            return Ok(None);
        };
        installed_engine_voice(&stored, &self.speak.available_voices().await)
            .map(|voice| Some(voice.to_string()))
    }

    fn add_learned_reward_emotes(&self, origin: &mut SpeechOrigin, text: &str) {
        let from_twitch = origin
            .viewer
            .as_ref()
            .is_some_and(|viewer| viewer.platform == PlatformId::Twitch.as_str());
        if from_twitch {
            origin
                .message_emotes
                .extend(self.reward_emotes.codes_in(text));
        }
    }
}

impl StepCatalogEntry for SpeakRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Tts
    }
    fn label(&self) -> &str {
        "Speak Text"
    }
    fn summary(&self) -> &str {
        "Send text to the TTS speak queue, optionally with a chosen engine voice"
    }
    fn search_text(&self) -> &str {
        "speak tts text voice engine queue"
    }
    fn icon_name(&self) -> &str {
        "message-circle"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        Some(StepCardDetail::Text(
            card_text(config, super::SPEECH_TEXT_KEY)
                .unwrap_or("")
                .to_owned(),
        ))
    }
}

#[async_trait]
impl SubActionRunner for SpeakRunner {
    fn id(&self) -> &str {
        SPEAK_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, SPEAK_KIND_ID);
        let Speech {
            text,
            voice,
            wait_for_completion,
        } = match read_config(config, ctx.arg_stack) {
            Ok(speech) => speech,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let voice = match self.installed_voice(voice).await {
            Ok(voice) => voice,
            Err(reason) => {
                return (timer.finish(SubActionOutcome::Failed(reason.into())), None);
            }
        };

        let is_reward = ctx.arg_stack.get(REWARD_ID_VARIABLE).is_some();
        let mut origin = SpeechOrigin::from_args(ctx.arg_stack, Some(ctx.parent_event_id));
        if is_reward {
            self.add_learned_reward_emotes(&mut origin, &text);
        }
        let request = if is_reward {
            SpeechRequest::reward_sourced(text, voice, origin)
        } else {
            SpeechRequest::chosen_voice(text, voice, origin)
        };
        let dispatch_result = if wait_for_completion {
            self.speak.speak_and_wait(request, ctx.cancel.clone()).await
        } else {
            self.speak
                .speak_queued_for_run(request, ctx.cancel.clone())
                .await
        };

        (
            timer.finish(crate::speak_dispatcher::dispatch_outcome(&dispatch_result)),
            None,
        )
    }
}
