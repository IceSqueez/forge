use forge_speak_queue::vocabulary::messages;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_audio::{PlaybackCorrelation, PlaybackTarget, RemoteDestinationId};
use forge_registry::CancelSignal;
use forge_script::{ScriptError, SpeakRequester};
use forge_speak_queue::{
    Priority, RequestId, SpeakCommand, SpeakError, SpeakEvent, SpeakEventStream, SpeakQueueHandle,
    SpeakRequest,
};
use forge_speech_dispatch::{
    ShowSpeaker, ShowSpeech, SpeakDispatcher, SpeakQueueControl, SpeakingViewer, SpeechOrigin,
    SpeechRequest, SpeechStartSignal, SpeechVoice, VoiceAliasWriter, VoiceDescriptor,
    installed_engine_voice,
};
use forge_speech_types::{AliasId, AliasState, VoiceAlias};
use forge_speech_types::{EngineId, VoiceId};
use forge_types::MessageRef;

const SPEAK_WAIT_HARD_CAP: Duration = Duration::from_secs(600);
const SYSTEM_SPEAKER_ID: &str = "system";
const SYSTEM_SPEAKER_NAME: &str = "Forge";

fn queue_identity(viewer: Option<SpeakingViewer>) -> (String, String) {
    match viewer {
        Some(viewer) if viewer.platform.is_empty() => (viewer.id, viewer.name),
        Some(viewer) => (format!("{}:{}", viewer.platform, viewer.id), viewer.name),
        None => (SYSTEM_SPEAKER_ID.to_owned(), SYSTEM_SPEAKER_NAME.to_owned()),
    }
}

pub(crate) struct SpeakBridge {
    handle: Arc<SpeakQueueHandle>,
}

impl SpeakBridge {
    pub(crate) fn new(handle: Arc<SpeakQueueHandle>) -> Self {
        Self { handle }
    }

    async fn enqueue(
        &self,
        text: String,
        engine_override: Option<EngineId>,
        voice_override: Option<VoiceId>,
        is_reward: bool,
        target: Option<PlaybackTarget>,
        origin: SpeechOrigin,
    ) -> Result<RequestId, MessageRef> {
        let request_id = RequestId::new();
        let (viewer_id, viewer_name) = queue_identity(origin.viewer);
        let request = SpeakRequest {
            request_id: request_id.clone(),
            viewer_id,
            viewer_name,
            text,
            priority: Priority::Normal,
            engine_override,
            voice_override,
            source_event_id: origin.caused_by,
            is_reward,
            target,
            message_emotes: origin.message_emotes.into_iter().collect(),
        };
        self.handle
            .send(SpeakCommand::Enqueue(request))
            .await
            .map_err(|e| messages::queue_failure(&e))?;
        Ok(request_id)
    }

    fn voice_descriptors(&self) -> Vec<VoiceDescriptor> {
        self.handle
            .available_voices()
            .iter()
            .map(|v| VoiceDescriptor {
                id: v.id.0.clone(),
                name: v.name.clone(),
                locale: v.locale.clone(),
                engine_id: v.engine_id.0.clone(),
            })
            .collect()
    }

    fn installed_voice_overrides(
        &self,
        voice: Option<&str>,
    ) -> Result<(Option<EngineId>, Option<VoiceId>), MessageRef> {
        let Some(encoded) = voice else {
            return Ok((None, None));
        };
        let voice = installed_engine_voice(encoded, &self.voice_descriptors())?;
        Ok((
            Some(EngineId(voice.engine_id)),
            Some(VoiceId(voice.voice_id)),
        ))
    }

    fn request_overrides(
        &self,
        voice: &SpeechVoice,
    ) -> Result<(Option<EngineId>, Option<VoiceId>), MessageRef> {
        match voice {
            SpeechVoice::Chosen(voice) => self.installed_voice_overrides(voice.as_deref()),
            SpeechVoice::Engine(engine_id) => Ok((Some(EngineId(engine_id.clone())), None)),
        }
    }

    async fn withdraw_unfinished(
        &self,
        withdrawal: SpeakCommand,
        outcome: Result<(), MessageRef>,
    ) -> Result<(), MessageRef> {
        if outcome.is_err()
            && let Err(error) = self.dispatch(withdrawal).await
        {
            tracing::warn!(error = %error.code(), "abandoned speech could not be withdrawn");
        }
        outcome
    }

    fn withdraw_when_run_stops(
        &self,
        mut events: SpeakEventStream,
        request_id: RequestId,
        run: CancelSignal,
    ) {
        let handle = Arc::clone(&self.handle);
        tokio::spawn(async move {
            tokio::select! {
                () = speech_left_queue(&mut events, &request_id) => {}
                () = run.cancelled() => {
                    if let Err(error) = handle.send(SpeakCommand::RemoveQueued(request_id)).await {
                        tracing::warn!(%error, "stopped run's speech could not be withdrawn");
                    }
                }
            }
        });
    }

    async fn dispatch(&self, cmd: SpeakCommand) -> Result<(), MessageRef> {
        self.handle
            .send(cmd)
            .await
            .map_err(|e| messages::queue_failure(&e))
    }
}

fn speech_left_queue_event(event: &SpeakEvent, id: &RequestId) -> bool {
    match event {
        SpeakEvent::Started { request_id, .. }
        | SpeakEvent::Finished { request_id }
        | SpeakEvent::Failed { request_id, .. }
        | SpeakEvent::Skipped { request_id, .. }
        | SpeakEvent::Removed { request_id }
        | SpeakEvent::Rejected { request_id, .. } => request_id == id,
        _ => false,
    }
}

async fn speech_left_queue(events: &mut SpeakEventStream, id: &RequestId) {
    loop {
        match events.recv().await {
            Ok(event) if speech_left_queue_event(&event, id) => return,
            Ok(_) => {}
            Err(SpeakError::ActorGone) => return,
            Err(SpeakError::LaggingReceiver) => {
                let bounded = tokio::time::timeout(
                    SPEAK_WAIT_HARD_CAP,
                    speech_left_queue_after_lag(events, id),
                );
                drop(bounded.await);
                return;
            }
        }
    }
}

async fn speech_left_queue_after_lag(events: &mut SpeakEventStream, id: &RequestId) {
    loop {
        match events.recv().await {
            Ok(event) if speech_left_queue_event(&event, id) => return,
            Err(SpeakError::ActorGone) => return,
            Ok(_) | Err(SpeakError::LaggingReceiver) => {}
        }
    }
}

async fn wait_for_terminal(
    events: &mut SpeakEventStream,
    request_id: &RequestId,
    cancel: CancelSignal,
) -> Result<(), MessageRef> {
    wait_marking_start(events, request_id, cancel, None).await
}

