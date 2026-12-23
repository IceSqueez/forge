pub(crate) mod backend;
mod client;
mod config;
pub(crate) mod content;
pub(crate) mod control;
pub(crate) mod decode;
#[cfg(test)]
#[path = "../../forge-platform-core/test_support/emitted_codes.rs"]
mod emitted_codes;
mod error;
mod events;
pub use events::{MidiPortInfo, PortDirection};
pub(crate) mod health;
mod integration;
pub(crate) mod monitor;
mod quick_actions;
mod runners;
mod sink;
mod status;
pub(crate) mod supervisor;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod triggers;
pub mod vocabulary;

pub use backend::{InputHandle, MidiBackend, MidirBackend};
pub use client::MidiClient;
pub use config::MidiConfig;
pub use error::MidiError;
pub use events::MidiMonitorEvent;
pub use events::MidiOutMessage;
pub use integration::MIDI_INTEGRATION;
pub use runners::register_midi_sub_actions;
pub use sink::{MidiSink, SwitchableMidiSink};
pub use triggers::register_midi_triggers;
pub use vocabulary::MidiSignalKind;
