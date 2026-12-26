use std::sync::Arc;

use forge_audio::AudioSink;
use forge_overlay_delivery::OverlayServiceHandle;
use forge_server::ServerHandle;
use forge_soundboard::{
    ClipLibrary, NullAudioEventSink, SoundboardPlayer, SoundboardSettingsHandle,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{DataProvider, MockMediaRepo, MockSoundboardClipsRepo};

use crate::audio_routing::{AudioRouter, AudioRouterParts, RoutedSink};

pub fn audio_router_playing_on(
    backend: Arc<dyn DataProvider>,
    server: Option<ServerHandle>,
    overlays: OverlayServiceHandle,
    local: Arc<dyn AudioSink>,
) -> AudioRouter {
    let player = SoundboardPlayer::with_settings(
        Arc::new(forge_audio::CpalSinkFactory),
        Arc::new(NullAudioEventSink),
        Arc::new(ClipLibrary::new(
            Arc::new(MockSoundboardClipsRepo::new()),
            Arc::new(MockMediaRepo::new()),
            Arc::new(forge_events::test_support::NullPublisher),
        )),
        SoundboardSettingsHandle::new(Default::default()),
        Arc::new(MemorySettings::new()),
    );
    AudioRouter::new(AudioRouterParts {
        backend,
        server,
        overlays,
        speech_sink: Arc::new(RoutedSink::new(Arc::clone(&local))),
        speech_output: local,
        soundboard_player: Arc::new(player),
        speak: None,
    })
}