async fn wait_marking_start(
    events: &mut SpeakEventStream,
    request_id: &RequestId,
    cancel: CancelSignal,
    started: Option<&SpeechStartSignal>,
) -> Result<(), MessageRef> {
    let mut events_lost = false;
    let wait = async {
        loop {
            tokio::select! {
                () = cancel.cancelled() => {
                    return Err(messages::wait_cancelled());
                }
                event = events.recv() => {
                    match event {
                        Ok(SpeakEvent::Started { request_id: rid, voice_id, .. })
                            if &rid == request_id && voice_id.is_some() =>
                        {
                            if let Some(started) = started {
                                started.mark_started();
                            }
                        }
                        Ok(SpeakEvent::Finished { request_id: rid }) if &rid == request_id => {
                            return Ok(());
                        }
                        Ok(SpeakEvent::Failed { request_id: rid, message }) if &rid == request_id => {
                            return Err(message);
                        }
                        Ok(SpeakEvent::Skipped { request_id: rid, message }) if &rid == request_id => {
                            return Err(message);
                        }
                        Ok(SpeakEvent::Removed { request_id: rid }) if &rid == request_id => {
                            return Err(messages::removed_from_queue());
                        }
                        Ok(SpeakEvent::Rejected { request_id: rid, message, .. }) if &rid == request_id => {
                            return Err(message);
                        }
                        Ok(_) => continue,
                        Err(SpeakError::LaggingReceiver) => {
                            events_lost = true;
                            tracing::warn!(
                                request = %request_id.0,
                                "speak wait fell behind the queue's events; still waiting for this speech to end"
                            );
                        }
                        Err(SpeakError::ActorGone) => {
                            return Err(messages::event_stream_closed());
                        }
                    }
                }
            }
        }
    };
    match tokio::time::timeout(SPEAK_WAIT_HARD_CAP, wait).await {
        Ok(result) => result,
        Err(_) if events_lost => Err(messages::outcome_unknown()),
        Err(_) => Err(messages::wait_timed_out()),
    }
}

#[async_trait]
impl SpeakDispatcher for SpeakBridge {
    async fn speak(&self, request: SpeechRequest) -> Result<(), MessageRef> {
        let (engine, voice) = self.request_overrides(&request.voice)?;
        self.enqueue(
            request.text,
            engine,
            voice,
            request.is_reward,
            None,
            request.origin,
        )
        .await
        .map(|_| ())
    }

    async fn speak_queued_for_run(
        &self,
        request: SpeechRequest,
        run: CancelSignal,
    ) -> Result<(), MessageRef> {
        let (engine, voice) = self.request_overrides(&request.voice)?;
        let events = self.handle.subscribe();
        let request_id = self
            .enqueue(
                request.text,
                engine,
                voice,
                request.is_reward,
                None,
                request.origin,
            )
            .await?;
        self.withdraw_when_run_stops(events, request_id, run);
        Ok(())
    }

    async fn speak_and_wait(
        &self,
        request: SpeechRequest,
        cancel: CancelSignal,
    ) -> Result<(), MessageRef> {
        let (engine, voice) = self.request_overrides(&request.voice)?;
        let mut events = self.handle.subscribe();
        let request_id = self
            .enqueue(
                request.text,
                engine,
                voice,
                request.is_reward,
                None,
                request.origin,
            )
            .await?;
        let outcome = wait_for_terminal(&mut events, &request_id, cancel).await;
        self.withdraw_unfinished(SpeakCommand::RemoveQueued(request_id), outcome)
            .await
    }

    async fn available_voices(&self) -> Vec<VoiceDescriptor> {
        self.voice_descriptors()
    }
}

#[async_trait]
impl ShowSpeaker for SpeakBridge {
    async fn speak_for_show(
        &self,
        speech: ShowSpeech,
        cancel: CancelSignal,
        started: SpeechStartSignal,
    ) -> Result<(), MessageRef> {
        let target = PlaybackTarget {
            destination: RemoteDestinationId::new(speech.overlay),
            correlation: PlaybackCorrelation::new(speech.show),
        };
        let (engine, voice) = self.installed_voice_overrides(speech.voice.as_deref())?;
        let mut events = self.handle.subscribe();
        let request_id = self
            .enqueue(
                speech.text,
                engine,
                voice,
                false,
                Some(target),
                speech.origin,
            )
            .await?;
        let outcome = wait_marking_start(&mut events, &request_id, cancel, Some(&started)).await;
        self.withdraw_unfinished(SpeakCommand::Cancel(request_id), outcome)
            .await
    }

    fn check_voice(&self, encoded: &str) -> Result<(), MessageRef> {
        self.installed_voice_overrides(Some(encoded)).map(|_| ())
    }
}

#[async_trait]
impl SpeakQueueControl for SpeakBridge {
    async fn stop_current(&self) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::Skip).await
    }

    async fn pause(&self) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::Pause).await
    }

    async fn resume(&self) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::Resume).await
    }

    async fn skip_current(&self) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::Skip).await
    }

    async fn clear_keep_current(&self) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::ClearPending).await
    }
}

#[async_trait]
impl VoiceAliasWriter for SpeakBridge {
    async fn alias_set(
        &self,
        viewer_id: String,
        viewer_name: String,
        engine_id: String,
        voice_id: String,
    ) -> Result<(), MessageRef> {
        let alias = VoiceAlias {
            id: AliasId::generate(),
            alias_key: viewer_id,
            viewer_name,
            engine_id: EngineId(engine_id),
            voice_id: VoiceId(voice_id),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Active,
        };
        self.dispatch(SpeakCommand::SetAlias(alias)).await
    }

    async fn alias_switch(
        &self,
        viewer_id: String,
        engine_id: String,
        voice_id: String,
    ) -> Result<(), MessageRef> {
        self.dispatch(SpeakCommand::SwitchAlias {
            viewer_id,
            engine_id: EngineId(engine_id),
            voice_id: VoiceId(voice_id),
        })
        .await
    }
}

#[async_trait]
impl SpeakRequester for SpeakBridge {
    async fn speak(&self, text: String, voice: Option<String>) -> Result<(), ScriptError> {
        let (engine, voice) = self
            .installed_voice_overrides(voice.as_deref())
            .map_err(ScriptError::UnknownVoice)?;
        self.enqueue(text, engine, voice, false, None, SpeechOrigin::default())
            .await
            .map(|_| ())
            .map_err(ScriptError::SpeakQueueUnavailable)
    }

    async fn skip(&self) {
        if let Err(e) = self.handle.send(SpeakCommand::Skip).await {
            tracing::warn!(error = %e, "forge::tts::skip failed");
        }
    }

