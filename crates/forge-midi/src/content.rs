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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{input_port, output_port};

    #[test]
    fn set_ports_replaces_every_port_list_and_the_subscribed_set_together() {
        let snap_arc = make_content_state();
        let mut snap = snap_arc.lock().unwrap();
        snap.set_ports(
            vec![input_port("Piano")],
            vec![output_port("Synth")],
            HashSet::from(["Piano".to_owned()]),
        );
        snap.set_ports(vec![input_port("Pads")], Vec::new(), HashSet::new());

        assert_eq!(
            snap.input_ports
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["Pads"]
        );
        assert!(snap.output_ports.is_empty());
        assert!(snap.subscribed_inputs.is_empty());
    }

    #[test]
    fn record_midi_event_increments_counters() {
        let snap_arc = make_content_state();
        let mut snap = snap_arc.lock().unwrap();
        record_midi_event(&mut snap, "Piano");
        record_midi_event(&mut snap, "Piano");
        assert_eq!(*snap.events_per_input.get("Piano").unwrap(), 2);
        assert_eq!(snap.total_events, 2);
    }
}
