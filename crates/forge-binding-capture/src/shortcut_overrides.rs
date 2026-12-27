use std::collections::HashMap;
use std::sync::Arc;

use forge_storage::SettingDisclosure::Kind;
use forge_storage::SettingPortability::Portable;
use forge_storage::{
    Setting, SettingCodec, SettingEncoding, SettingsRepo, StorageError, read_setting, write_setting,
};
use gpui::{App, Keystroke};
use serde::{Deserialize, Serialize};

use forge_ui_base::RepoFailure;
use forge_ui_base::{
    SHORTCUTS, ShortcutEntry, canonical_chord, chord_is_bindable, effective_chord,
    platform_default_aliases, platform_default_chord, reapply_key_bindings, shortcut_entry,
};

pub enum ChordVerdict {
    Unusable,
    NeedsModifier,
    Taken {
        owner_id: &'static str,
        chord: String,
    },
    Free(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OverrideEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chord: Option<String>,
    enabled: bool,
}

impl Default for OverrideEntry {
    fn default() -> Self {
        Self {
            chord: None,
            enabled: true,
        }
    }
}

impl OverrideEntry {
    fn is_default(&self) -> bool {
        self.chord.is_none() && self.enabled
    }
}

fn known_entries(entries: HashMap<String, OverrideEntry>) -> HashMap<String, OverrideEntry> {
    entries
        .into_iter()
        .filter(|(id, _)| SHORTCUTS.iter().any(|entry| entry.id == id))
        .collect()
}

#[derive(Default)]
pub struct StoredShortcuts {
    entries: HashMap<String, OverrideEntry>,
    unreadable: bool,
}

#[derive(Debug)]
pub struct ShortcutsCodec;

impl SettingCodec for ShortcutsCodec {
    type Value = StoredShortcuts;
    const ENCODING: SettingEncoding = SettingEncoding::Json;

    fn default_value(&self) -> StoredShortcuts {
        StoredShortcuts::default()
    }

    fn decode(&self, raw: &str) -> Option<StoredShortcuts> {
        Some(
            match serde_json::from_str::<HashMap<String, OverrideEntry>>(raw) {
                Ok(stored) => StoredShortcuts {
                    entries: known_entries(stored),
                    unreadable: false,
                },
                Err(_) => StoredShortcuts {
                    entries: HashMap::new(),
                    unreadable: true,
                },
            },
        )
    }

    fn encode(&self, value: &StoredShortcuts) -> Option<String> {
        serde_json::to_string(&value.entries).ok()
    }
}

pub const KEYBOARD_SHORTCUTS: Setting<ShortcutsCodec> =
    Setting::new("app.keyboard_shortcuts", ShortcutsCodec, Portable, Kind);

pub async fn load_overrides(
    repo: Arc<dyn SettingsRepo>,
) -> Result<ShortcutOverrides, StorageError> {
    let stored = read_setting(repo.as_ref(), &KEYBOARD_SHORTCUTS).await?;
    if stored.unreadable {
        return Err(StorageError::UndecodableSetting {
            key: KEYBOARD_SHORTCUTS.name().to_owned(),
        });
    }
    Ok(ShortcutOverrides {
        map: stored.entries,
    })
}

#[derive(Default)]
pub struct ShortcutOverrides {
    map: HashMap<String, OverrideEntry>,
}

impl ShortcutOverrides {
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn chord_of(&self, entry: &'static ShortcutEntry) -> Option<&str> {
        match self
            .map
            .get(entry.id)
            .and_then(|stored| stored.chord.as_deref())
        {
            Some(chord) if chord_is_bindable(chord) => Some(chord),
            Some(_) => None,
            None => Some(entry.default_chord),
        }
    }

    pub fn resolved_chord_of(&self, entry: &'static ShortcutEntry) -> Option<String> {
        if self.is_overridden(entry.id) {
            self.chord_of(entry).map(str::to_owned)
        } else {
            Some(platform_default_chord(entry))
        }
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.map.get(id).is_none_or(|stored| stored.enabled)
    }

    pub fn is_overridden(&self, id: &str) -> bool {
        self.map
            .get(id)
            .is_some_and(|stored| stored.chord.is_some())
    }

