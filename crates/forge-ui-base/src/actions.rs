use std::collections::HashMap;
use std::rc::Rc;

use forge_components::{FocusNextField, FocusPreviousField};
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, actions};

pub const SHELL_CONTEXT: &str = "ForgeShell";
pub const LIST_CONTEXT: &str = "ForgeList";
pub const STEP_DRAG_CONTEXT: &str = "ForgeStepDrag";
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

pub struct ShortcutEntry {
    pub id: &'static str,
    pub default_chord: &'static str,
    pub label_key: &'static str,
    default_aliases: &'static [&'static str],
}

pub const SHORTCUTS: &[ShortcutEntry] = &[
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

pub fn chord_is_bindable(chord: &str) -> bool {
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

pub fn canonical_chord(keystroke: &Keystroke) -> Option<String> {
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

pub fn chord_caps(chord: &str) -> String {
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

pub fn platform_default_chord(entry: &ShortcutEntry) -> String {
    on_this_platform(entry.default_chord)
}

pub fn platform_default_aliases(entry: &ShortcutEntry) -> impl Iterator<Item = String> {
    entry
        .default_aliases
        .iter()
        .map(|alias| on_this_platform(alias))
}

pub fn shortcut_entry(id: &str) -> Option<&'static ShortcutEntry> {
    SHORTCUTS.iter().find(|entry| entry.id == id)
}

pub fn effective_chord<'a>(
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

pub fn register_key_bindings(cx: &mut App) {
    bind_all(cx, &HashMap::new());
}

pub fn reapply_key_bindings(cx: &mut App, overrides: &HashMap<String, String>) {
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
    use rstest::rstest;

    use super::*;

    fn en_catalog() -> String {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("locales")
            .join("en")
            .join("ui_base.ftl");
        std::fs::read_to_string(&path).expect("en catalog is readable")
    }

    fn binds(entry_id: &str, chord: &str) -> bool {
        gpui::TestAppContext::single().update(|cx| make_binding(entry_id, chord, cx).is_some())
    }

    fn matched(recorded: &str, typed: &'static str) -> Option<bool> {
        let typed = Keystroke::parse(typed).expect("parsable keystroke");
        gpui::TestAppContext::single().update(|cx| {
            make_binding("app.save", recorded, cx)
                .and_then(|binding| binding.match_keystrokes(&[typed]))
        })
    }

    fn overrides_for(id: &str, chord: Option<&str>) -> HashMap<String, String> {
        chord
            .map(|chord| HashMap::from([(id.to_owned(), chord.to_owned())]))
            .unwrap_or_default()
    }

    mod chord_caps {
        use super::*;

        #[rstest]
        #[case::ctrl_digit("ctrl-1", "Ctrl+1")]
        #[case::two_modifiers("ctrl-shift-r", "Ctrl+Shift+R")]
        #[case::function_key("alt-shift-f12", "Alt+Shift+F12")]
        #[case::cmd_as_meta("cmd-k", "Meta+K")]
        #[case::super_as_meta("super-k", "Meta+K")]
        #[case::fn_modifier("fn-f1", "Fn+F1")]
        #[case::bare_function_key("f5", "F5")]
        #[case::empty("", "")]
        fn rewrites_gpui_chord_into_keycaps(#[case] chord: &str, #[case] expected: &str) {
            assert_eq!(chord_caps(chord), expected);
        }

        #[test]
        fn default_chord_reads_as_key_platform_binds() {
            let save = shortcut_entry("app.save").expect("save shortcut exists");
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
    }

    mod chord_is_bindable {
        use super::*;

        #[rstest]
        #[case::ctrl("ctrl-1")]
        #[case::alt("alt-r")]
        #[case::cmd("cmd-k")]
        #[case::super_key("super-k")]
        #[case::win("win-k")]
        #[case::f1("f1")]
        #[case::f12("f12")]
        #[case::ctrl_minus("ctrl--")]
        #[case::ctrl_shift_minus("ctrl-shift--")]
        #[case::cmd_minus("cmd--")]
        fn accepts_strong_modifier_or_function_key(#[case] chord: &str) {
            assert!(chord_is_bindable(chord));
        }

        #[rstest]
        #[case::shift_only("shift-r")]
        #[case::bare_letter("r")]
        #[case::f13("f13")]
        #[case::f0("f0")]
        #[case::empty("")]
        #[case::modifier_without_key("ctrl")]
        #[case::modifiers_without_key("ctrl-shift")]
        #[case::fn_letter("fn-r")]
        #[case::dangling_dash("ctrl-")]
        #[case::bare_dash("-")]
        #[case::shift_minus("shift--")]
        fn rejects_chord_without_strong_modifier(#[case] chord: &str) {
            assert!(!chord_is_bindable(chord));
        }
    }

    mod chord_key {
        use super::*;

        #[rstest]
        #[case::ctrl("ctrl--")]
        #[case::ctrl_shift("ctrl-shift--")]
        #[case::cmd("cmd--")]
        fn reads_minus_key(#[case] chord: &str) {
            assert_eq!(chord_key(chord), MINUS_KEY);
        }

        #[test]
        fn reads_letter_key() {
            assert_eq!(chord_key("ctrl-s"), "s");
        }
    }

    mod roster {
        use super::*;

        #[test]
        fn ids_are_unique() {
            let mut seen: Vec<&str> = Vec::new();
            for entry in SHORTCUTS {
                assert!(!seen.contains(&entry.id), "duplicate id {:?}", entry.id);
                seen.push(entry.id);
            }
        }

        #[test]
        fn defaults_are_bindable() {
            for entry in SHORTCUTS {
                assert!(chord_is_bindable(entry.default_chord), "{}", entry.id);
            }
        }

        #[test]
        fn defaults_bind_through_secondary_modifier() {
            for entry in SHORTCUTS {
                assert_eq!(
                    keymap_chord(&HashMap::new(), entry),
                    Some(entry.default_chord.replacen("ctrl-", "secondary-", 1)),
                    "{}",
                    entry.id
                );
            }
        }

        #[test]
        fn defaults_have_binding_arm() {
            for entry in SHORTCUTS {
                let bound = keymap_chord(&HashMap::new(), entry).expect("default binds");
                assert!(binds(entry.id, &bound), "{}", entry.id);
            }
        }

        #[test]
        fn labels_exist_in_en_catalog() {
            let catalog = en_catalog();
            for entry in SHORTCUTS {
                assert!(
                    catalog.contains(&format!("\n{} = ", entry.label_key)),
                    "{}: {:?}",
                    entry.id,
                    entry.label_key
                );
            }
        }

        #[test]
        fn aliases_are_bindable() {
            for entry in SHORTCUTS {
                for alias in entry.default_aliases {
                    assert!(chord_is_bindable(alias), "{}: {alias:?}", entry.id);
                }
            }
        }

        #[test]
        fn aliases_have_binding_arm() {
            for entry in SHORTCUTS {
                for alias in entry.default_aliases {
                    assert!(binds(entry.id, alias), "{}: {alias:?}", entry.id);
                }
            }
        }
    }

    #[rstest]
    #[case::untouched_default(None, Some("ctrl-1"))]
    #[case::cleared(Some(""), None)]
    #[case::rebound(Some("ctrl-9"), Some("ctrl-9"))]
    fn effective_chord_separates_unbound_from_untouched(
        #[case] stored: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let entry = shortcut_entry("nav.home").expect("nav.home is in roster");

        assert_eq!(
            effective_chord(&overrides_for("nav.home", stored), entry),
            expected
        );
    }

    #[rstest]
    #[case::untouched(None, vec!["secondary-+"])]
    #[case::rebound(Some("ctrl-9"), vec![])]
    #[case::cleared(Some(""), vec![])]
    fn keymap_aliases_bind_only_while_not_overridden(
        #[case] stored: Option<&str>,
        #[case] expected: Vec<&str>,
    ) {
        let zoom_in = shortcut_entry("app.zoom_in").expect("zoom-in shortcut exists");
        let overrides = overrides_for(zoom_in.id, stored);

        assert_eq!(
            keymap_aliases(&overrides, zoom_in).collect::<Vec<_>>(),
            expected
        );
    }

    mod keymap_chord {
        use super::*;

        fn save() -> &'static ShortcutEntry {
            shortcut_entry("app.save").expect("save shortcut exists")
        }

        #[test]
        fn default_uses_secondary_modifier() {
            assert_eq!(
                keymap_chord(&HashMap::new(), save()).as_deref(),
                Some("secondary-s")
            );
        }

        #[rstest]
        #[case::ctrl("ctrl-s")]
        #[case::ctrl_shift("ctrl-shift-s")]
        #[case::cmd("cmd-s")]
        #[case::alt("alt-s")]
        fn recorded_chord_stays_literal(#[case] chord: &str) {
            let recorded = overrides_for(save().id, Some(chord));

            assert_eq!(keymap_chord(&recorded, save()).as_deref(), Some(chord));
        }

        #[test]
        fn cleared_override_binds_nothing() {
            let cleared = overrides_for(save().id, Some(""));

            assert_eq!(keymap_chord(&cleared, save()), None);
        }
    }

    #[rstest]
    #[case::ctrl("ctrl-s")]
    #[case::cmd("cmd-s")]
    #[case::ctrl_cmd("ctrl-cmd-s")]
    fn canonical_chord_keeps_control_apart_from_platform_key(#[case] typed: &'static str) {
        let keystroke = Keystroke::parse(typed).expect("parsable keystroke");

        assert_eq!(canonical_chord(&keystroke).as_deref(), Some(typed));
    }

    mod make_binding {
        use super::*;

        #[rstest]
        #[case::ctrl_shift("ctrl-shift-s")]
        #[case::cmd("cmd-s")]
        #[case::ctrl_cmd("ctrl-cmd-s")]
        #[case::alt_function_key("alt-f5")]
        #[case::ctrl_minus("ctrl--")]
        #[case::bare_function_key("f12")]
        fn matches_exactly_typed_keystroke(#[case] chord: &'static str) {
            assert_eq!(matched(chord, chord), Some(false));
        }

        #[rstest]
        #[case::missing_shift("ctrl-shift-s", "ctrl-s")]
        #[case::cmd_for_ctrl("ctrl-s", "cmd-s")]
        #[case::missing_alt("alt-f5", "f5")]
        fn ignores_keystroke_with_other_modifiers(
            #[case] recorded: &str,
            #[case] typed: &'static str,
        ) {
            assert_eq!(matched(recorded, typed), None);
        }

        #[rstest]
        #[case::modifier_after_key("s-ctrl")]
        #[case::two_keys("ctrl-a-b")]
        fn yields_nothing_for_unparsable_chord(#[case] chord: &str) {
            assert!(!binds("app.save", chord));
        }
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

    mod default_zoom_keys {
        use super::*;

        fn fired(cx: &mut gpui::TestAppContext, keystrokes: &str) -> Vec<&'static str> {
            cx.update(register_key_bindings);
            zoom_actions_after(cx, keystrokes)
        }

        #[gpui::test]
        fn equals_zooms_in(cx: &mut gpui::TestAppContext) {
            assert_eq!(fired(cx, "secondary-="), ["in"]);
        }

        #[gpui::test]
        fn plus_alias_zooms_in(cx: &mut gpui::TestAppContext) {
            assert_eq!(fired(cx, "secondary-+"), ["in"]);
        }

        #[gpui::test]
        fn minus_zooms_out(cx: &mut gpui::TestAppContext) {
            assert_eq!(fired(cx, "secondary--"), ["out"]);
        }

        #[gpui::test]
        fn zero_resets(cx: &mut gpui::TestAppContext) {
            assert_eq!(fired(cx, "secondary-0"), ["reset"]);
        }
    }

    mod rebound_zoom_in {
        use super::*;

        fn fired(cx: &mut gpui::TestAppContext, keystrokes: &str) -> Vec<&'static str> {
            let overrides = HashMap::from([("app.zoom_in".to_owned(), "ctrl-9".to_owned())]);
            cx.update(|cx| reapply_key_bindings(cx, &overrides));
            zoom_actions_after(cx, keystrokes)
        }

        #[gpui::test]
        fn fires_on_recorded_chord(cx: &mut gpui::TestAppContext) {
            assert_eq!(fired(cx, "ctrl-9"), ["in"]);
        }

        #[gpui::test]
        fn drops_plus_alias(cx: &mut gpui::TestAppContext) {
            assert!(fired(cx, "secondary-+").is_empty());
        }

        #[gpui::test]
        fn drops_default_chord(cx: &mut gpui::TestAppContext) {
            assert!(fired(cx, "secondary-=").is_empty());
        }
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

    mod default_save_key {
        use super::*;

        fn other_platforms_save_key() -> &'static str {
            if cfg!(target_os = "macos") {
                "ctrl-s"
            } else {
                "cmd-s"
            }
        }

        #[gpui::test]
        fn fires_on_platform_secondary_key(cx: &mut gpui::TestAppContext) {
            cx.update(register_key_bindings);

            assert_eq!(saves_after(cx, "secondary-s"), 1);
        }

        #[gpui::test]
        fn ignores_other_platforms_key(cx: &mut gpui::TestAppContext) {
            cx.update(register_key_bindings);

            assert_eq!(saves_after(cx, other_platforms_save_key()), 0);
        }
    }

    mod recorded_save_chord {
        use super::*;

        fn record(cx: &mut gpui::TestAppContext) {
            let overrides = HashMap::from([("app.save".to_owned(), "ctrl-shift-s".to_owned())]);
            cx.update(|cx| reapply_key_bindings(cx, &overrides));
        }

        #[gpui::test]
        fn fires_as_recorded(cx: &mut gpui::TestAppContext) {
            record(cx);

            assert_eq!(saves_after(cx, "ctrl-shift-s"), 1);
        }

        #[gpui::test]
        fn replaces_default_chord(cx: &mut gpui::TestAppContext) {
            record(cx);

            assert_eq!(saves_after(cx, "secondary-s"), 0);
        }
    }
}
