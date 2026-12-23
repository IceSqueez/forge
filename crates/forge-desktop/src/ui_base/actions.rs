use std::collections::HashMap;
use std::rc::Rc;

use forge_components::{FocusNextField, FocusPreviousField};
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, actions};

pub(crate) const SHELL_CONTEXT: &str = "ForgeShell";
pub(crate) const LIST_CONTEXT: &str = "ForgeList";
pub(crate) const STEP_DRAG_CONTEXT: &str = "ForgeStepDrag";
const NEXT_FIELD_CHORD: &str = "tab";
const PREVIOUS_FIELD_CHORD: &str = "shift-tab";
const QUIT_CHORD: &str = "cmd-q";
const MINUS_KEY: &str = "-";
const PRIMARY_MODIFIER: &str = "ctrl-";
const SECONDARY_MODIFIER: &str = "secondary-";

actions!(
    forge_shell,
    [GoHome, GoChat, GoActions, GoTriggers, GoTwitch, GoSettings]
);

actions!(
    forge_commands,
    [
        SaveFocused,
        NewAction,
        ToggleLiveChat,
        ToggleEventFeed,
        RunFocused,
        ZoomIn,
        ZoomOut,
        ResetZoom
    ]
);

actions!(
    forge_list,
    [
        ListSelectPrev,
        ListSelectNext,
        ListActivate,
        ListOpenMenu,
        ListCancel
    ]
);

actions!(forge_step_drag, [StepDragCancel]);

actions!(forge_app, [Quit]);

actions!(forge_focus, [FocusContent]);

fn bind_list_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", ListSelectPrev, Some(LIST_CONTEXT)),
        KeyBinding::new("down", ListSelectNext, Some(LIST_CONTEXT)),
        KeyBinding::new("enter", ListActivate, Some(LIST_CONTEXT)),
        KeyBinding::new("shift-f10", ListOpenMenu, Some(LIST_CONTEXT)),
        KeyBinding::new("menu", ListOpenMenu, Some(LIST_CONTEXT)),
        KeyBinding::new("escape", ListCancel, Some(LIST_CONTEXT)),
        KeyBinding::new("escape", StepDragCancel, Some(STEP_DRAG_CONTEXT)),
    ]);
}

pub(crate) struct ShortcutEntry {
    pub(crate) id: &'static str,
    pub(crate) default_chord: &'static str,
    pub(crate) label_key: &'static str,
    default_aliases: &'static [&'static str],
}

pub(crate) const SHORTCUTS: &[ShortcutEntry] = &[
    ShortcutEntry {
        id: "nav.home",
        default_chord: "ctrl-1",
        label_key: "settings_shortcuts_action_nav_home",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "nav.chat",
        default_chord: "ctrl-2",
        label_key: "settings_shortcuts_action_nav_live_chat",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "nav.actions",
        default_chord: "ctrl-3",
        label_key: "settings_shortcuts_action_nav_actions",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "nav.triggers",
        default_chord: "ctrl-4",
        label_key: "settings_shortcuts_action_nav_triggers",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "nav.twitch",
        default_chord: "ctrl-5",
        label_key: "settings_shortcuts_action_nav_twitch",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "nav.settings",
        default_chord: "ctrl-6",
        label_key: "settings_shortcuts_action_nav_settings",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.save",
        default_chord: "ctrl-s",
        label_key: "settings_shortcuts_action_save",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.new_action",
        default_chord: "ctrl-n",
        label_key: "settings_shortcuts_action_new_action",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.toggle_live_chat",
        default_chord: "ctrl-shift-c",
        label_key: "settings_shortcuts_action_toggle_live_chat",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.toggle_event_feed",
        default_chord: "ctrl-shift-e",
        label_key: "settings_shortcuts_action_toggle_event_feed",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.run",
        default_chord: "f5",
        label_key: "settings_shortcuts_action_run_script",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.zoom_in",
        default_chord: "ctrl-=",
        label_key: "settings_shortcuts_action_zoom_in",
        default_aliases: &["ctrl-+"],
    },
    ShortcutEntry {
        id: "app.zoom_out",
        default_chord: "ctrl--",
        label_key: "settings_shortcuts_action_zoom_out",
        default_aliases: &[],
    },
    ShortcutEntry {
        id: "app.zoom_reset",
        default_chord: "ctrl-0",
        label_key: "settings_shortcuts_action_zoom_reset",
        default_aliases: &[],
    },
];

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token,
        "ctrl"
            | "alt"
            | "shift"
            | "cmd"
            | "super"
            | "win"
            | "fn"
            | "secondary"
            | "control"
            | "platform"
            | "function"
    )
}