    async fn clear(&self) {
        if let Err(e) = self.handle.send(SpeakCommand::Clear).await {
            tracing::warn!(error = %e, "forge::tts::clear failed");
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use tokio::sync::broadcast;

    const CAPACITY: usize = 2;
    const OVERFLOW: usize = 5;

    fn unrelated() -> SpeakEvent {
        SpeakEvent::Progress {
            request_id: RequestId::new(),
            elapsed_secs: 1,
        }
    }

    fn lag(events: &broadcast::Sender<SpeakEvent>) {
        for _ in 0..OVERFLOW {
            events.send(unrelated()).unwrap();
        }
    }

    fn reason(result: Result<(), MessageRef>) -> String {
        match result {
            Err(message) => message.code().to_string(),
            Ok(()) => panic!("the wait resolved as a finished speech"),
        }
    }

    struct Harness {
        per_user_limit: usize,
        aliases: Vec<forge_speech_types::VoiceAlias>,
        pipeline: forge_tts_pipeline::PipelineConfig,
        bus: Arc<dyn forge_events::EventPublisher>,
        engines: forge_tts_core::TtsRegistry,
        sink: Arc<dyn forge_audio::AudioSink>,
    }

    impl Default for Harness {
        fn default() -> Self {
            Self {
                per_user_limit: forge_speak_queue::QueueConfig::default().per_user_limit,
                aliases: Vec::new(),
                pipeline: crate::test_support::neutral_pipeline_config(),
                bus: Arc::new(forge_events::test_support::NullPublisher),
                engines: forge_tts_core::TtsRegistry::new(),
                sink: Arc::new(forge_audio::NullSink),
            }
        }
    }

    impl Harness {
        fn spawn(self) -> (Arc<SpeakQueueHandle>, forge_speak_queue::SpeakEventStream) {
            let resolver = forge_speak_queue::VoiceAliasResolver::new(
                self.aliases,
                forge_speech_types::AssignmentStrategy::DeterministicByName,
                forge_speech_types::IgnoreProfile::default(),
                forge_speech_types::SynthesisDefaults::default(),
            );
            let deps = forge_speak_queue::QueueDeps {
                registry: self.engines,
                resolver,
                pipeline: forge_speak_queue::PipelineConfigHandle::new(self.pipeline),
                audio_sink: self.sink,
                event_bus: self.bus,
                disabled_engines: std::collections::HashSet::new(),
                engine_gains: std::collections::HashMap::new(),
            };
            let config = forge_speak_queue::QueueConfig {
                per_user_limit: self.per_user_limit,
                ..forge_speak_queue::QueueConfig::default()
            };
            let (handle, stream) = forge_speak_queue::spawn(config, deps);
            (Arc::new(handle), stream)
        }
    }

    fn voiceless_queue() -> (Arc<SpeakQueueHandle>, forge_speak_queue::SpeakEventStream) {
        Harness::default().spawn()
    }

    fn viewer(platform: &str, id: &str, name: &str) -> SpeakingViewer {
        SpeakingViewer {
            platform: platform.to_owned(),
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn from_viewer(viewer: SpeakingViewer) -> SpeechOrigin {
        SpeechOrigin {
            viewer: Some(viewer),
            caused_by: None,
            ..Default::default()
        }
    }

    async fn next_matching<T>(
        stream: &mut forge_speak_queue::SpeakEventStream,
        mut pick: impl FnMut(SpeakEvent) -> Option<T>,
    ) -> T {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Ok(event) = stream.recv().await
                    && let Some(found) = pick(event)
                {
                    return found;
                }
            }
        })
        .await
        .expect("the queue never emitted the expected event")
    }

    async fn admissions(
        stream: &mut forge_speak_queue::SpeakEventStream,
        count: usize,
    ) -> Vec<bool> {
        let mut admitted = Vec::new();
        while admitted.len() < count {
            admitted.push(
                next_matching(stream, |event| match event {
                    SpeakEvent::Enqueued { .. } => Some(true),
                    SpeakEvent::Rejected { .. } => Some(false),
                    _ => None,
                })
                .await,
            );
        }
        admitted
    }

    async fn skip_reason(
        bridge: &SpeakBridge,
        stream: &mut forge_speak_queue::SpeakEventStream,
        origin: SpeechOrigin,
    ) -> forge_types::MessageRef {
        SpeakDispatcher::speak(
            bridge,
            SpeechRequest::chosen_voice("hello chat".to_owned(), None, origin),
        )
        .await
        .unwrap();
        next_matching(stream, |event| match event {
            SpeakEvent::Skipped { message, .. } => Some(message),
            _ => None,
        })
        .await
    }

    struct CapturingEngine {
        id: EngineId,
        heard: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl forge_tts_core::TtsEngine for CapturingEngine {
        fn engine_id(&self) -> &EngineId {
            &self.id
        }

        async fn list_voices(
            &self,
        ) -> Result<Vec<forge_speech_types::TtsVoice>, forge_tts_core::TtsError> {
            Ok(vec![forge_speech_types::TtsVoice {
                id: VoiceId("cap-1".to_owned()),
                name: "cap-1".to_owned(),
                locale: "en-US".to_owned(),
                gender: forge_speech_types::VoiceGender::Neutral,
                engine_id: self.id.clone(),
                is_neural: false,
                sample_rate_hint: 22_050,
            }])
        }

        async fn synthesize(
            &self,
            request: forge_tts_core::SynthesisRequest,
        ) -> Result<forge_speech_types::PcmBuffer, forge_tts_core::TtsError> {
            self.heard.lock().unwrap().push(request.text);
            Ok(forge_speech_types::PcmBuffer::new(vec![0i16; 4], 22_050, 1))
        }
    }

    struct CapturingFactory(Arc<std::sync::Mutex<Vec<String>>>);

    impl forge_tts_core::TtsEngineFactory for CapturingFactory {
        fn engine_id(&self) -> EngineId {
            EngineId("cap".to_owned())
        }

        fn class(&self) -> forge_tts_core::EngineClass {
            forge_tts_core::EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn forge_tts_core::TtsEngine>, forge_tts_core::TtsError> {
            Ok(Box::new(CapturingEngine {
                id: EngineId("cap".to_owned()),
                heard: Arc::clone(&self.0),
            }))
        }
    }

    fn twitch_chat_with_emote(code: &str) -> forge_events::Event {
        forge_events::Event::new(
            forge_events::EventSource::Twitch,
            "twitch.channel.chat.message",
            serde_json::json!({
                forge_types::ChatPayload::KEY: {
                    "platform_msg_id": "m-1",
                    "author": "NovaFox",
                    "author_color": null,
                    "segments": [
                        { "type": "emote", "id": "425618", "name": code },
                        { "type": "text", "text": " that was funny" },
                    ],
                    "badges": [],
                    "is_event": false,
                    "event_detail": null,
                }
            }),
        )
    }

    struct RecordingPages {
        pushed: std::sync::Mutex<Vec<serde_json::Value>>,
        arrived: tokio::sync::Notify,
    }

    #[async_trait]
    impl forge_overlay_delivery::OverlayFrameSink for RecordingPages {
        async fn deliver_content(
            &self,
            _: &forge_storage::OverlayId,
            content: serde_json::Value,
            _: Option<u64>,
        ) -> forge_overlay_delivery::OverlayReceivers {
            self.pushed.lock().unwrap().push(content);
            self.arrived.notify_waiters();
            forge_overlay_delivery::OverlayReceivers {
                sources: 1,
                preview_tabs: 0,
            }
        }

        async fn deliver_reload(&self, _: &forge_storage::OverlayId) {}

        async fn revoke(&self, _: &forge_storage::OverlayId) {}
    }

    impl RecordingPages {
        fn reveal(&self) -> Option<serde_json::Value> {
            self.pushed
                .lock()
                .unwrap()
                .iter()
                .find(|frame| frame["command"].as_str() == Some("reveal"))
                .cloned()
        }
    }

    struct ListedVoicesEngine {
        id: EngineId,
    }

    const LISTED_VOICES: [(&str, &str); 2] = [("cap-a", "Alpha"), ("en/b", "Beta")];

    #[async_trait]
    impl forge_tts_core::TtsEngine for ListedVoicesEngine {
        fn engine_id(&self) -> &EngineId {
            &self.id
        }

        async fn list_voices(
            &self,
        ) -> Result<Vec<forge_speech_types::TtsVoice>, forge_tts_core::TtsError> {
            Ok(LISTED_VOICES
                .iter()
                .map(|(id, name)| forge_speech_types::TtsVoice {
                    id: VoiceId((*id).to_owned()),
                    name: (*name).to_owned(),
                    locale: "en-US".to_owned(),
                    gender: forge_speech_types::VoiceGender::Neutral,
                    engine_id: self.id.clone(),
                    is_neural: false,
                    sample_rate_hint: 22_050,
                })
                .collect())
        }

        async fn synthesize(
            &self,
            _: forge_tts_core::SynthesisRequest,
        ) -> Result<forge_speech_types::PcmBuffer, forge_tts_core::TtsError> {
            Ok(forge_speech_types::PcmBuffer::new(vec![0i16; 4], 22_050, 1))
        }
    }

    struct ListedVoicesFactory;

    impl forge_tts_core::TtsEngineFactory for ListedVoicesFactory {
        fn engine_id(&self) -> EngineId {
            EngineId("cap".to_owned())
        }

        fn class(&self) -> forge_tts_core::EngineClass {
            forge_tts_core::EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn forge_tts_core::TtsEngine>, forge_tts_core::TtsError> {
            Ok(Box::new(ListedVoicesEngine {
                id: EngineId("cap".to_owned()),
            }))
        }
    }

    async fn queue_with_listed_voices()
    -> (Arc<SpeakQueueHandle>, forge_speak_queue::SpeakEventStream) {
        queue_playing_on(Arc::new(forge_audio::NullSink)).await
    }

    async fn queue_playing_on(
        sink: Arc<dyn forge_audio::AudioSink>,
    ) -> (Arc<SpeakQueueHandle>, forge_speak_queue::SpeakEventStream) {
        let mut engines = forge_tts_core::TtsRegistry::new();
        engines.register(Arc::new(ListedVoicesFactory));
        let (handle, stream) = Harness {
            engines,
            sink,
            ..Harness::default()
        }
        .spawn();
        tokio::time::timeout(Duration::from_secs(30), async {
            while handle.available_voices().len() < LISTED_VOICES.len() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the engine's voices never reached the catalog");
        handle.send(SpeakCommand::Pause).await.unwrap();
        (handle, stream)
    }

    #[derive(Debug, Clone, Copy)]
    enum VoicedPath {
        Step,
        Reward,
        Script,
        Show,
    }

    async fn enqueued_preview(stream: &mut forge_speak_queue::SpeakEventStream) -> String {
        next_matching(stream, |event| match event {
            SpeakEvent::Enqueued { voice_preview, .. } => Some(voice_preview),
            _ => None,
        })
        .await
    }

    async fn enqueue_with_voice(
        bridge: &SpeakBridge,
        stream: &mut forge_speak_queue::SpeakEventStream,
        path: VoicedPath,
        voice: &str,
    ) -> String {
        let text = "hello chat".to_owned();
        let voice = Some(voice.to_owned());
        match path {
            VoicedPath::Step => {
                SpeakDispatcher::speak(
                    bridge,
                    SpeechRequest::chosen_voice(text, voice, SpeechOrigin::default()),
                )
                .await
                .unwrap();
                enqueued_preview(stream).await
            }
            VoicedPath::Reward => {
                SpeakDispatcher::speak(
                    bridge,
                    SpeechRequest::reward_sourced(text, voice, SpeechOrigin::default()),
                )
                .await
                .unwrap();
                enqueued_preview(stream).await
            }
            VoicedPath::Script => {
                SpeakRequester::speak(bridge, text, voice).await.unwrap();
                enqueued_preview(stream).await
            }
            VoicedPath::Show => {
                let cancel = CancelSignal::new();
                let speech = ShowSpeech {
                    text,
                    voice,
                    overlay: "stage-alert".to_owned(),
                    show: "01J9ZC4W6R7Q2N3M4K5P6S7T8V".to_owned(),
                    origin: SpeechOrigin::default(),
                };
                let (_, shown) = tokio::join!(
                    bridge.speak_for_show(speech, cancel.clone(), SpeechStartSignal::new()),
                    async {
                        let shown = enqueued_preview(stream).await;
                        cancel.cancel();
                        shown
                    }
                );
                shown
            }
        }
    }

    const LISTED_VOICE: &str = "cap/cap-a";
    const LISTED_ENGINE: &str = "cap";

    fn request_ended(request_id: RequestId) -> SpeakEvent {
        SpeakEvent::Finished { request_id }
    }

    fn message() -> forge_types::MessageRef {
        messages::wait_cancelled()
    }

    fn events_leaving_the_queue(id: &RequestId) -> Vec<SpeakEvent> {
        let request_id = id.clone();
        vec![
            SpeakEvent::Started {
                request_id: request_id.clone(),
                voice_id: None,
                engine_id: None,
                viewer_name: String::new(),
                text: String::new(),
                duration_secs: 0,
            },
            SpeakEvent::Finished {
                request_id: request_id.clone(),
            },
            SpeakEvent::Failed {
                request_id: request_id.clone(),
                message: message(),
            },
            SpeakEvent::Skipped {
                request_id: request_id.clone(),
                message: message(),
            },
            SpeakEvent::Removed {
                request_id: request_id.clone(),
            },
            SpeakEvent::Rejected {
                request_id,
                reason: forge_speak_queue::vocabulary::RejectReason::QueueFull,
                message: message(),
            },
        ]
    }

    async fn removal_of(
        stream: &mut forge_speak_queue::SpeakEventStream,
        id: &RequestId,
    ) -> RequestId {
        next_matching(stream, |event| match event {
            SpeakEvent::Removed { request_id } if &request_id == id => Some(request_id),
            _ => None,
        })
        .await
    }

    async fn enqueued_id(stream: &mut forge_speak_queue::SpeakEventStream) -> RequestId {
        next_matching(stream, |event| match event {
            SpeakEvent::Enqueued { request_id, .. } => Some(request_id),
            _ => None,
        })
        .await
    }

    async fn started(stream: &mut forge_speak_queue::SpeakEventStream, id: &RequestId) {
        next_matching(stream, |event| match event {
            SpeakEvent::Started { request_id, .. } if &request_id == id => Some(()),
            _ => None,
        })
        .await;
    }

    async fn ending_of(
        stream: &mut forge_speak_queue::SpeakEventStream,
        id: &RequestId,
    ) -> SpeakEvent {
        next_matching(stream, |event| {
            speech_left_queue_event(&event, id)
                .then_some(event)
                .filter(|event| !matches!(event, SpeakEvent::Started { .. }))
        })
        .await
    }

    #[derive(Debug, Clone, Copy)]
    enum Unwaited {
        Voice,
        Engine,
    }

    async fn queue_for_run(
        bridge: &SpeakBridge,
        path: Unwaited,
        run: CancelSignal,
    ) -> Result<(), MessageRef> {
        let (text, origin) = ("hi".to_owned(), SpeechOrigin::default());
        match path {
            Unwaited::Voice => {
                let voice = Some(LISTED_VOICE.to_owned());
                bridge
                    .speak_queued_for_run(SpeechRequest::chosen_voice(text, voice, origin), run)
                    .await
            }
            Unwaited::Engine => {
                let engine = LISTED_ENGINE.to_owned();
                bridge
                    .speak_queued_for_run(SpeechRequest::with_engine(text, engine, origin), run)
                    .await
            }
        }
    }

    struct HeldSink(tokio::sync::watch::Sender<bool>);

    impl HeldSink {
        fn new() -> Arc<Self> {
            Arc::new(Self(tokio::sync::watch::Sender::new(false)))
        }

        fn release(&self) {
            self.0.send_replace(true);
        }
    }

    #[async_trait]
    impl forge_audio::AudioSink for HeldSink {
        async fn start(
            &self,
            _: forge_speech_types::PcmBuffer,
        ) -> Result<forge_audio::ControlledPlayback, forge_audio::AudioError> {
            let mut released = self.0.subscribe();
            Ok(forge_audio::ControlledPlayback::new(
                forge_audio::PlaybackControl::new(),
                async move {
                    drop(released.wait_for(|released| *released).await);
                    Ok(())
                },
            ))
        }
    }

    struct HeldLegs(Arc<HeldSink>);

    impl forge_audio::TargetedSinkFactory for HeldLegs {
        fn sink_for(&self, _: &PlaybackTarget) -> Arc<dyn forge_audio::AudioSink> {
            self.0.clone()
        }
    }

    mod wait_for_terminal {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn resolves_after_lag_when_speech_finishes() {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            let request_id = RequestId::new();
            lag(&events);
            events
                .send(SpeakEvent::Finished {
                    request_id: request_id.clone(),
                })
                .unwrap();

            let result = wait_for_terminal(&mut rx, &request_id, CancelSignal::new()).await;

            assert!(
                result.is_ok(),
                "missing some unrelated queue events ended the wait: {result:?}"
            );
        }

        #[rstest::rstest]
        #[case::lagged_outcome_unknown(true, "speak.outcome_unknown")]
        #[case::quiet_timed_out(false, "speak.wait_timed_out")]
        #[tokio::test(start_paused = true)]
        async fn reports_reason_at_hard_cap(#[case] lagged: bool, #[case] expected: &str) {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            if lagged {
                lag(&events);
            }

            let reason =
                reason(wait_for_terminal(&mut rx, &RequestId::new(), CancelSignal::new()).await);

            assert_eq!(reason, expected);
            drop(events);
        }

        #[rstest::rstest]
        #[case::lagged(true)]
        #[case::quiet(false)]
        #[tokio::test(start_paused = true)]
        async fn waits_full_hard_cap(#[case] lagged: bool) {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            if lagged {
                lag(&events);
            }
            let started = tokio::time::Instant::now();

            let _outcome = wait_for_terminal(&mut rx, &RequestId::new(), CancelSignal::new()).await;

            assert!(started.elapsed() >= SPEAK_WAIT_HARD_CAP);
            drop(events);
        }

        #[rstest::rstest]
        #[case::fresh(false)]
        #[case::lagged(true)]
        #[tokio::test(start_paused = true)]
        async fn reports_stream_closed(#[case] lagged: bool) {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            if lagged {
                lag(&events);
            }
            drop(events);

            let reason =
                reason(wait_for_terminal(&mut rx, &RequestId::new(), CancelSignal::new()).await);

            assert_eq!(reason, "speak.event_stream_closed");
        }

        #[tokio::test(start_paused = true)]
        async fn cancel_ends_lagged_wait_immediately() {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            lag(&events);
            let cancel = CancelSignal::new();
            cancel.cancel();
            let started = tokio::time::Instant::now();

            let reason = reason(wait_for_terminal(&mut rx, &RequestId::new(), cancel).await);

            assert_eq!(reason, "speak.wait_cancelled");
            assert_eq!(started.elapsed(), Duration::ZERO);
        }

        #[tokio::test(start_paused = true)]
        async fn ends_immediately_when_speech_removed() {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            let request_id = RequestId::new();
            events
                .send(SpeakEvent::Removed {
                    request_id: request_id.clone(),
                })
                .unwrap();
            let started = tokio::time::Instant::now();

            let result = wait_for_terminal(&mut rx, &request_id, CancelSignal::new()).await;

            assert!(
                result.is_err() && started.elapsed().is_zero(),
                "a removed speech left its waiter with {result:?} after {:?}",
                started.elapsed()
            );
        }
    }

    mod queue_identity {
        use super::*;

        #[rstest::rstest]
        #[case::platform_qualified(
            Some(viewer("twitch", "141981764", "NovaFox")),
            ("twitch:141981764", "NovaFox")
        )]
        #[case::missing_platform(Some(viewer("", "141981764", "NovaFox")), ("141981764", "NovaFox"))]
        #[case::system_speaker(None, ("system", "Forge"))]
        fn derives_identity(
            #[case] origin_viewer: Option<SpeakingViewer>,
            #[case] expected: (&str, &str),
        ) {
            let (id, name) = queue_identity(origin_viewer);

            assert_eq!((id.as_str(), name.as_str()), expected);
        }
    }

    mod dispatch {
        use super::*;

        #[tokio::test]
        async fn queues_speech_caused_by_triggering_event() {
            let bus = forge_events::test_support::CapturingPublisher::shared();
            let (handle, mut stream) = Harness {
                bus: bus.clone(),
                ..Harness::default()
            }
            .spawn();
            handle.send(SpeakCommand::Pause).await.unwrap();
            let bridge = SpeakBridge::new(handle);
            let trigger = forge_types::EventId::new();

            SpeakDispatcher::speak(
                &bridge,
                SpeechRequest::chosen_voice(
                    "hello chat".to_owned(),
                    None,
                    SpeechOrigin {
                        viewer: Some(viewer("twitch", "141981764", "NovaFox")),
                        caused_by: Some(trigger),
                        ..Default::default()
                    },
                ),
            )
            .await
            .unwrap();
            admissions(&mut stream, 1).await;

            let enqueued: Vec<_> = bus
                .of_kind("speak.enqueued")
                .iter()
                .map(|event| event.caused_by)
                .collect();
            assert_eq!(enqueued, vec![Some(trigger)]);
        }

        #[tokio::test]
        async fn strips_learned_twitch_emote_from_reward() {
            use forge_registry::{RunContext, SubActionRunner};
            use forge_types::{ArgStack, SubActionConfig, Variant};

            let bus = forge_bus::EventBus::new(
                Arc::new(forge_bus::NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let lexicon = forge_audience_state::TwitchEmoteLexicon::default();
            forge_audience_state::spawn_twitch_emote_learning(
                &bus,
                lexicon.clone(),
                &forge_net::TaskOwner::new(),
            );
            bus.publish(twitch_chat_with_emote("LUL"));
            tokio::time::timeout(Duration::from_secs(30), async {
                while lexicon.codes_in("LUL").is_empty() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("the chat emote was never learned");

            let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
            let mut engines = forge_tts_core::TtsRegistry::new();
            engines.register(Arc::new(CapturingFactory(Arc::clone(&heard))));
            let (handle, mut stream) = Harness {
                pipeline: forge_tts_pipeline::PipelineConfig {
                    strip_reward_emotes: true,
                    ..crate::test_support::neutral_pipeline_config()
                },
                engines,
                ..Harness::default()
            }
            .spawn();
            let runner =
                forge_speech_dispatch::SpeakRunner::new(Arc::new(SpeakBridge::new(handle)))
                    .with_reward_emotes(lexicon);
            let stack = ArgStack::new()
                .set(
                    "user_id".to_owned(),
                    Variant::String("141981764".to_owned()),
                )
                .set(
                    "user_name".to_owned(),
                    Variant::String("NovaFox".to_owned()),
                )
                .set(
                    "user_platform".to_owned(),
                    Variant::String("twitch".to_owned()),
                )
                .set("reward.id".to_owned(), Variant::String("r-1".to_owned()));
            let mut config = SubActionConfig::new();
            config.insert("text".to_owned(), Variant::String("LUL hi".to_owned()));
            config.insert("wait_for_completion".to_owned(), Variant::Bool(false));
            let ctx = RunContext::leaf(
                &stack,
                0,
                forge_types::EventId::new(),
                &forge_events::test_support::NullPublisher,
            );

            runner.execute(&config, &ctx).await;
            next_matching(&mut stream, |event| match event {
                SpeakEvent::Started { .. } => Some(()),
                _ => None,
            })
            .await;

            assert_eq!(*heard.lock().unwrap(), vec!["hi".to_owned()]);
        }

        #[rstest::rstest]
        #[case::one_viewer_bursting(("twitch", "1"), vec![true, false])]
        #[case::same_id_two_platforms(("kick", "1"), vec![true, true])]
        #[tokio::test]
        async fn per_user_limit_keys_by_qualified_identity(
            #[case] second: (&str, &str),
            #[case] expected: Vec<bool>,
        ) {
            let (handle, mut stream) = Harness {
                per_user_limit: 1,
                ..Harness::default()
            }
            .spawn();
            handle.send(SpeakCommand::Pause).await.unwrap();
            let bridge = SpeakBridge::new(handle);
            let origins = [
                from_viewer(viewer("twitch", "1", "NovaFox")),
                from_viewer(viewer(second.0, second.1, "NovaFox")),
            ];

            for origin in origins {
                SpeakDispatcher::speak(
                    &bridge,
                    SpeechRequest::chosen_voice("hi".to_owned(), None, origin),
                )
                .await
                .unwrap();
            }

            assert_eq!(admissions(&mut stream, 2).await, expected);
        }

        #[tokio::test]
        async fn drops_bot_viewer_speech() {
            let mut pipeline = crate::test_support::neutral_pipeline_config();
            pipeline.skip_rules.from_bot_accounts = true;
            pipeline.skip_rules.bot_accounts = vec!["relaybot".to_owned()];
            let (handle, mut stream) = Harness {
                pipeline,
                ..Harness::default()
            }
            .spawn();
            let bridge = SpeakBridge::new(handle);

            let reason = skip_reason(
                &bridge,
                &mut stream,
                from_viewer(viewer("twitch", "5", "RelayBot")),
            )
            .await;

            assert_eq!(
                (
                    reason.code().to_string(),
                    reason
                        .args()
                        .map(|(name, value)| (name.to_owned(), value.clone()))
                        .collect::<Vec<_>>(),
                ),
                (
                    "speak.skipped_rule_matched".to_owned(),
                    vec![(
                        "rule".to_owned(),
                        forge_types::MessageArg::Verbatim(forge_types::VerbatimText::new(
                            "from_bot_account"
                        ))
                    )]
                ),
                "skipped for {reason:?}"
            );
        }

        #[tokio::test]
        async fn drops_blocked_viewer_speech() {
            for key in ["twitch:66", "grumpy"] {
                let (handle, mut stream) = Harness {
                    aliases: vec![forge_speech_types::VoiceAlias {
                        id: forge_speech_types::AliasId::generate(),
                        alias_key: key.to_owned(),
                        viewer_name: key.to_owned(),
                        engine_id: EngineId("piper".to_owned()),
                        voice_id: VoiceId("amy".to_owned()),
                        pitch_semitones: None,
                        rate_multiplier: None,
                        state: forge_speech_types::AliasState::Blocked,
                    }],
                    ..Harness::default()
                }
                .spawn();
                let bridge = SpeakBridge::new(handle);

                let reason = skip_reason(
                    &bridge,
                    &mut stream,
                    from_viewer(viewer("twitch", "66", "Grumpy")),
                )
                .await;

                assert_eq!(
                    reason.code().to_string(),
                    "speak.skipped_alias",
                    "block keyed {key:?}"
                );
            }
        }
    }

    mod show {
        use super::*;

        #[tokio::test]
        async fn speaks_with_donor_alias() {
            let (handle, mut stream) = Harness {
                aliases: vec![forge_speech_types::VoiceAlias {
                    id: forge_speech_types::AliasId::generate(),
                    alias_key: "aurora".to_owned(),
                    viewer_name: "Aurora".to_owned(),
                    engine_id: EngineId("piper".to_owned()),
                    voice_id: VoiceId("donor-voice".to_owned()),
                    pitch_semitones: None,
                    rate_multiplier: None,
                    state: forge_speech_types::AliasState::Active,
                }],
                ..Harness::default()
            }
            .spawn();
            handle.send(SpeakCommand::Pause).await.unwrap();
            let bridge = SpeakBridge::new(handle);
            let cancel = CancelSignal::new();
            let speech = ShowSpeech {
                text: "thanks for the five".to_owned(),
                voice: None,
                overlay: "stage-alert".to_owned(),
                show: "01J9ZC4W6R7Q2N3M4K5P6S7T8V".to_owned(),
                origin: from_viewer(viewer("youtube", "UC7x", "Aurora")),
            };

            let (_, preview) = tokio::join!(
                bridge.speak_for_show(speech, cancel.clone(), SpeechStartSignal::new()),
                async {
                    let preview = next_matching(&mut stream, |event| match event {
                        SpeakEvent::Enqueued { voice_preview, .. } => Some(voice_preview),
                        _ => None,
                    })
                    .await;
                    cancel.cancel();
                    preview
                }
            );

            assert!(
                preview.contains("donor-voice"),
                "the show speech was voiced as {preview:?}"
            );
        }

        #[tokio::test]
        async fn cancel_removes_queued_speech() {
            let (handle, mut stream) = voiceless_queue();
            handle.send(SpeakCommand::Pause).await.unwrap();
            let bridge = SpeakBridge::new(Arc::clone(&handle));
            let cancel = CancelSignal::new();
            let speech = ShowSpeech {
                text: "thanks for the five".to_owned(),
                voice: None,
                overlay: "stage-alert".to_owned(),
                show: "01J9ZC4W6R7Q2N3M4K5P6S7T8V".to_owned(),
                origin: SpeechOrigin::default(),
            };

            let (outcome, removed) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(
                    bridge.speak_for_show(speech, cancel.clone(), SpeechStartSignal::new()),
                    async {
                        let queued = loop {
                            if let Ok(SpeakEvent::Enqueued { request_id, .. }) = stream.recv().await
                            {
                                break request_id;
                            }
                        };
                        cancel.cancel();
                        loop {
                            if let Ok(SpeakEvent::Removed { request_id }) = stream.recv().await
                                && request_id == queued
                            {
                                return handle.queue_depth();
                            }
                        }
                    }
                )
            })
            .await
            .expect("the cancelled speech never left the queue");

            assert!(
                outcome.is_err() && removed == 0,
                "a show speech cut at the ceiling was still waiting in the queue ({removed} left, \
                 outcome {outcome:?})"
            );
        }

        #[tokio::test]
        async fn reveals_silently_when_speech_dropped() {
            use forge_overlay::kinds::alert::KIND_ID as ALERT;
            use forge_storage::{MockOverlayRepo, OverlayConfig, OverlayId, OverlayRepo};
            use forge_types::Variant;

            let (handle, _stream) = voiceless_queue();
            let (backend, _writes) = crate::test_support::test_backend();
            let mut repo = MockOverlayRepo::new();
            repo.expect_get()
                .returning(|id| Ok(Some(crate::test_support::overlay_named(id.as_str(), ALERT))));
            let mut kinds = forge_overlay::OverlayKindRegistry::new();
            forge_overlay::register_builtin_kinds(&mut kinds).unwrap();
            let pages = Arc::new(RecordingPages {
                pushed: std::sync::Mutex::new(Vec::new()),
                arrived: tokio::sync::Notify::new(),
            });
            let overlays = forge_overlay_delivery::OverlayServiceHandle::new(
                forge_overlay_delivery::OverlayServiceParts {
                    default_root: std::path::PathBuf::new(),
                    date_names: forge_bus::DateNamesHandle::default(),
                    tasks: forge_net::TaskOwner::new(),
                    repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
                    settings: backend.settings_repo(),
                    kinds: Arc::new(kinds),
                    bus: forge_bus::EventBus::new(
                        Arc::new(forge_bus::NullEventLogRepo),
                        forge_bus::EventBusConfig::default(),
                    ),
                    frames: Arc::clone(&pages) as Arc<dyn forge_overlay_delivery::OverlayFrameSink>,
                    media: None,
                    speaker: Some(Arc::new(SpeakBridge::new(handle))),
                    latest: None,
                },
            );
            let content = OverlayConfig::from([
                (
                    "headline".to_owned(),
                    Variant::String("new donation".to_owned()),
                ),
                (
                    forge_overlay::config::SPEECH.to_owned(),
                    Variant::String("thanks for the five".to_owned()),
                ),
            ]);

            overlays
                .send_to(
                    &OverlayId::new("stage-alert"),
                    &content,
                    &forge_types::ArgStack::new(),
                    forge_overlay_delivery::OverlaySendOptions::default(),
                )
                .await
                .unwrap();
            let revealed = tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    let arrived = pages.arrived.notified();
                    if let Some(frame) = pages.reveal() {
                        return frame;
                    }
                    arrived.await;
                }
            })
            .await;

            assert!(
                revealed.is_ok(),
                "speech the queue took and then dropped (no voice, a TTS filter) was treated as \
                 started, so the page is never told to show the alert: {:?}",
                pages.pushed.lock().unwrap()
            );
        }

        #[tokio::test]
        async fn cancel_skips_playing_speech() {
            let (handle, mut stream) = queue_with_listed_voices().await;
            handle.install_targeted_legs(Arc::new(HeldLegs(HeldSink::new())));
            let bridge = SpeakBridge::new(Arc::clone(&handle));
            let cancel = CancelSignal::new();
            let speech = ShowSpeech {
                text: "thanks for the five".to_owned(),
                voice: Some(LISTED_VOICE.to_owned()),
                overlay: "stage-alert".to_owned(),
                show: "01J9ZC4W6R7Q2N3M4K5P6S7T8V".to_owned(),
                origin: SpeechOrigin::default(),
            };

            let (outcome, id) = tokio::join!(
                bridge.speak_for_show(speech, cancel.clone(), SpeechStartSignal::new()),
                async {
                    let id = enqueued_id(&mut stream).await;
                    handle.send(SpeakCommand::Resume).await.unwrap();
                    started(&mut stream, &id).await;
                    cancel.cancel();
                    id
                }
            );

            assert_eq!(reason(outcome), "speak.wait_cancelled");
            let ending = ending_of(&mut stream, &id).await;
            assert!(matches!(ending, SpeakEvent::Skipped { .. }), "{ending:?}");
        }
    }

