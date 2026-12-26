use forge_types::RecoverRwLock;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use forge_audio::{AudioError, AudioSink, ControlledPlayback};
use forge_speech_types::PcmBuffer;

pub struct RoutedSink {
    current: RwLock<Arc<dyn AudioSink>>,
}

impl RoutedSink {
    pub fn new(initial: Arc<dyn AudioSink>) -> Self {
        Self {
            current: RwLock::new(initial),
        }
    }

    pub(crate) fn install(&self, sink: Arc<dyn AudioSink>) {
        *self.current.write_recover() = sink;
    }

    fn current(&self) -> Arc<dyn AudioSink> {
        Arc::clone(&self.current.read_recover())
    }
}

#[async_trait]
impl AudioSink for RoutedSink {
    async fn start(&self, buffer: PcmBuffer) -> Result<ControlledPlayback, AudioError> {
        self.current().start(buffer).await
    }
}