fn has_strong_modifier(chord: &str) -> bool {
    let segments: Vec<&str> = chord.split('-').collect();
    if segments.len() < 2 {
        return false;
    }
    segments[..segments.len() - 1]
        .iter()
        .any(|token| matches!(*token, "ctrl" | "alt" | "cmd" | "super" | "win"))
}

fn chord_key(chord: &str) -> &str {
    match chord.strip_suffix(MINUS_KEY) {
        Some(prefix) if prefix.is_empty() || prefix.ends_with('-') => MINUS_KEY,
        _ => chord.rsplit('-').next().unwrap_or_default(),
    }
}

pub(crate) fn chord_is_bindable(chord: &str) -> bool {
    let key = chord_key(chord);
    if key.is_empty() || is_modifier_token(key) {
        return false;
    }
    let is_f_key = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n));
    has_strong_modifier(chord) || is_f_key
}

pub(crate) fn canonical_chord(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.as_str();
    if key.is_empty() || is_modifier_token(key) {
        return None;
    }
    let modifiers = &keystroke.modifiers;
    let mut out = String::new();
    if modifiers.function {
        out.push_str("fn-");
    }
    if modifiers.control {
        out.push_str("ctrl-");
    }
    if modifiers.platform {
        out.push_str("cmd-");
    }
    if modifiers.alt {
        out.push_str("alt-");
    }
    if modifiers.shift {
        out.push_str("shift-");
    }
    out.push_str(key);
    Some(out)
}

fn cap_token(token: &str) -> String {
    match token {
        "ctrl" | "control" => "Ctrl".to_owned(),
        "alt" => "Alt".to_owned(),
        "shift" => "Shift".to_owned(),
        "cmd" | "super" | "win" | "platform" => "Meta".to_owned(),
        "secondary" if cfg!(target_os = "macos") => "Meta".to_owned(),
        "secondary" => "Ctrl".to_owned(),
        "fn" | "function" => "Fn".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

pub(crate) fn chord_caps(chord: &str) -> String {
    let mut caps: Vec<String> = Vec::new();
    let mut rest = chord;
    while let Some((head, tail)) = rest.split_once('-') {
        if !is_modifier_token(head) || tail.is_empty() {
            break;
        }
        caps.push(cap_token(head));
        rest = tail;
    }
    caps.push(cap_token(rest));
    caps.join("+")
}

fn on_this_platform(chord: &str) -> String {
    let primary = if cfg!(target_os = "macos") {
        "cmd-"
    } else {
        PRIMARY_MODIFIER
    };
    chord.replacen(PRIMARY_MODIFIER, primary, 1)
}

pub(crate) fn platform_default_chord(entry: &ShortcutEntry) -> String {
    on_this_platform(entry.default_chord)
}

pub(crate) fn platform_default_aliases(entry: &ShortcutEntry) -> impl Iterator<Item = String> {
    entry
        .default_aliases
        .iter()
        .map(|alias| on_this_platform(alias))
}

pub(crate) fn shortcut_entry(id: &str) -> Option<&'static ShortcutEntry> {
    SHORTCUTS.iter().find(|entry| entry.id == id)
}

pub(crate) fn effective_chord<'a>(
    overrides: &'a HashMap<String, String>,
    entry: &'a ShortcutEntry,
) -> Option<&'a str> {
    match overrides.get(entry.id) {
        Some(stored) if chord_is_bindable(stored) => Some(stored.as_str()),
        Some(_) => None,
        None => Some(entry.default_chord),
    }
}