    fn keymap_overrides(&self) -> HashMap<String, String> {
        SHORTCUTS
            .iter()
            .filter_map(|entry| {
                if !self.is_enabled(entry.id) {
                    return Some((entry.id.to_owned(), String::new()));
                }
                let chord = self.map.get(entry.id)?.chord.clone()?;
                Some((entry.id.to_owned(), chord))
            })
            .collect()
    }

    pub fn bound_count(&self) -> usize {
        let keymap = self.keymap_overrides();
        SHORTCUTS
            .iter()
            .filter(|entry| effective_chord(&keymap, entry).is_some())
            .count()
    }

    fn claims(&self, entry: &'static ShortcutEntry, chord: &str) -> bool {
        self.resolved_chord_of(entry).as_deref() == Some(chord)
            || (!self.is_overridden(entry.id)
                && platform_default_aliases(entry).any(|alias| alias == chord))
    }

    fn owner_of(&self, chord: &str, exclude: &str) -> Option<&'static str> {
        SHORTCUTS
            .iter()
            .find(|entry| entry.id != exclude && self.claims(entry, chord))
            .map(|entry| entry.id)
    }

    pub fn verdict(&self, keystroke: &Keystroke, target_id: &str) -> ChordVerdict {
        let Some(chord) = canonical_chord(keystroke) else {
            return ChordVerdict::Unusable;
        };
        if !chord_is_bindable(&chord) {
            return ChordVerdict::NeedsModifier;
        }
        match self.owner_of(&chord, target_id) {
            Some(owner_id) => ChordVerdict::Taken { owner_id, chord },
            None => ChordVerdict::Free(chord),
        }
    }

    fn entry_mut(&mut self, id: &str) -> &mut OverrideEntry {
        self.map.entry(id.to_owned()).or_default()
    }

    fn prune(&mut self, id: &str) {
        if self.map.get(id).is_some_and(OverrideEntry::is_default) {
            self.map.remove(id);
        }
    }

    pub fn bind(&mut self, id: &str, chord: String) {
        let default = shortcut_entry(id).map(platform_default_chord);
        self.entry_mut(id).chord = if default.as_deref() == Some(chord.as_str()) {
            None
        } else {
            Some(chord)
        };
        self.prune(id);
    }

    pub fn unbind(&mut self, id: &str) {
        self.entry_mut(id).chord = Some(String::new());
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        self.entry_mut(id).enabled = enabled;
        self.prune(id);
    }

    pub fn reset(&mut self, id: &str) {
        self.entry_mut(id).chord = None;
        self.prune(id);
    }

    pub fn reset_all(&mut self) {
        self.map.clear();
    }

    pub fn apply(&self, cx: &mut App) {
        reapply_key_bindings(cx, &self.keymap_overrides());
    }

    pub fn snapshot(&self) -> HashMap<String, OverrideEntry> {
        self.map.clone()
    }
}

pub async fn save_overrides(
    repo: Arc<dyn SettingsRepo>,
    map: HashMap<String, OverrideEntry>,
) -> Result<(), RepoFailure> {
    let stored = StoredShortcuts {
        entries: map,
        unreadable: false,
    };
    write_setting(repo.as_ref(), &KEYBOARD_SHORTCUTS, &stored)
        .await
        .map_err(RepoFailure::from)
}

#[cfg(test)]
mod tests {
    use gpui::Modifiers;
    use rstest::rstest;

    use super::*;
    use crate::test_support::stored_shortcut_overrides;
    use forge_storage::RowClasses;
    use forge_storage::test_support::MemorySettings;

    const HOME: &str = "nav.home";
    const HOME_DEFAULT: &str = if cfg!(target_os = "macos") {
        "cmd-1"
    } else {
        "ctrl-1"
    };
    const CHAT: &str = "nav.chat";
    const CHAT_DEFAULT: &str = if cfg!(target_os = "macos") {
        "cmd-2"
    } else {
        "ctrl-2"
    };

