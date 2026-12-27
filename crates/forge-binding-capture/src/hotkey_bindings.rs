use forge_hotkey::HotkeyCombo;
use gpui::Keystroke;

pub(crate) fn keystroke_to_combo(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.as_str();
    if key.is_empty() {
        return None;
    }
    let modifiers = &keystroke.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    if modifiers.control {
        parts.push("Ctrl");
    }
    if modifiers.shift {
        parts.push("Shift");
    }
    if modifiers.alt {
        parts.push("Alt");
    }
    if modifiers.platform {
        parts.push("Meta");
    }
    let raw = if parts.is_empty() {
        key.to_owned()
    } else {
        format!("{}+{key}", parts.join("+"))
    };
    HotkeyCombo::parse(&raw).ok().map(|c| c.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use gpui::Modifiers;
    use rstest::rstest;

    use super::*;

    fn keystroke(modifiers: Modifiers, key: &str) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.to_owned(),
            key_char: None,
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Default::default()
        }
    }

    mod keystroke_to_combo {
        use super::*;

        #[rstest]
        #[case::none(Modifiers::default(), "A")]
        #[case::control(ctrl(), "Ctrl+A")]
        #[case::shift(Modifiers { shift: true, ..Default::default() }, "Shift+A")]
        #[case::alt(Modifiers { alt: true, ..Default::default() }, "Alt+A")]
        #[case::platform(Modifiers { platform: true, ..Default::default() }, "Meta+A")]
        #[case::function_dropped(Modifiers { function: true, ..Default::default() }, "A")]
        #[case::every_modifier(
            Modifiers {
                control: true,
                shift: true,
                alt: true,
                platform: true,
                function: false,
            },
            "Ctrl+Shift+Alt+Meta+A"
        )]
        fn maps_each_modifier_to_own_token(#[case] modifiers: Modifiers, #[case] expected: &str) {
            assert_eq!(
                keystroke_to_combo(&keystroke(modifiers, "a")).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::empty_key(Modifiers::default(), "")]
        #[case::empty_key_with_modifier(ctrl(), "")]
        #[case::unsupported_function_key(ctrl(), "f13")]
        #[case::punctuation(ctrl(), ";")]
        #[case::modifier_as_key(Modifiers::default(), "shift")]
        #[case::modifier_as_key_with_modifier(ctrl(), "shift")]
        fn rejects_keystroke_outside_combo_grammar(
            #[case] modifiers: Modifiers,
            #[case] key: &str,
        ) {
            assert_eq!(keystroke_to_combo(&keystroke(modifiers, key)), None);
        }
    }
}