    mod voice_choice {
        use super::*;

        #[rstest::rstest]
        #[case::step_plain_id(VoicedPath::Step, LISTED_VOICES[0])]
        #[case::step_slashed_id(VoicedPath::Step, LISTED_VOICES[1])]
        #[case::reward_plain_id(VoicedPath::Reward, LISTED_VOICES[0])]
        #[case::reward_slashed_id(VoicedPath::Reward, LISTED_VOICES[1])]
        #[case::script_plain_id(VoicedPath::Script, LISTED_VOICES[0])]
        #[case::script_slashed_id(VoicedPath::Script, LISTED_VOICES[1])]
        #[case::show_plain_id(VoicedPath::Show, LISTED_VOICES[0])]
        #[case::show_slashed_id(VoicedPath::Show, LISTED_VOICES[1])]
        #[tokio::test]
        async fn engine_voice_overrides_resolution(
            #[case] path: VoicedPath,
            #[case] voice: (&str, &str),
        ) {
            let (voice_id, name) = voice;
            let (handle, mut stream) = queue_with_listed_voices().await;
            let bridge = SpeakBridge::new(handle);

            let preview =
                enqueue_with_voice(&bridge, &mut stream, path, &format!("cap/{voice_id}")).await;

            assert!(preview.ends_with(name), "{preview:?}");
        }

