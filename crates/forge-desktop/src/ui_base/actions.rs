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

#[cfg(test)]
mod tests {
    use super::*;

    fn en_catalog() -> String {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("locales")
            .join("en")
            .join("main.ftl");
        std::fs::read_to_string(&path).expect("en catalog is readable")
    }

    #[test]
    fn chord_caps_rewrites_a_gpui_chord_into_plus_separated_keycaps() {
        let cases = [
            ("ctrl-1", "Ctrl+1"),
            ("ctrl-shift-r", "Ctrl+Shift+R"),
            ("alt-shift-f12", "Alt+Shift+F12"),
            ("cmd-k", "Meta+K"),
            ("super-k", "Meta+K"),
            ("fn-f1", "Fn+F1"),
            ("f5", "F5"),
            ("", ""),
        ];

        for (chord, expected) in cases {
            assert_eq!(chord_caps(chord), expected, "wrong caps for {chord:?}");
        }
    }

    #[test]
    fn chord_is_bindable_requires_a_strong_modifier_or_a_function_key() {
        let bindable = ["ctrl-1", "alt-r", "cmd-k", "super-k", "win-k", "f1", "f12"];
        let rejected = [
            "shift-r",
            "r",
            "f13",
            "f0",
            "",
            "ctrl",
            "ctrl-shift",
            "fn-r",
        ];

        for chord in bindable {
            assert!(chord_is_bindable(chord), "expected bindable: {chord:?}");
        }
        for chord in rejected {
            assert!(!chord_is_bindable(chord), "expected rejected: {chord:?}");
        }
    }

    #[gpui::test]
    fn every_shortcut_in_the_roster_is_bindable_resolvable_and_labelled(
        cx: &mut gpui::TestAppContext,
    ) {
        let catalog = en_catalog();
        let mut seen: Vec<&str> = Vec::new();

        for entry in SHORTCUTS {
            assert!(
                !seen.contains(&entry.id),
                "duplicate shortcut id {:?} - owner_of and shortcut_entry would pick the first",
                entry.id
            );
            seen.push(entry.id);

            assert!(
                chord_is_bindable(entry.default_chord),
                "{}: default chord {:?} is not bindable, so effective_chord reports the shortcut as unbound",
                entry.id,
                entry.default_chord
            );
            assert!(
                cx.update(|cx| make_binding(entry.id, entry.default_chord, cx).is_some()),
                "{}: no make_binding arm, so the shortcut never reaches cx.bind_keys",
                entry.id
            );
            assert!(
                catalog.contains(&format!("\n{} = ", entry.label_key)),
                "{}: label key {:?} is missing from the en catalog",
                entry.id,
                entry.label_key
            );
        }
    }

    #[test]
    fn effective_chord_separates_an_unbound_shortcut_from_an_untouched_one() {
        let entry = shortcut_entry("nav.home").expect("nav.home is in the roster");
        let mut overrides = HashMap::new();

        assert_eq!(effective_chord(&overrides, entry), Some("ctrl-1"));

        overrides.insert("nav.home".to_owned(), String::new());
        assert_eq!(
            effective_chord(&overrides, entry),
            None,
            "an unbindable stored chord means unbound, not back to the default"
        );

        overrides.insert("nav.home".to_owned(), "ctrl-9".to_owned());
        assert_eq!(effective_chord(&overrides, entry), Some("ctrl-9"));
    }

    #[test]
    fn the_minus_key_is_bindable_with_a_modifier_and_a_dangling_dash_is_not() {
        for chord in ["ctrl--", "ctrl-shift--", "cmd--"] {
            assert!(chord_is_bindable(chord), "expected bindable: {chord:?}");
            assert_eq!(chord_key(chord), MINUS_KEY, "{chord:?}");
        }
        for chord in ["ctrl-", "-", "shift--"] {
            assert!(!chord_is_bindable(chord), "expected rejected: {chord:?}");
        }
        assert_eq!(chord_key("ctrl-s"), "s");
    }

    #[gpui::test]
    fn every_default_alias_is_bindable_and_resolves_to_its_own_action(
        cx: &mut gpui::TestAppContext,
    ) {
        for entry in SHORTCUTS {
            for alias in entry.default_aliases {
                assert!(chord_is_bindable(alias), "{}: {alias:?}", entry.id);
                assert!(
                    cx.update(|cx| make_binding(entry.id, alias, cx).is_some()),
                    "{}: alias {alias:?} has no binding arm",
                    entry.id
                );
            }
        }
    }