fn make_binding(entry_id: &str, chord: &str, cx: &App) -> Option<KeyBinding> {
    let action: Box<dyn Action> = match entry_id {
        "nav.home" => Box::new(GoHome),
        "nav.chat" => Box::new(GoChat),
        "nav.actions" => Box::new(GoActions),
        "nav.triggers" => Box::new(GoTriggers),
        "nav.twitch" => Box::new(GoTwitch),
        "nav.settings" => Box::new(GoSettings),
        "app.save" => Box::new(SaveFocused),
        "app.new_action" => Box::new(NewAction),
        "app.toggle_live_chat" => Box::new(ToggleLiveChat),
        "app.toggle_event_feed" => Box::new(ToggleEventFeed),
        "app.run" => Box::new(RunFocused),
        "app.zoom_in" => Box::new(ZoomIn),
        "app.zoom_out" => Box::new(ZoomOut),
        "app.zoom_reset" => Box::new(ResetZoom),
        _ => return None,
    };
    let context = KeyBindingContextPredicate::parse(SHELL_CONTEXT).ok()?;
    KeyBinding::load(chord, action, Some(Rc::new(context)), false, None, cx).ok()
}

fn keymap_chord(overrides: &HashMap<String, String>, entry: &ShortcutEntry) -> Option<String> {
    if overrides.contains_key(entry.id) {
        effective_chord(overrides, entry).map(str::to_owned)
    } else {
        Some(on_both_platforms(entry.default_chord))
    }
}

fn on_both_platforms(chord: &str) -> String {
    chord.replacen(PRIMARY_MODIFIER, SECONDARY_MODIFIER, 1)
}

fn keymap_aliases(
    overrides: &HashMap<String, String>,
    entry: &ShortcutEntry,
) -> impl Iterator<Item = String> {
    let untouched = !overrides.contains_key(entry.id);
    entry
        .default_aliases
        .iter()
        .filter(move |_| untouched)
        .map(|alias| on_both_platforms(alias))
}

fn bind_shell(cx: &mut App, overrides: &HashMap<String, String>) {
    let mut bindings = vec![
        KeyBinding::new(NEXT_FIELD_CHORD, FocusNextField, Some(SHELL_CONTEXT)),
        KeyBinding::new(
            PREVIOUS_FIELD_CHORD,
            FocusPreviousField,
            Some(SHELL_CONTEXT),
        ),
    ];
    for entry in SHORTCUTS {
        let chords = keymap_chord(overrides, entry)
            .into_iter()
            .chain(keymap_aliases(overrides, entry));
        for chord in chords {
            bindings.extend(make_binding(entry.id, &chord, cx));
        }
    }
    if cfg!(target_os = "macos") {
        bindings.push(KeyBinding::new(QUIT_CHORD, Quit, None));
    }
    cx.bind_keys(bindings);
}

pub(crate) fn register_key_bindings(cx: &mut App) {
    bind_all(cx, &HashMap::new());
}

pub(crate) fn reapply_key_bindings(cx: &mut App, overrides: &HashMap<String, String>) {
    cx.clear_key_bindings();
    bind_all(cx, overrides);
}

fn bind_all(cx: &mut App, overrides: &HashMap<String, String>) {
    forge_components::bind_text_input_keys(cx);
    forge_components::bind_confirm_keys(cx);
    forge_components::bind_key_activation(cx);
    forge_components::bind_text_area_keys(cx);
    forge_components::bind_code_editor_keys(cx);
    forge_components::bind_picker_keys(cx);
    forge_components::bind_menu_keys(cx);
    bind_list_keys(cx);
    bind_shell(cx, overrides);
}