        #[tokio::test]
        async fn step_refuses_uninstalled_voice() {
            let (handle, _stream) = queue_with_listed_voices().await;
            let bridge = SpeakBridge::new(Arc::clone(&handle));

            let step = SpeakDispatcher::speak(
                &bridge,
                SpeechRequest::chosen_voice(
                    "hi".to_owned(),
                    Some("cap/ghost".to_owned()),
                    SpeechOrigin::default(),
                ),
            )
            .await;

            assert!(step.is_err());
            assert_eq!(handle.queue_depth(), 0);
        }

        #[tokio::test]
        async fn script_refuses_bare_voice_id() {
            let (handle, _stream) = queue_with_listed_voices().await;
            let bridge = SpeakBridge::new(Arc::clone(&handle));

            let script =
                SpeakRequester::speak(&bridge, "hi".to_owned(), Some("cap-a".to_owned())).await;

            assert!(
                matches!(
                    &script,
                    Err(ScriptError::UnknownVoice(reason))
                        if reason.code().name() == "voice_not_engine_voice"
                ),
                "{script:?}"
            );
            assert_eq!(handle.queue_depth(), 0);
        }

        #[tokio::test]
        async fn check_voice_accepts_listed_engine_voice() {
            let (handle, _stream) = queue_with_listed_voices().await;
            let bridge = SpeakBridge::new(handle);

            assert_eq!(bridge.check_voice("cap/cap-a"), Ok(()));
        }
    }

