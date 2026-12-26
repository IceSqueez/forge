mod app_shortcut_modal;
mod hotkey_action_modal;
mod hotkey_failure;
mod hotkeys_screen;
mod locale_fragment;
mod midi_mapping_modal;
mod midi_screen;
mod midi_signal;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod triggers_screen;

pub use hotkeys_screen::HotkeysScreenView;
pub use locale_fragment::locale_fragment;
pub use midi_screen::{MIDI_KNOWN_DEVICES, MidiScreenView};
pub use triggers_screen::TriggersRegistryView;
