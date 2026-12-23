use std::collections::HashMap;
use std::sync::Arc;

use forge_storage::SettingDisclosure::Kind;
use forge_storage::SettingPortability::Portable;
use forge_storage::{
    Setting, SettingCodec, SettingEncoding, SettingsRepo, StorageError, read_setting, write_setting,
};
use gpui::{App, Keystroke};
use serde::{Deserialize, Serialize};

use crate::shared::repo_failure::RepoFailure;
use crate::ui_base::actions::{
    SHORTCUTS, ShortcutEntry, canonical_chord, chord_is_bindable, effective_chord,
    platform_default_aliases, platform_default_chord, reapply_key_bindings, shortcut_entry,
};

pub(crate) enum ChordVerdict {
    Unusable,
    NeedsModifier,
    Taken {
        owner_id: &'static str,
        chord: String,
    },
    Free(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct OverrideEntry {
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
pub(crate) struct StoredShortcuts {
    entries: HashMap<String, OverrideEntry>,
    unreadable: bool,
}

#[derive(Debug)]
pub(crate) struct ShortcutsCodec;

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

pub(crate) const KEYBOARD_SHORTCUTS: Setting<ShortcutsCodec> =
    Setting::new("app.keyboard_shortcuts", ShortcutsCodec, Portable, Kind);

pub(crate) async fn load_overrides(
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
pub(crate) struct ShortcutOverrides {
    map: HashMap<String, OverrideEntry>,
}

impl ShortcutOverrides {
    pub(crate) fn is_empty(&self) -> bool {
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

    pub(crate) fn resolved_chord_of(&self, entry: &'static ShortcutEntry) -> Option<String> {
        if self.is_overridden(entry.id) {
            self.chord_of(entry).map(str::to_owned)
        } else {
            Some(platform_default_chord(entry))
        }
    }

    pub(crate) fn is_enabled(&self, id: &str) -> bool {
        self.map.get(id).is_none_or(|stored| stored.enabled)
    }

    pub(crate) fn is_overridden(&self, id: &str) -> bool {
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

    pub(crate) fn bound_count(&self) -> usize {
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

    pub(crate) fn verdict(&self, keystroke: &Keystroke, target_id: &str) -> ChordVerdict {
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

    pub(crate) fn bind(&mut self, id: &str, chord: String) {
        let default = shortcut_entry(id).map(platform_default_chord);
        self.entry_mut(id).chord = if default.as_deref() == Some(chord.as_str()) {
            None
        } else {
            Some(chord)
        };
        self.prune(id);
    }

    pub(crate) fn unbind(&mut self, id: &str) {
        self.entry_mut(id).chord = Some(String::new());
    }

    pub(crate) fn set_enabled(&mut self, id: &str, enabled: bool) {
        self.entry_mut(id).enabled = enabled;
        self.prune(id);
    }

    pub(crate) fn reset(&mut self, id: &str) {
        self.entry_mut(id).chord = None;
        self.prune(id);
    }

    pub(crate) fn reset_all(&mut self) {
        self.map.clear();
    }

    pub(crate) fn apply(&self, cx: &mut App) {
        reapply_key_bindings(cx, &self.keymap_overrides());
    }

    pub(crate) fn snapshot(&self) -> HashMap<String, OverrideEntry> {
        self.map.clone()
    }
}

pub(crate) async fn save_overrides(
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