    mod speech_left_queue_event {
        use super::*;

        #[rstest::rstest]
        #[case::started(0)]
        #[case::finished(1)]
        #[case::failed(2)]
        #[case::skipped(3)]
        #[case::removed(4)]
        #[case::rejected(5)]
        fn matches_own_terminal_event(#[case] index: usize) {
            let id = RequestId::new();
            let event = events_leaving_the_queue(&id).swap_remove(index);

            assert!(speech_left_queue_event(&event, &id), "{event:?}");
        }

        #[rstest::rstest]
        #[case::started(0)]
        #[case::finished(1)]
        #[case::failed(2)]
        #[case::skipped(3)]
        #[case::removed(4)]
        #[case::rejected(5)]
        fn ignores_other_speech(#[case] index: usize) {
            let event = events_leaving_the_queue(&RequestId::new()).swap_remove(index);

            assert!(
                !speech_left_queue_event(&event, &RequestId::new()),
                "{event:?}"
            );
        }

        #[test]
        fn ignores_progress() {
            let id = RequestId::new();

            assert!(!speech_left_queue_event(
                &SpeakEvent::Progress {
                    request_id: id.clone(),
                    elapsed_secs: 1,
                },
                &id
            ));
        }
    }

    mod speech_left_queue {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn ignores_end_of_other_speech() {
            let (events, rx) = broadcast::channel(CAPACITY + 1);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            events.send(unrelated()).unwrap();
            events.send(request_ended(RequestId::new())).unwrap();