    #[test]
    fn the_alias_chord_binds_only_while_its_shortcut_is_not_overridden() {
        let zoom_in = shortcut_entry("app.zoom_in").expect("the zoom-in shortcut exists");
        let untouched = HashMap::new();
        let rebound = HashMap::from([(zoom_in.id.to_owned(), "ctrl-9".to_owned())]);
        let cleared = HashMap::from([(zoom_in.id.to_owned(), String::new())]);

        let aliases = |overrides: &HashMap<String, String>| {
            keymap_aliases(overrides, zoom_in).collect::<Vec<_>>()
        };

        assert_eq!(aliases(&untouched), ["secondary-+"]);
        assert!(aliases(&rebound).is_empty());
        assert!(aliases(&cleared).is_empty());
    }

    struct ZoomHost {
        focus: gpui::FocusHandle,
        fired: Vec<&'static str>,
    }

    impl gpui::Render for ZoomHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::prelude::*;
            gpui::div()
                .key_context(SHELL_CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &ZoomIn, _, _| this.fired.push("in")))
                .on_action(cx.listener(|this, _: &ZoomOut, _, _| this.fired.push("out")))
                .on_action(cx.listener(|this, _: &ResetZoom, _, _| this.fired.push("reset")))
                .size_full()
        }
    }

    fn zoom_actions_after(cx: &mut gpui::TestAppContext, keystrokes: &str) -> Vec<&'static str> {
        let (host, vcx) = cx.add_window_view(|_, cx| ZoomHost {
            focus: cx.focus_handle(),
            fired: Vec::new(),
        });
        vcx.update(|window, cx| window.focus(&host.read(cx).focus.clone(), cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes(keystrokes);
        vcx.update(|_, cx| host.read(cx).fired.clone())
    }

    #[gpui::test]
    fn the_default_zoom_chords_fire_their_actions_including_the_plus_alias(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(register_key_bindings);

        let fired = [
            zoom_actions_after(cx, "secondary-="),
            zoom_actions_after(cx, "secondary-+"),
            zoom_actions_after(cx, "secondary--"),
            zoom_actions_after(cx, "secondary-0"),
        ];

        assert_eq!(fired, [vec!["in"], vec!["in"], vec!["out"], vec!["reset"]]);
    }

    #[gpui::test]
    fn rebinding_zoom_in_drops_the_plus_alias(cx: &mut gpui::TestAppContext) {
        let overrides = HashMap::from([("app.zoom_in".to_owned(), "ctrl-9".to_owned())]);
        cx.update(|cx| reapply_key_bindings(cx, &overrides));

        let fired = [
            zoom_actions_after(cx, "ctrl-9"),
            zoom_actions_after(cx, "secondary-+"),
            zoom_actions_after(cx, "secondary-="),
        ];

        assert_eq!(fired, [vec!["in"], vec![], vec![]]);
    }

    struct ShellSaveHost {
        focus: gpui::FocusHandle,
        saves: usize,
    }

    impl gpui::Render for ShellSaveHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::prelude::*;
            gpui::div()
                .key_context(SHELL_CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &SaveFocused, _, _| this.saves += 1))
                .size_full()
        }
    }

    fn saves_after(cx: &mut gpui::TestAppContext, keystroke: &str) -> usize {
        let (host, vcx) = cx.add_window_view(|_, cx| ShellSaveHost {
            focus: cx.focus_handle(),
            saves: 0,
        });
        vcx.update(|window, cx| window.focus(&host.read(cx).focus.clone(), cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes(keystroke);
        vcx.update(|_, cx| host.read(cx).saves)
    }

    fn other_platforms_save_key() -> &'static str {
        if cfg!(target_os = "macos") {
            "ctrl-s"
        } else {
            "cmd-s"
        }
    }

    #[test]
    fn default_chords_follow_the_platform_and_recorded_chords_stay_literal() {
        let save = shortcut_entry("app.save").expect("the save shortcut exists");

        assert_eq!(
            keymap_chord(&HashMap::new(), save).as_deref(),
            Some("secondary-s")
        );
        for chord in ["ctrl-s", "ctrl-shift-s", "cmd-s", "alt-s"] {
            let recorded = HashMap::from([(save.id.to_owned(), chord.to_owned())]);
            assert_eq!(
                keymap_chord(&recorded, save).as_deref(),
                Some(chord),
                "{chord}"
            );
        }
    }

    #[test]
    fn a_cleared_override_binds_nothing() {
        let save = shortcut_entry("app.save").expect("the save shortcut exists");
        let cleared = HashMap::from([(save.id.to_owned(), String::new())]);

        assert_eq!(keymap_chord(&cleared, save), None);
    }

    #[test]
    fn a_recording_keeps_control_and_the_platform_key_apart() {
        for (typed, recorded) in [
            ("ctrl-s", "ctrl-s"),
            ("cmd-s", "cmd-s"),
            ("ctrl-cmd-s", "ctrl-cmd-s"),
        ] {
            let keystroke = Keystroke::parse(typed).expect("a parsable keystroke");
            assert_eq!(
                canonical_chord(&keystroke).as_deref(),
                Some(recorded),
                "{typed}"
            );
        }
    }

    #[gpui::test]
    fn every_ctrl_default_binds_through_the_secondary_modifier(cx: &mut gpui::TestAppContext) {
        for entry in SHORTCUTS {
            let bound = keymap_chord(&HashMap::new(), entry).expect("a default binds");
            assert_eq!(
                bound,
                entry.default_chord.replacen("ctrl-", "secondary-", 1),
                "{}",
                entry.id
            );
            assert!(
                cx.update(|cx| make_binding(entry.id, &bound, cx).is_some()),
                "{}",
                entry.id
            );
        }
    }

    #[test]
    fn a_default_chord_reads_as_the_key_the_platform_really_binds() {
        let save = shortcut_entry("app.save").expect("the save shortcut exists");
        let modifier = if cfg!(target_os = "macos") {
            "Meta"
        } else {
            "Ctrl"
        };

        assert_eq!(
            chord_caps(&platform_default_chord(save)),
            format!("{modifier}+S")
        );
    }

    #[gpui::test]
    fn the_default_save_fires_on_the_platform_secondary_key_only(cx: &mut gpui::TestAppContext) {
        cx.update(register_key_bindings);

        let on_this_platform = saves_after(cx, "secondary-s");
        let on_the_other_platform = saves_after(cx, other_platforms_save_key());

        assert_eq!((on_this_platform, on_the_other_platform), (1, 0));
    }

    #[gpui::test]
    fn a_recorded_save_chord_fires_as_recorded_on_every_platform(cx: &mut gpui::TestAppContext) {
        let overrides = HashMap::from([("app.save".to_owned(), "ctrl-shift-s".to_owned())]);
        cx.update(|cx| reapply_key_bindings(cx, &overrides));

        let recorded = saves_after(cx, "ctrl-shift-s");
        let replaced_default = saves_after(cx, "secondary-s");

        assert_eq!((recorded, replaced_default), (1, 0));
    }

    #[gpui::test]
    fn a_recorded_chord_binds_to_exactly_the_keystroke_that_was_typed(
        cx: &mut gpui::TestAppContext,
    ) {
        for chord in [
            "ctrl-shift-s",
            "cmd-s",
            "ctrl-cmd-s",
            "alt-f5",
            "ctrl--",
            "f12",
        ] {
            let typed = Keystroke::parse(chord).expect("a parsable keystroke");
            let matched = cx.update(|cx| {
                make_binding("app.save", chord, cx)
                    .and_then(|binding| binding.match_keystrokes(&[typed]))
            });
            assert_eq!(matched, Some(false), "{chord}");
        }
    }

    #[gpui::test]
    fn a_recorded_chord_does_not_match_a_keystroke_with_other_modifiers(
        cx: &mut gpui::TestAppContext,
    ) {
        for (recorded, typed) in [
            ("ctrl-shift-s", "ctrl-s"),
            ("ctrl-s", "cmd-s"),
            ("alt-f5", "f5"),
        ] {
            let typed = Keystroke::parse(typed).expect("a parsable keystroke");
            let matched = cx.update(|cx| {
                make_binding("app.save", recorded, cx)
                    .and_then(|binding| binding.match_keystrokes(&[typed]))
            });
            assert_eq!(matched, None, "{recorded}");
        }
    }

    #[gpui::test]
    fn an_unparsable_recorded_chord_yields_no_binding(cx: &mut gpui::TestAppContext) {
        for chord in ["s-ctrl", "ctrl-a-b"] {
            let bound = cx.update(|cx| make_binding("app.save", chord, cx).is_some());
            assert!(!bound, "{chord:?}");
        }
    }
}