    fn entry(id: &str) -> &'static ShortcutEntry {
        forge_ui_base::shortcut_entry(id).expect("roster entry")
    }

    fn chord(overrides: &ShortcutOverrides, id: &str) -> Option<String> {
        overrides.resolved_chord_of(entry(id))
    }

    fn keystroke(modifiers: Modifiers, key: &str) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.to_owned(),
            key_char: None,
        }
    }

    fn ctrl(key: &str) -> Keystroke {
        keystroke(
            Modifiers {
                control: true,
                ..Default::default()
            },
            key,
        )
    }

    fn primary(key: &str) -> Keystroke {
        let on_mac = cfg!(target_os = "macos");
        Keystroke {
            modifiers: Modifiers {
                control: !on_mac,
                platform: on_mac,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: None,
        }
    }

    fn round_trip(overrides: &ShortcutOverrides) -> ShortcutOverrides {
        let stored = serde_json::to_string(&overrides.snapshot()).unwrap();
        stored_shortcut_overrides(Some(&stored)).unwrap()
    }

    fn with_unknown_id() -> ShortcutOverrides {
        let mut overrides = ShortcutOverrides::default();
        overrides.set_enabled("nav.gone", false);
        overrides.bind("nav.gone", "ctrl-9".to_owned());
        overrides
    }

    fn rebound_disabled_home() -> ShortcutOverrides {
        let mut overrides = ShortcutOverrides::default();
        overrides.bind(HOME, "ctrl-9".to_owned());
        overrides.set_enabled(HOME, false);
        overrides
    }

    mod defaults {
        use super::*;

        #[test]
        fn fresh_map_reports_roster_defaults() {
            let overrides = ShortcutOverrides::default();

            assert_eq!(chord(&overrides, HOME).as_deref(), Some(HOME_DEFAULT));
            assert_eq!(overrides.bound_count(), SHORTCUTS.len());
            assert!(!overrides.is_overridden(HOME));
        }
    }

    mod bind {
        use super::*;

        #[test]
        fn to_default_clears_override() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());
            assert!(overrides.is_overridden(HOME));

            overrides.bind(HOME, HOME_DEFAULT.to_owned());

            assert!(!overrides.is_overridden(HOME));
            assert_eq!(chord(&overrides, HOME).as_deref(), Some(HOME_DEFAULT));
        }

        #[test]
        fn stores_other_chord_literally() {
            let mut overrides = ShortcutOverrides::default();
            let other_modifier = if cfg!(target_os = "macos") {
                "ctrl-1"
            } else {
                "cmd-1"
            };

            overrides.bind(HOME, other_modifier.to_owned());

            assert_eq!(chord(&overrides, HOME).as_deref(), Some(other_modifier));
        }
    }

    mod unbind {
        use super::*;

        #[test]
        fn leaves_shortcut_without_chord() {
            let mut overrides = ShortcutOverrides::default();

            overrides.unbind(HOME);

            assert_eq!(chord(&overrides, HOME), None);
            assert!(overrides.is_overridden(HOME));
        }
    }

    mod reset {
        use super::*;

        #[test]
        fn restores_default_chord_after_unbind() {
            let mut overrides = ShortcutOverrides::default();
            overrides.unbind(HOME);

            overrides.reset(HOME);

            assert_eq!(chord(&overrides, HOME).as_deref(), Some(HOME_DEFAULT));
            assert!(!overrides.is_overridden(HOME));
        }

        #[test]
        fn restores_default_chord_of_disabled_shortcut() {
            let mut overrides = rebound_disabled_home();

            overrides.reset(HOME);

            assert_eq!(chord(&overrides, HOME).as_deref(), Some(HOME_DEFAULT));
        }

        #[test]
        fn keeps_disabled_shortcut_disabled() {
            let mut overrides = rebound_disabled_home();

            overrides.reset(HOME);

            assert!(!overrides.is_enabled(HOME));
            assert!(!overrides.is_empty());
        }

        #[test]
        fn all_drops_every_override() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());
            overrides.unbind(CHAT);

            overrides.reset_all();

            assert_eq!(chord(&overrides, HOME).as_deref(), Some(HOME_DEFAULT));
            assert_eq!(chord(&overrides, CHAT).as_deref(), Some(CHAT_DEFAULT));
            assert!(overrides.snapshot().is_empty());
        }
    }

    mod owner_of {
        use super::*;

        #[rstest]
        #[case::default_holder(CHAT_DEFAULT, HOME, Some(CHAT))]
        #[case::excluded_self(CHAT_DEFAULT, CHAT, None)]
        #[case::free_chord("ctrl-9", HOME, None)]
        fn finds_default_holder(
            #[case] chord: &str,
            #[case] excluding: &str,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(
                ShortcutOverrides::default().owner_of(chord, excluding),
                expected
            );
        }

        fn zoom_in_alias() -> String {
            platform_default_aliases(entry("app.zoom_in"))
                .next()
                .expect("zoom in ships an alias")
        }

        #[test]
        fn reports_alias_of_untouched_shortcut() {
            assert_eq!(
                ShortcutOverrides::default().owner_of(&zoom_in_alias(), "app.zoom_out"),
                Some("app.zoom_in")
            );
        }

        #[test]
        fn frees_alias_of_rebound_shortcut() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind("app.zoom_in", "ctrl-9".to_owned());

            assert_eq!(overrides.owner_of(&zoom_in_alias(), "app.zoom_out"), None);
        }

        #[test]
        fn skips_alias_of_excluded_shortcut() {
            assert_eq!(
                ShortcutOverrides::default().owner_of(&zoom_in_alias(), "app.zoom_in"),
                None
            );
        }

        #[test]
        fn follows_chord_moved_to_other_shortcut() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(CHAT, "ctrl-9".to_owned());

            assert_eq!(overrides.owner_of("ctrl-9", HOME), Some(CHAT));
        }

        #[test]
        fn frees_vacated_default() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(CHAT, "ctrl-9".to_owned());

            assert_eq!(overrides.owner_of(CHAT_DEFAULT, HOME), None);
        }

        #[test]
        fn keeps_chord_of_disabled_shortcut_taken() {
            let mut overrides = ShortcutOverrides::default();
            overrides.set_enabled(CHAT, false);

            assert_eq!(overrides.owner_of(CHAT_DEFAULT, HOME), Some(CHAT));
        }
    }

    mod verdict {
        use super::*;

        #[rstest]
        #[case::empty_key(ctrl(""))]
        #[case::modifier_only(ctrl("ctrl"))]
        #[case::nothing(keystroke(Modifiers::default(), ""))]
        fn rejects_keystroke_without_chord(#[case] pressed: Keystroke) {
            assert!(matches!(
                ShortcutOverrides::default().verdict(&pressed, HOME),
                ChordVerdict::Unusable
            ));
        }

        #[test]
        fn needs_modifier_for_weak_chord() {
            let shift = Modifiers {
                shift: true,
                ..Default::default()
            };

            assert!(matches!(
                ShortcutOverrides::default().verdict(&keystroke(shift, "r"), HOME),
                ChordVerdict::NeedsModifier
            ));
        }

        #[test]
        fn names_shortcut_holding_chord() {
            let verdict = ShortcutOverrides::default().verdict(&primary("2"), HOME);

            assert!(
                matches!(&verdict, ChordVerdict::Taken { owner_id, chord } if *owner_id == CHAT && chord == CHAT_DEFAULT)
            );
        }

        #[test]
        fn lets_owner_recapture_own_chord() {
            assert!(matches!(
                ShortcutOverrides::default().verdict(&primary("2"), CHAT),
                ChordVerdict::Free(c) if c == CHAT_DEFAULT
            ));
        }
    }

    mod stored_form {
        use super::*;

        #[test]
        fn snapshot_round_trips() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());
            overrides.unbind(CHAT);
            let resolved = |overrides: &ShortcutOverrides| -> Vec<Option<String>> {
                SHORTCUTS
                    .iter()
                    .map(|entry| overrides.resolved_chord_of(entry))
                    .collect()
            };

            assert_eq!(resolved(&round_trip(&overrides)), resolved(&overrides));
        }

        #[rstest]
        #[case::stored(
            Some(r#"{"nav.home":{"chord":"ctrl-9","enabled":false},"nav.chat":{"chord":"","enabled":true}}"#),
            Some("ctrl-9"),
            false,
            None
        )]
        #[case::nothing_stored(None, Some(HOME_DEFAULT), true, Some(CHAT_DEFAULT))]
        fn decodes(
            #[case] raw: Option<&str>,
            #[case] home_chord: Option<&str>,
            #[case] home_enabled: bool,
            #[case] chat_chord: Option<&str>,
        ) {
            let overrides = stored_shortcut_overrides(raw).unwrap();

            assert_eq!(
                (
                    chord(&overrides, HOME).as_deref(),
                    overrides.is_enabled(HOME),
                    chord(&overrides, CHAT).as_deref(),
                    overrides.is_enabled(CHAT),
                ),
                (home_chord, home_enabled, chat_chord, true)
            );
        }

        #[test]
        fn drops_ids_roster_no_longer_defines() {
            let raw = r#"{"nav.home":{"chord":"ctrl-9","enabled":true},"nav.gone":{"chord":"ctrl-8","enabled":true}}"#;

            let overrides = stored_shortcut_overrides(Some(raw)).unwrap();

            assert_eq!(
                (
                    chord(&overrides, HOME).as_deref(),
                    overrides.map.contains_key("nav.gone"),
                ),
                (Some("ctrl-9"), false)
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::not_json("not json")]
        #[case::array("[]")]
        #[case::number_entry(r#"{"nav.home":7}"#)]
        #[case::number_chord(r#"{"nav.home":{"chord":7}}"#)]
        #[case::bare_chord_string(r#"{"nav.home":"ctrl-9"}"#)]
        #[case::missing_enabled(r#"{"nav.home":{"chord":"ctrl-9"}}"#)]
        fn rejects_undecodable_value_naming_key(#[case] raw: &str) {
            assert!(matches!(
                stored_shortcut_overrides(Some(raw)),
                Err(StorageError::UndecodableSetting { key }) if key == KEYBOARD_SHORTCUTS.name()
            ));
        }

        #[test]
        fn keeps_rebound_disabled_shortcut_chord() {
            let restored = round_trip(&rebound_disabled_home());

            assert_eq!(chord(&restored, HOME).as_deref(), Some("ctrl-9"));
            assert!(!restored.is_enabled(HOME));
        }

        #[test]
        fn keeps_default_chord_of_disabled_shortcut() {
            let mut overrides = ShortcutOverrides::default();
            overrides.set_enabled(CHAT, false);

            let restored = round_trip(&overrides);

            assert_eq!(chord(&restored, CHAT).as_deref(), Some(CHAT_DEFAULT));
            assert!(!restored.is_enabled(CHAT));
        }
    }

    mod codec {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::not_json("not json")]
        #[case::array("[]")]
        #[case::number_entry(r#"{"nav.home":7}"#)]
        fn flags_corrupt_value_unreadable(#[case] raw: &str) {
            let decoded = ShortcutsCodec
                .decode(raw)
                .expect("a rejected value would read as an empty map");

            assert!(decoded.unreadable && decoded.entries.is_empty());
        }

        #[test]
        fn reads_stored_map_as_readable() {
            let decoded = ShortcutsCodec
                .decode(r#"{"nav.home":{"chord":"ctrl-9","enabled":true}}"#)
                .expect("a well-formed map decodes");

            assert!(!decoded.unreadable && decoded.entries.contains_key(HOME));
        }
    }

    mod load_overrides {
        use super::*;

        #[test]
        fn passes_store_failure_through() {
            let (backend, _writes) = forge_host::test_support::test_backend();
            backend.fault_reads(
                KEYBOARD_SHORTCUTS.name(),
                forge_host::test_support::ReadFault::Fails,
            );

            let loaded = forge_host::test_support::runtime()
                .block_on(load_overrides(backend.settings_repo()));

            assert!(matches!(loaded, Err(StorageError::Connection { .. })));
        }

        #[test]
        fn rejects_corrupt_value() {
            let memory = Arc::new(MemorySettings::new());
            memory.seed_raw(&KEYBOARD_SHORTCUTS, "not json");

            let loaded =
                forge_host::test_support::runtime().block_on(load_overrides(memory.clone()));

            assert!(matches!(
                loaded,
                Err(StorageError::UndecodableSetting { .. })
            ));
        }

        #[test]
        fn leaves_corrupt_row_untouched() {
            let memory = Arc::new(MemorySettings::new());
            memory.seed_raw(&KEYBOARD_SHORTCUTS, "not json");

            let loaded =
                forge_host::test_support::runtime().block_on(load_overrides(memory.clone()));
            assert!(loaded.is_err());

            assert_eq!(
                (
                    memory.write_log(),
                    memory.row(KEYBOARD_SHORTCUTS.name()).map(|row| row.value)
                ),
                (Vec::new(), Some("not json".to_owned()))
            );
        }
    }

    mod save_overrides {
        use super::*;

        #[test]
        fn stamps_declared_row_classes() {
            let memory = Arc::new(MemorySettings::new());
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());

            forge_host::test_support::runtime()
                .block_on(save_overrides(memory.clone(), overrides.map))
                .unwrap();

            assert_eq!(
                memory.row(KEYBOARD_SHORTCUTS.name()).map(|row| row.classes),
                Some(RowClasses {
                    portability: Portable,
                    disclosure: Kind,
                })
            );
        }
    }

    mod set_enabled {
        use super::*;

        #[test]
        fn stores_disabled_default() {
            let mut overrides = ShortcutOverrides::default();

            overrides.set_enabled(HOME, false);

            assert!(!overrides.is_empty());
        }

        #[test]
        fn prunes_reenabled_default() {
            let mut overrides = ShortcutOverrides::default();
            overrides.set_enabled(HOME, false);

            overrides.set_enabled(HOME, true);

            assert!(overrides.is_empty());
        }

        #[test]
        fn disabled_reaches_keymap_as_empty_chord() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());

            overrides.set_enabled(HOME, false);

            assert_eq!(
                overrides.keymap_overrides().get(HOME).map(String::as_str),
                Some("")
            );
        }

        #[test]
        fn disabled_row_keeps_chord() {
            let mut overrides = ShortcutOverrides::default();
            overrides.bind(HOME, "ctrl-9".to_owned());

            overrides.set_enabled(HOME, false);

            assert_eq!(chord(&overrides, HOME).as_deref(), Some("ctrl-9"));
        }

        #[test]
        fn reenabled_reaches_keymap_with_chord() {
            let mut overrides = rebound_disabled_home();

            overrides.set_enabled(HOME, true);

            assert_eq!(
                overrides.keymap_overrides().get(HOME).map(String::as_str),
                Some("ctrl-9")
            );
        }
    }

    mod bound_count {
        use super::*;

        fn unbound_home(overrides: &mut ShortcutOverrides) {
            overrides.unbind(HOME);
        }

        fn unbound_home_disabled_chat(overrides: &mut ShortcutOverrides) {
            overrides.unbind(HOME);
            overrides.set_enabled(CHAT, false);
        }

        fn unbound_home_reenabled_chat(overrides: &mut ShortcutOverrides) {
            unbound_home_disabled_chat(overrides);
            overrides.set_enabled(CHAT, true);
        }

        #[rstest]
        #[case::unbound(unbound_home as fn(&mut ShortcutOverrides), 1)]
        #[case::unbound_disabled(unbound_home_disabled_chat as fn(&mut ShortcutOverrides), 2)]
        #[case::unbound_reenabled(unbound_home_reenabled_chat as fn(&mut ShortcutOverrides), 1)]
        fn counts_only_enabled_shortcuts_with_chord(
            #[case] edit: fn(&mut ShortcutOverrides),
            #[case] missing: usize,
        ) {
            let mut overrides = ShortcutOverrides::default();

            edit(&mut overrides);

            assert_eq!(overrides.bound_count(), SHORTCUTS.len() - missing);
        }
    }

    mod unknown_id {
        use super::*;

        #[test]
        fn leaves_roster_shortcuts_untouched() {
            let overrides = with_unknown_id();

            assert!(overrides.is_enabled(HOME));
            assert_eq!(overrides.bound_count(), SHORTCUTS.len());
        }

        #[test]
        fn never_reaches_keymap() {
            assert!(with_unknown_id().keymap_overrides().is_empty());
        }

        #[test]
        fn does_not_survive_reload() {
            assert!(round_trip(&with_unknown_id()).is_empty());
        }
    }
}