            let unfinished = tokio::time::timeout(
                SPEAK_WAIT_HARD_CAP * 2,
                speech_left_queue(&mut rx, &RequestId::new()),
            )
            .await;

            assert!(unfinished.is_err());
        }

        #[tokio::test(start_paused = true)]
        async fn ends_at_own_terminal_event() {
            let (events, rx) = broadcast::channel(CAPACITY + 1);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            let id = RequestId::new();
            events.send(unrelated()).unwrap();
            events.send(request_ended(id.clone())).unwrap();

            let watch = tokio::time::timeout(Duration::ZERO, speech_left_queue(&mut rx, &id)).await;

            assert!(watch.is_ok());
        }

        #[tokio::test(start_paused = true)]
        async fn ends_when_stream_closes() {
            let (events, rx) = broadcast::channel::<SpeakEvent>(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            drop(events);

            tokio::time::timeout(
                Duration::ZERO,
                speech_left_queue(&mut rx, &RequestId::new()),
            )
            .await
            .expect("a closed stream can never report the speech");
        }

        #[tokio::test(start_paused = true)]
        async fn gives_up_at_hard_cap_after_lag() {
            let (events, rx) = broadcast::channel(CAPACITY);
            let mut rx = SpeakEventStream::from_broadcast(rx);
            lag(&events);
            let started = tokio::time::Instant::now();

            speech_left_queue(&mut rx, &RequestId::new()).await;

            assert_eq!(started.elapsed(), SPEAK_WAIT_HARD_CAP);
        }
    }

