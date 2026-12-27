use forge_types::LiveSlot;
use std::sync::Arc;

use async_trait::async_trait;

use crate::client::ObsClient;
use crate::error::ObsError;
use crate::sink::{InputSettings, ObsSink, RecordStatus, SceneList, StreamStatus};
use crate::stream_output::{
    ObsStatsWatch, StreamOutputActive, StreamOutputTarget, new_stream_output_target, subscribe,
    subscribe_stats,
};

pub struct SwitchableObsSink {
    live: LiveSlot<ObsClient>,
    stream_output: StreamOutputTarget,
}

impl SwitchableObsSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn install(&self, client: Arc<ObsClient>) {
        if let Some(previous) = self.live.current() {
            previous.stream_output.detach();
        }
        client
            .stream_output
            .route_to(Arc::clone(&self.stream_output));
        self.live.install(client);
    }

    pub fn stream_output(&self) -> StreamOutputActive {
        subscribe(&self.stream_output)
    }

    pub fn stream_stats(&self) -> ObsStatsWatch {
        subscribe_stats(&self.stream_output)
    }

    fn get(&self) -> Result<Arc<ObsClient>, ObsError> {
        self.live.current().ok_or(ObsError::NotConnected)
    }
}

impl Default for SwitchableObsSink {
    fn default() -> Self {
        Self {
            live: LiveSlot::new(),
            stream_output: new_stream_output_target(),
        }
    }
}

#[async_trait]
impl ObsSink for SwitchableObsSink {
    async fn set_scene(&self, scene: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_scene(scene).await
    }

    async fn set_source_visible(
        &self,
        scene: &str,
        source: &str,
        visible: bool,
    ) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_source_visible(scene, source, visible).await
    }

    async fn set_source_locked(
        &self,
        scene: &str,
        source: &str,
        locked: bool,
    ) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_source_locked(scene, source, locked).await
    }

    async fn set_input_mute(&self, input: &str, mute: bool) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_input_mute(input, mute).await
    }

    async fn start_record(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.start_record().await
    }

    async fn stop_record(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.stop_record().await
    }

    async fn start_stream(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.start_stream().await
    }

    async fn stop_stream(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.stop_stream().await
    }

    async fn set_preview_scene(&self, scene: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_preview_scene(scene).await
    }

    async fn set_current_scene_transition(&self, name: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_current_scene_transition(name).await
    }

    async fn set_input_volume_db(&self, input: &str, db: f64) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_input_volume_db(input, db).await
    }

    async fn set_input_settings(
        &self,
        input: &str,
        settings: &serde_json::Map<String, serde_json::Value>,
        overlay: bool,
    ) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_input_settings(input, settings, overlay).await
    }

    async fn pause_record(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.pause_record().await
    }

    async fn resume_record(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.resume_record().await
    }

    async fn toggle_record_pause(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.toggle_record_pause().await
    }

    async fn send_stream_caption(&self, text: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.send_stream_caption(text).await
    }

    async fn start_replay_buffer(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.start_replay_buffer().await
    }

    async fn stop_replay_buffer(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.stop_replay_buffer().await
    }

    async fn save_replay_buffer(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.save_replay_buffer().await
    }

    async fn set_studio_mode(&self, enabled: bool) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_studio_mode(enabled).await
    }

    async fn trigger_studio_transition(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.trigger_studio_transition().await
    }

    async fn get_scene_list(&self) -> Result<SceneList, ObsError> {
        let client = self.get()?;
        client.get_scene_list().await
    }

    async fn get_input_list(&self) -> Result<Vec<String>, ObsError> {
        let client = self.get()?;
        client.get_input_list().await
    }

    async fn get_record_status(&self) -> Result<RecordStatus, ObsError> {
        let client = self.get()?;
        client.get_record_status().await
    }

    async fn get_stream_status(&self) -> Result<StreamStatus, ObsError> {
        let client = self.get()?;
        client.get_stream_status().await
    }

    async fn get_input_settings(&self, input: &str) -> Result<InputSettings, ObsError> {
        let client = self.get()?;
        client.get_input_settings(input).await
    }

    async fn get_current_scene(&self) -> Result<String, ObsError> {
        let client = self.get()?;
        client.get_current_scene().await
    }

    async fn set_source_filter_enabled(
        &self,
        source: &str,
        filter: &str,
        enabled: bool,
    ) -> Result<(), ObsError> {
        let client = self.get()?;
        client
            .set_source_filter_enabled(source, filter, enabled)
            .await
    }

    async fn refresh_browser_source(&self, input: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.refresh_browser_source(input).await
    }

    async fn restart_media_input(&self, input: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.restart_media_input(input).await
    }

    async fn start_virtual_cam(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.start_virtual_cam().await
    }

    async fn stop_virtual_cam(&self) -> Result<(), ObsError> {
        let client = self.get()?;
        client.stop_virtual_cam().await
    }

    async fn save_source_screenshot(
        &self,
        source: &str,
        file_path: &str,
        format: &str,
    ) -> Result<(), ObsError> {
        let client = self.get()?;
        client
            .save_source_screenshot(source, file_path, format)
            .await
    }

    async fn set_record_directory(&self, path: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_record_directory(path).await
    }

    async fn set_current_profile(&self, name: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_current_profile(name).await
    }

    async fn set_current_scene_collection(&self, name: &str) -> Result<(), ObsError> {
        let client = self.get()?;
        client.set_current_scene_collection(name).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    enum Command {
        SetScene,
        SetSourceVisible,
        SetSourceLocked,
        SetInputMute,
        StartRecord,
        StopRecord,
        StartStream,
        StopStream,
    }

    async fn send(sink: &SwitchableObsSink, command: Command) -> Result<(), ObsError> {
        match command {
            Command::SetScene => sink.set_scene("scene").await,
            Command::SetSourceVisible => sink.set_source_visible("scene", "src", true).await,
            Command::SetSourceLocked => sink.set_source_locked("scene", "src", true).await,
            Command::SetInputMute => sink.set_input_mute("mic", true).await,
            Command::StartRecord => sink.start_record().await,
            Command::StopRecord => sink.stop_record().await,
            Command::StartStream => sink.start_stream().await,
            Command::StopStream => sink.stop_stream().await,
        }
    }

    #[rstest]
    #[case::set_scene(Command::SetScene)]
    #[case::set_source_visible(Command::SetSourceVisible)]
    #[case::set_source_locked(Command::SetSourceLocked)]
    #[case::set_input_mute(Command::SetInputMute)]
    #[case::start_record(Command::StartRecord)]
    #[case::stop_record(Command::StopRecord)]
    #[case::start_stream(Command::StartStream)]
    #[case::stop_stream(Command::StopStream)]
    #[tokio::test]
    async fn empty_sink_returns_not_connected(#[case] command: Command) {
        let result = send(&SwitchableObsSink::new(), command).await;

        assert!(matches!(result, Err(ObsError::NotConnected)), "{result:?}");
    }
}
