use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{ActorRole, ActorSlot, CancelSignal, CanonicalVariable, message_emote_codes};
use forge_types::{ArgStack, EventId, MessageRef, SubActionOutcome, UserText, Variant};
use tokio::sync::watch;

pub(crate) fn dispatch_outcome<T>(result: &Result<T, MessageRef>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => SubActionOutcome::Failed(UserText::Message(error.clone())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceDescriptor {
    pub id: String,
    pub name: String,
    pub locale: String,
    pub engine_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakingViewer {
    pub platform: String,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechOrigin {
    pub viewer: Option<SpeakingViewer>,
    pub caused_by: Option<EventId>,
    pub message_emotes: Vec<String>,
}

impl SpeechOrigin {
    pub fn from_args(args: &ArgStack, caused_by: Option<EventId>) -> Self {
        Self {
            viewer: principal_viewer(args),
            caused_by,
            message_emotes: message_emote_codes(args),
        }
    }
}

pub(crate) fn platform_scoped_alias_key(args: &ArgStack, alias_name: &str) -> String {
    if alias_name.contains(':') {
        return alias_name.to_owned();
    }
    match principal_text(args, ActorSlot::Platform) {
        Some(platform) => format!("{platform}:{alias_name}"),
        None => alias_name.to_owned(),
    }
}

fn principal_text(args: &ArgStack, slot: ActorSlot) -> Option<&str> {
    match args.get(CanonicalVariable::actor(ActorRole::Principal, slot).name()) {
        Some(Variant::String(value)) if !value.trim().is_empty() => Some(value.trim()),
        _ => None,
    }
}

fn principal_viewer(args: &ArgStack) -> Option<SpeakingViewer> {
    let login = principal_text(args, ActorSlot::Login);
    let id = principal_text(args, ActorSlot::Id).or(login)?;
    let name = principal_text(args, ActorSlot::Name)
        .or(login)
        .unwrap_or(id);
    Some(SpeakingViewer {
        platform: principal_text(args, ActorSlot::Platform)
            .unwrap_or_default()
            .to_owned(),
        id: id.to_owned(),
        name: name.to_owned(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowSpeech {
    pub text: String,
    pub voice: Option<String>,
    pub overlay: String,
    pub show: String,
    pub origin: SpeechOrigin,
}

#[derive(Debug, Clone)]
pub struct SpeechStartSignal(Arc<watch::Sender<bool>>);

impl SpeechStartSignal {
    pub fn new() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }

    pub fn mark_started(&self) {
        self.0.send_replace(true);
    }

    pub async fn started(&self) {
        let mut seen = self.0.subscribe();
        #[expect(
            clippy::let_underscore_must_use,
            reason = "a dropped start signal also releases the waiter"
        )]
        let _ = seen.wait_for(|started| *started).await;
    }
}

impl Default for SpeechStartSignal {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechVoice {
    Chosen(Option<String>),
    Engine(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechRequest {
    pub text: String,
    pub voice: SpeechVoice,
    pub is_reward: bool,
    pub origin: SpeechOrigin,
}

impl SpeechRequest {
    pub fn chosen_voice(text: String, voice: Option<String>, origin: SpeechOrigin) -> Self {
        Self {
            text,
            voice: SpeechVoice::Chosen(voice),
            is_reward: false,
            origin,
        }
    }

    pub fn reward_sourced(text: String, voice: Option<String>, origin: SpeechOrigin) -> Self {
        Self {
            is_reward: true,
            ..Self::chosen_voice(text, voice, origin)
        }
    }

    pub fn with_engine(text: String, engine_id: String, origin: SpeechOrigin) -> Self {
        Self {
            text,
            voice: SpeechVoice::Engine(engine_id),
            is_reward: false,
            origin,
        }
    }
}

#[async_trait]
pub trait SpeakDispatcher: Send + Sync {
    async fn speak(&self, request: SpeechRequest) -> Result<(), MessageRef>;

    async fn speak_queued_for_run(
        &self,
        request: SpeechRequest,
        run: CancelSignal,
    ) -> Result<(), MessageRef>;

    async fn speak_and_wait(
        &self,
        request: SpeechRequest,
        cancel: CancelSignal,
    ) -> Result<(), MessageRef>;

    async fn available_voices(&self) -> Vec<VoiceDescriptor>;
}

#[async_trait]
pub trait ShowSpeaker: Send + Sync {
    async fn speak_for_show(
        &self,
        speech: ShowSpeech,
        cancel: CancelSignal,
        started: SpeechStartSignal,
    ) -> Result<(), MessageRef>;

    fn check_voice(&self, encoded: &str) -> Result<(), MessageRef>;
}

#[async_trait]
pub trait SpeakQueueControl: Send + Sync {
    async fn stop_current(&self) -> Result<(), MessageRef>;

    async fn pause(&self) -> Result<(), MessageRef>;

    async fn resume(&self) -> Result<(), MessageRef>;

    async fn skip_current(&self) -> Result<(), MessageRef>;

    async fn clear_keep_current(&self) -> Result<(), MessageRef>;
}

#[async_trait]
pub trait VoiceAliasWriter: Send + Sync {
    async fn alias_set(
        &self,
        viewer_id: String,
        viewer_name: String,
        engine_id: String,
        voice_id: String,
    ) -> Result<(), MessageRef>;

    async fn alias_switch(
        &self,
        viewer_id: String,
        engine_id: String,
        voice_id: String,
    ) -> Result<(), MessageRef>;
}

#[derive(Clone)]
pub struct SpeechPorts {
    pub speech: Arc<dyn SpeakDispatcher>,
    pub queue: Arc<dyn SpeakQueueControl>,
    pub aliases: Arc<dyn VoiceAliasWriter>,
}

impl SpeechPorts {
    pub fn from_shared<T>(speaker: Arc<T>) -> Self
    where
        T: SpeakDispatcher + SpeakQueueControl + VoiceAliasWriter + 'static,
    {
        Self {
            speech: Arc::clone(&speaker) as Arc<dyn SpeakDispatcher>,
            queue: Arc::clone(&speaker) as Arc<dyn SpeakQueueControl>,
            aliases: speaker as Arc<dyn VoiceAliasWriter>,
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_types::MessageCode;
    use rstest::rstest;

    use super::*;

    fn stack(pairs: &[(&str, &str)]) -> ArgStack {
        pairs.iter().fold(ArgStack::new(), |stack, (key, value)| {
            stack.set((*key).to_owned(), Variant::String((*value).to_owned()))
        })
    }

    fn viewer(platform: &str, id: &str, name: &str) -> Option<SpeakingViewer> {
        Some(SpeakingViewer {
            platform: platform.to_owned(),
            id: id.to_owned(),
            name: name.to_owned(),
        })
    }

    mod principal_viewer {
        use super::*;

        #[rstest]
        #[case::all_slots(
            &[("user_id", "77"), ("user_name", "Aurora"), ("user_login", "aurora"), ("user_platform", "kick")],
            viewer("kick", "77", "Aurora")
        )]
        #[case::login_only(&[("user_login", "aurora")], viewer("", "aurora", "aurora"))]
        #[case::id_and_login_without_name(
            &[("user_id", "77"), ("user_login", "aurora")],
            viewer("", "77", "aurora")
        )]
        #[case::id_only(&[("user_id", "77")], viewer("", "77", "77"))]
        #[case::blank_id_and_name(
            &[("user_id", "  "), ("user_name", " "), ("user_login", "aurora")],
            viewer("", "aurora", "aurora")
        )]
        #[case::padded_values(
            &[("user_id", " 77 "), ("user_name", " Aurora ")],
            viewer("", "77", "Aurora")
        )]
        #[case::unicode_name(&[("user_id", "9"), ("user_name", "Зірка")], viewer("", "9", "Зірка"))]
        fn fills_missing_slots_from_login(
            #[case] pairs: &[(&str, &str)],
            #[case] expected: Option<SpeakingViewer>,
        ) {
            assert_eq!(
                SpeechOrigin::from_args(&stack(pairs), None).viewer,
                expected
            );
        }

        #[rstest]
        #[case::no_args(&[])]
        #[case::name_and_platform_only(&[("user_name", "Aurora"), ("user_platform", "kick")])]
        #[case::blank_id_and_login(&[("user_id", ""), ("user_login", "   ")])]
        #[case::legacy_user_only(&[("user", "Aurora")])]
        fn is_absent_without_id_or_login(#[case] pairs: &[(&str, &str)]) {
            assert_eq!(SpeechOrigin::from_args(&stack(pairs), None).viewer, None);
        }
    }

    mod platform_scoped_alias_key {
        use super::*;

        #[rstest]
        #[case::twitch(&[("user_platform", "twitch")], "twitch:Alice")]
        #[case::padded_platform(&[("user_platform", " kick ")], "kick:Alice")]
        fn prefixes_triggering_platform(#[case] pairs: &[(&str, &str)], #[case] expected: &str) {
            assert_eq!(platform_scoped_alias_key(&stack(pairs), "Alice"), expected);
        }

        #[rstest]
        #[case::no_platform(&[])]
        #[case::blank_platform(&[("user_platform", "   ")])]
        fn keeps_name_without_triggering_platform(#[case] pairs: &[(&str, &str)]) {
            assert_eq!(platform_scoped_alias_key(&stack(pairs), "Alice"), "Alice");
        }

        #[rstest]
        #[case::other_platform(&[("user_platform", "twitch")], "youtube:Alice")]
        #[case::no_platform(&[], "kick:Alice")]
        fn keeps_already_scoped_name(#[case] pairs: &[(&str, &str)], #[case] name: &str) {
            assert_eq!(platform_scoped_alias_key(&stack(pairs), name), name);
        }
    }

    mod dispatch_outcome {
        use super::*;

        #[test]
        fn passes_success_through() {
            assert_eq!(
                super::super::dispatch_outcome(&Ok(())),
                SubActionOutcome::Success
            );
        }

        #[test]
        fn wraps_error_message_as_localizable_text() {
            let queue_stopped = MessageRef::new(MessageCode::from_static("speak", "queue_stopped"));

            assert_eq!(
                super::super::dispatch_outcome::<()>(&Err(queue_stopped.clone())),
                SubActionOutcome::Failed(UserText::Message(queue_stopped))
            );
        }
    }
}