    mod withdrawal {
        use super::*;

        #[tokio::test]
        async fn task_ends_when_speech_leaves_queue() {
            let (handle, _stream) = voiceless_queue();
            let bridge = SpeakBridge::new(handle);
            let (events, rx) = broadcast::channel(CAPACITY);
            let id = RequestId::new();
            let tasks = tokio::runtime::Handle::current().metrics();
            let before = tasks.num_alive_tasks();

            bridge.withdraw_when_run_stops(
                SpeakEventStream::from_broadcast(rx),
                id.clone(),
                CancelSignal::new(),
            );
            events.send(request_ended(id)).unwrap();

            tokio::time::timeout(Duration::from_secs(30), async {
                while tasks.num_alive_tasks() > before {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("the withdrawal task outlived its speech");
        }

        #[tokio::test]
        async fn removes_speech_after_lag_when_run_stops() {
            let (handle, mut stream) = voiceless_queue();
            handle.send(SpeakCommand::Pause).await.unwrap();
            let bridge = SpeakBridge::new(Arc::clone(&handle));
            let id = bridge
                .enqueue(
                    "hi".to_owned(),
                    None,
                    None,
                    false,
                    None,
                    SpeechOrigin::default(),
                )
                .await
                .unwrap();
            admissions(&mut stream, 1).await;
            let (events, rx) = broadcast::channel(CAPACITY);
            lag(&events);
            let run = CancelSignal::new();

            bridge.withdraw_when_run_stops(
                SpeakEventStream::from_broadcast(rx),
                id.clone(),
                run.clone(),
            );
            run.cancel();

            assert_eq!(removal_of(&mut stream, &id).await, id);
        }
    }

    mod run_stop {
        use super::*;

        #[rstest::rstest]
        #[case::voice(Unwaited::Voice)]
        #[case::engine(Unwaited::Engine)]
        #[tokio::test]
        async fn removes_unwaited_queued_speech(#[case] path: Unwaited) {
            {
                let (handle, mut stream) = queue_with_listed_voices().await;
                let bridge = SpeakBridge::new(Arc::clone(&handle));
                let run = CancelSignal::new();

                queue_for_run(&bridge, path, run.clone()).await.unwrap();
                let id = enqueued_id(&mut stream).await;
                run.cancel();
                removal_of(&mut stream, &id).await;

                assert_eq!(handle.queue_depth(), 0, "{path:?}");
            }
        }

        #[rstest::rstest]
        #[case::voice(Unwaited::Voice)]
        #[case::engine(Unwaited::Engine)]
        #[tokio::test]
        async fn unstopped_run_plays_unwaited_speech(#[case] path: Unwaited) {
            {
                let (handle, mut stream) = queue_with_listed_voices().await;
                let bridge = SpeakBridge::new(Arc::clone(&handle));

                queue_for_run(&bridge, path, CancelSignal::new())
                    .await
                    .unwrap();
                let id = enqueued_id(&mut stream).await;
                handle.send(SpeakCommand::Resume).await.unwrap();

                let ending = ending_of(&mut stream, &id).await;
                assert!(
                    matches!(ending, SpeakEvent::Finished { .. }),
                    "{path:?}: {ending:?}"
                );
            }
        }

        #[rstest::rstest]
        #[case::voice(false)]
        #[case::engine(true)]
        #[tokio::test]
        async fn cancels_wait_removing_queued_speech(#[case] engine: bool) {
            {
                let (handle, mut stream) = queue_with_listed_voices().await;
                let bridge = SpeakBridge::new(Arc::clone(&handle));
                let run = CancelSignal::new();
                let (text, origin) = ("hi".to_owned(), SpeechOrigin::default());

                let (outcome, _) = tokio::join!(
                    async {
                        if engine {
                            bridge
                                .speak_and_wait(
                                    SpeechRequest::with_engine(
                                        text,
                                        LISTED_ENGINE.to_owned(),
                                        origin,
                                    ),
                                    run.clone(),
                                )
                                .await
                        } else {
                            bridge
                                .speak_and_wait(
                                    SpeechRequest::chosen_voice(
                                        text,
                                        Some(LISTED_VOICE.to_owned()),
                                        origin,
                                    ),
                                    run.clone(),
                                )
                                .await
                        }
                    },
                    async {
                        let id = enqueued_id(&mut stream).await;
                        run.cancel();
                        removal_of(&mut stream, &id).await;
                    }
                );

                assert_eq!(reason(outcome), "speak.wait_cancelled", "engine={engine}");
                assert_eq!(handle.queue_depth(), 0, "engine={engine}");
            }
        }

        #[tokio::test]
        async fn lets_playing_unwaited_speech_finish() {
            let sink = HeldSink::new();
            let (handle, mut stream) = queue_playing_on(sink.clone()).await;
            let bridge = SpeakBridge::new(Arc::clone(&handle));
            let run = CancelSignal::new();

            queue_for_run(&bridge, Unwaited::Voice, run.clone())
                .await
                .unwrap();
            let id = enqueued_id(&mut stream).await;
            handle.send(SpeakCommand::Resume).await.unwrap();
            started(&mut stream, &id).await;
            run.cancel();
            sink.release();

            let ending = ending_of(&mut stream, &id).await;
            assert!(matches!(ending, SpeakEvent::Finished { .. }), "{ending:?}");
        }

        #[tokio::test]
        async fn ends_wait_letting_playing_speech_finish() {
            let sink = HeldSink::new();
            let (handle, mut stream) = queue_playing_on(sink.clone()).await;
            let bridge = SpeakBridge::new(Arc::clone(&handle));
            let run = CancelSignal::new();

            let (outcome, ending) = tokio::join!(
                bridge.speak_and_wait(
                    SpeechRequest::chosen_voice(
                        "hi".to_owned(),
                        Some(LISTED_VOICE.to_owned()),
                        SpeechOrigin::default(),
                    ),
                    run.clone(),
                ),
                async {
                    let id = enqueued_id(&mut stream).await;
                    handle.send(SpeakCommand::Resume).await.unwrap();
                    started(&mut stream, &id).await;
                    run.cancel();
                    id
                }
            );
            assert_eq!(reason(outcome), "speak.wait_cancelled");
            sink.release();

            let ending = ending_of(&mut stream, &ending).await;
            assert!(matches!(ending, SpeakEvent::Finished { .. }), "{ending:?}");
        }
    }
}
