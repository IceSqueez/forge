use std::sync::{Arc, Mutex};

use forge_platform_core::{BuiltinContent, CollectionRevisions, DetailSection};

use crate::client::MidiClient;
use crate::events::MidiPortInfo;

#[derive(Default)]
pub(crate) struct MidiContentSnapshot {
    pub(crate) input_ports: Vec<MidiPortInfo>,
    pub(crate) output_ports: Vec<MidiPortInfo>,
}

pub(crate) fn make_content_state() -> Arc<Mutex<MidiContentSnapshot>> {
    Arc::new(Mutex::new(MidiContentSnapshot::default()))
}

impl BuiltinContent for MidiClient {
    fn sections(&self) -> Vec<DetailSection> {
        Vec::new()
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        None
    }
}

impl MidiContentSnapshot {
    pub(crate) fn set_ports(&mut self, inputs: Vec<MidiPortInfo>, outputs: Vec<MidiPortInfo>) {
        self.input_ports = inputs;
        self.output_ports = outputs;
    }
}
