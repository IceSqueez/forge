mod chord_capture;
mod combo_capture;
mod combo_conflict;
mod hotkey_bindings;
mod keycaps;
mod locale_fragment;
mod shortcut_overrides;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use chord_capture::{ChordCapture, chord_capture_field};
pub use combo_capture::{CapturedKey, ComboCapture, captured_key, warn_if_typing_key};
pub use combo_conflict::{
    Claimant, ClipKey, ComboHolder, ComboHolders, ConflictChoices, clip_keys, combo_holder,
    conflict_prompt, holder_of_combo, release_holder,
};
pub use keycaps::{keycaps, section_caption};
pub use locale_fragment::locale_fragment;
pub use shortcut_overrides::{
    ChordVerdict, KEYBOARD_SHORTCUTS, OverrideEntry, ShortcutOverrides, ShortcutsCodec,
    StoredShortcuts, load_overrides, save_overrides,
};
