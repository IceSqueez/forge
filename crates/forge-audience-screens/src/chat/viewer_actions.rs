use forge_components::tr;
use forge_host::viewer_step;
pub(crate) use forge_platform_core::ViewerAction;
use forge_platform_core::ViewerRef;
use forge_speak_queue::AliasKey;
use forge_types::{PlatformId, SubActionStep};

use crate::chat_author::{AuthorHandle, AuthorKey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ViewerTarget {
    pub(crate) platform: PlatformId,
    pub(crate) name: String,
    pub(crate) viewer_id: Option<String>,
}

impl ViewerTarget {
    pub(crate) fn new(key: &AuthorKey, name: impl Into<String>) -> Self {
        let viewer_id = match &key.handle {
            AuthorHandle::ViewerId(id) => Some(id.to_string()),
            AuthorHandle::Name(_) => None,
        };
        Self {
            platform: key.platform,
            name: name.into(),
            viewer_id,
        }
    }

    pub(crate) fn tts_alias_key(&self) -> Option<String> {
        let id = self
            .viewer_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())?;
        Some(AliasKey::new(Some(self.platform), id).to_stored())
    }

    pub(crate) fn builtin_id(&self) -> String {
        self.platform.as_str().to_owned()
    }

    pub(crate) fn supports(&self, action: &ViewerAction) -> bool {
        self.step(action).is_some()
    }

    pub(crate) fn can_whisper(&self) -> bool {
        self.supports(&ViewerAction::Whisper(String::new()))
    }

    pub(crate) fn label(&self, action: &ViewerAction) -> String {
        let name = self.name.as_str();
        match action {
            ViewerAction::Shoutout => tr!("viewer_step_shoutout", name = name),
            ViewerAction::Whisper(_) => tr!("viewer_step_whisper", name = name),
            ViewerAction::Timeout { .. } => tr!("viewer_step_timeout", name = name),
            ViewerAction::Ban => tr!("viewer_step_ban", name = name),
            ViewerAction::Unban => tr!("viewer_step_unban", name = name),
        }
    }

    pub(crate) fn step(&self, action: &ViewerAction) -> Option<SubActionStep> {
        let viewer = ViewerRef {
            name: &self.name,
            viewer_id: self.viewer_id.as_deref(),
        };
        let step = viewer_step(self.platform, viewer, action)?;
        Some(SubActionStep {
            kind_id: step.kind_id.to_owned(),
            config: step.config,
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: Some(self.label(action)),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::PlatformId;
    use forge_types::Variant;

    use forge_speak_queue::SpeakEvent;
    use forge_speech_dispatch::{SpeechOrigin, SpeechRequest};
    use forge_speech_types::{AliasId, AliasState, EngineId, VoiceAlias, VoiceId};
    use forge_types::ArgStack;
    use rstest::rstest;

    use super::{ViewerAction, ViewerTarget};
    use crate::chat_author::AuthorKey;
    use crate::test_support::{spawn_speak_queue, speak_dispatcher_over, within_hang_guard};

    fn by_id(platform: PlatformId, viewer_id: &str) -> ViewerTarget {
        ViewerTarget::new(&AuthorKey::by_viewer_id(platform, viewer_id), "alice")
    }

    fn by_name(platform: PlatformId, name: &str) -> ViewerTarget {
        ViewerTarget::new(&AuthorKey::by_name(platform, name), name)
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn config(entries: &[(&str, Variant)]) -> BTreeMap<String, Variant> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn kind_and_config(
        target: &ViewerTarget,
        action: &ViewerAction,
    ) -> Option<(String, BTreeMap<String, Variant>)> {
        target.step(action).map(|step| (step.kind_id, step.config))
    }

    fn twitch() -> ViewerTarget {
        by_id(PlatformId::Twitch, "1001")
    }

    mod step {
        use super::*;

        #[test]
        fn carries_platform_step_for_viewer_id_target() {
            assert_eq!(
                kind_and_config(&twitch(), &ViewerAction::Ban),
                Some((
                    "twitch.moderation.ban_user".to_owned(),
                    config(&[("target_user_id", text("1001"))])
                ))
            );
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        fn absent_for_name_only_target(#[case] platform: PlatformId) {
            assert_eq!(by_name(platform, "alice").step(&ViewerAction::Ban), None);
        }
    }

    mod tts_alias_key {
        use super::*;

        #[rstest]
        #[case::twitch_name_only(by_name(PlatformId::Twitch, "alice"))]
        #[case::youtube_name_only(by_name(PlatformId::YouTube, "alice"))]
        #[case::kick_name_only(by_name(PlatformId::Kick, "alice"))]
        #[case::empty_id(by_id(PlatformId::Twitch, ""))]
        #[case::blank_id(by_id(PlatformId::Kick, "   "))]
        fn absent_without_usable_id(#[case] target: ViewerTarget) {
            assert_eq!(target.tts_alias_key(), None);
        }

        async fn first_outcome(stream: &mut forge_speak_queue::SpeakEventStream) -> SpeakEvent {
            within_hang_guard(async {
                loop {
                    if let Ok(
                        event @ (SpeakEvent::Skipped { .. }
                        | SpeakEvent::Failed { .. }
                        | SpeakEvent::Finished { .. }),
                    ) = stream.recv().await
                    {
                        return event;
                    }
                }
            })
            .await
        }

        #[rstest]
        #[case::twitch_trimmed(PlatformId::Twitch, " 141981764 ", "twitch", "141981764")]
        #[case::youtube(PlatformId::YouTube, "UCx9-abc_DEF", "youtube", "UCx9-abc_DEF")]
        #[case::kick(PlatformId::Kick, "4242", "kick", "4242")]
        #[tokio::test]
        async fn matches_speech_queue_identity(
            #[case] platform: PlatformId,
            #[case] viewer_id: &str,
            #[case] ingest_platform: &str,
            #[case] ingest_id: &str,
        ) {
            let target = by_id(platform, viewer_id);
            let key = target
                .tts_alias_key()
                .expect("an id-keyed viewer has a key");
            let (speak, mut stream, _resolver) = spawn_speak_queue(vec![VoiceAlias {
                id: AliasId::generate(),
                alias_key: key.clone(),
                viewer_name: target.name.clone(),
                engine_id: EngineId(String::new()),
                voice_id: VoiceId(String::new()),
                pitch_semitones: None,
                rate_multiplier: None,
                state: AliasState::Blocked,
            }]);
            let dispatcher = speak_dispatcher_over(speak);
            let args = [
                ("user_platform", ingest_platform),
                ("user_id", ingest_id),
                ("user_name", "renamed_since"),
            ]
            .into_iter()
            .fold(ArgStack::new(), |stack, (name, value)| {
                stack.set(name.to_owned(), text(value))
            });

            dispatcher
                .speak(SpeechRequest::chosen_voice(
                    "hello chat".to_owned(),
                    None,
                    SpeechOrigin::from_args(&args, None),
                ))
                .await
                .expect("dispatch");

            assert!(
                matches!(
                    first_outcome(&mut stream).await,
                    SpeakEvent::Skipped { ref message, .. }
                        if message.code().to_string() == "speak.skipped_alias"
                ),
                "{key:?} did not match the queued speaker"
            );
        }
    }
}
