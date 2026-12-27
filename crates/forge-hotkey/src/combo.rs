use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::HotkeyError;
use crate::vocabulary::keys::{COMBO_SEPARATOR, Key, Modifier, Modifiers};

const GRAB_CONSUMES_KEYSTROKE: bool = cfg!(any(target_os = "windows", target_os = "macos"));

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HotkeyCombo {
    modifiers: Modifiers,
    key: Key,
    canonical: String,
}

impl HotkeyCombo {
    pub(crate) fn new(modifiers: Modifiers, key: Key) -> Self {
        let mut canonical = String::new();
        for name in modifiers.iter().map(Modifier::name) {
            canonical.push_str(name);
            canonical.push(COMBO_SEPARATOR);
        }
        canonical.push_str(key.name());
        Self {
            modifiers,
            key,
            canonical,
        }
    }

    pub fn parse(s: &str) -> Result<Self, HotkeyError> {
        let invalid = || HotkeyError::InvalidCombo(s.to_owned());
        if s.is_empty() {
            return Err(invalid());
        }

        let mut modifiers = Modifiers::NONE;
        let mut key: Option<Key> = None;

        for token in s.split(COMBO_SEPARATOR) {
            let trimmed = token.trim();
            if trimmed.is_empty() {
                return Err(invalid());
            }
            if let Some(modifier) = Modifier::from_alias(trimmed) {
                modifiers = modifiers.with(modifier);
            } else if let Some(parsed) = Key::from_alias(trimmed) {
                if key.replace(parsed).is_some() {
                    return Err(invalid());
                }
            } else {
                return Err(invalid());
            }
        }

        key.map(|key| Self::new(modifiers, key)).ok_or_else(invalid)
    }

    pub(crate) fn canonical_or_raw(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(
            Self::parse(trimmed)
                .map(|parsed| parsed.canonical)
                .unwrap_or_else(|_| trimmed.to_owned()),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub(crate) fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub(crate) fn key(&self) -> Key {
        self.key
    }

    pub fn swallows_typing(&self) -> bool {
        GRAB_CONSUMES_KEYSTROKE && self.modifiers.is_empty() && self.key.types_text()
    }
}

impl fmt::Display for HotkeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl Serialize for HotkeyCombo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for HotkeyCombo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const STORED_KEY_TOKENS: &[(&str, &str)] = &[
        ("a", "A"),
        ("b", "B"),
        ("c", "C"),
        ("d", "D"),
        ("e", "E"),
        ("f", "F"),
        ("g", "G"),
        ("h", "H"),
        ("i", "I"),
        ("j", "J"),
        ("k", "K"),
        ("l", "L"),
        ("m", "M"),
        ("n", "N"),
        ("o", "O"),
        ("p", "P"),
        ("q", "Q"),
        ("r", "R"),
        ("s", "S"),
        ("t", "T"),
        ("u", "U"),
        ("v", "V"),
        ("w", "W"),
        ("x", "X"),
        ("y", "Y"),
        ("z", "Z"),
        ("0", "0"),
        ("1", "1"),
        ("2", "2"),
        ("3", "3"),
        ("4", "4"),
        ("5", "5"),
        ("6", "6"),
        ("7", "7"),
        ("8", "8"),
        ("9", "9"),
        ("f1", "F1"),
        ("f2", "F2"),
        ("f3", "F3"),
        ("f4", "F4"),
        ("f5", "F5"),
        ("f6", "F6"),
        ("f7", "F7"),
        ("f8", "F8"),
        ("f9", "F9"),
        ("f10", "F10"),
        ("f11", "F11"),
        ("f12", "F12"),
        ("delete", "Delete"),
        ("del", "Delete"),
        ("insert", "Insert"),
        ("ins", "Insert"),
        ("home", "Home"),
        ("end", "End"),
        ("pageup", "PageUp"),
        ("pgup", "PageUp"),
        ("pagedown", "PageDown"),
        ("pgdn", "PageDown"),
        ("pgdown", "PageDown"),
        ("backspace", "Backspace"),
        ("tab", "Tab"),
        ("enter", "Enter"),
        ("return", "Enter"),
        ("escape", "Escape"),
        ("esc", "Escape"),
        ("space", "Space"),
        ("arrowup", "ArrowUp"),
        ("up", "ArrowUp"),
        ("arrowdown", "ArrowDown"),
        ("down", "ArrowDown"),
        ("arrowleft", "ArrowLeft"),
        ("left", "ArrowLeft"),
        ("arrowright", "ArrowRight"),
        ("right", "ArrowRight"),
        ("num0", "Num0"),
        ("numpad0", "Num0"),
        ("num1", "Num1"),
        ("numpad1", "Num1"),
        ("num2", "Num2"),
        ("numpad2", "Num2"),
        ("num3", "Num3"),
        ("numpad3", "Num3"),
        ("num4", "Num4"),
        ("numpad4", "Num4"),
        ("num5", "Num5"),
        ("numpad5", "Num5"),
        ("num6", "Num6"),
        ("numpad6", "Num6"),
        ("num7", "Num7"),
        ("numpad7", "Num7"),
        ("num8", "Num8"),
        ("numpad8", "Num8"),
        ("num9", "Num9"),
        ("numpad9", "Num9"),
    ];

    fn primary_modifier() -> &'static str {
        if cfg!(target_os = "macos") {
            "Meta"
        } else {
            "Ctrl"
        }
    }

    mod parse {
        use super::*;

        #[rstest]
        #[case::lower_case_key("a", "A")]
        #[case::lower_case_modifiers("ctrl+shift+a", "Ctrl+Shift+A")]
        #[case::upper_case("CTRL+SHIFT+A", "Ctrl+Shift+A")]
        #[case::modifier_order("Shift+Ctrl+A", "Ctrl+Shift+A")]
        #[case::meta_after_alt("Meta+Alt+F1", "Alt+Meta+F1")]
        #[case::duplicate_modifier("Ctrl+Ctrl+A", "Ctrl+A")]
        #[case::surrounding_whitespace(" Ctrl + F5 ", "Ctrl+F5")]
        fn canonicalizes(#[case] input: &str, #[case] canonical: &str) {
            assert_eq!(HotkeyCombo::parse(input).unwrap().as_str(), canonical);
        }

        #[rstest]
        #[case::empty("")]
        #[case::plus("+")]
        #[case::trailing_plus("Ctrl+")]
        #[case::double_plus("Ctrl++A")]
        #[case::modifiers_only("Ctrl+Shift")]
        #[case::unknown_key("Ctrl+XYZ123")]
        #[case::two_keys("A+B")]
        #[case::f13("F13")]
        fn rejects_malformed_echoing_input(#[case] bad: &str) {
            assert!(
                matches!(HotkeyCombo::parse(bad), Err(HotkeyError::InvalidCombo(ref echoed)) if echoed == bad),
                "expected InvalidCombo({bad:?})"
            );
        }

        #[test]
        fn round_trips_every_canonical_combo() {
            let modifier_sets = (0..1u8 << Modifier::ALL.len()).map(|mask| {
                Modifier::ALL
                    .into_iter()
                    .enumerate()
                    .filter(|(bit, _)| mask & (1 << bit) != 0)
                    .map(|(_, modifier)| modifier)
                    .collect::<Modifiers>()
            });
            for modifiers in modifier_sets {
                for key in Key::ALL {
                    let combo = HotkeyCombo::new(modifiers, key);
                    assert_eq!(
                        HotkeyCombo::parse(combo.as_str()).ok(),
                        Some(combo.clone()),
                        "{}",
                        combo.as_str()
                    );
                }
            }
        }
    }

    mod canonical_or_raw {
        use super::*;

        #[rstest]
        #[case::empty("", None)]
        #[case::blank("   ", None)]
        #[case::trimmed_canonical(" ctrl+f1 ", Some("Ctrl+F1"))]
        #[case::unparsable_raw(" not a combo ", Some("not a combo"))]
        fn normalizes_stored_text(#[case] raw: &str, #[case] expected: Option<&str>) {
            assert_eq!(HotkeyCombo::canonical_or_raw(raw).as_deref(), expected);
        }
    }

    mod swallows_typing {
        use super::*;

        #[rstest]
        #[case::letter("A", true)]
        #[case::digit("1", true)]
        #[case::numpad("Num1", true)]
        #[case::space("Space", true)]
        #[case::enter("Enter", true)]
        #[case::tab("Tab", true)]
        #[case::backspace("Backspace", true)]
        #[case::function_key("F5", false)]
        #[case::escape("Escape", false)]
        #[case::delete("Delete", false)]
        #[case::arrow("ArrowUp", false)]
        #[case::ctrl_letter("Ctrl+A", false)]
        #[case::shift_digit("Shift+1", false)]
        #[case::alt_space("Alt+Space", false)]
        fn only_for_modifier_less_typing_key_where_grab_consumes_it(
            #[case] input: &str,
            #[case] typing_key: bool,
        ) {
            let grab_consumes_key = cfg!(any(target_os = "windows", target_os = "macos"));

            assert_eq!(
                HotkeyCombo::parse(input).unwrap().swallows_typing(),
                typing_key && grab_consumes_key
            );
        }
    }

    mod stored_tokens {
        use super::*;

        #[test]
        fn keep_canonical_form() {
            for &(token, canonical) in STORED_KEY_TOKENS {
                for spelling in [token.to_owned(), token.to_ascii_uppercase()] {
                    for (input, expected) in [
                        (spelling.clone(), canonical.to_owned()),
                        (
                            format!("shift+ctrl+{spelling}"),
                            format!("Ctrl+Shift+{canonical}"),
                        ),
                    ] {
                        let parsed = HotkeyCombo::parse(&input)
                            .unwrap_or_else(|e| panic!("{input:?} no longer parses: {e}"));
                        assert_eq!(parsed.as_str(), expected, "for {input:?}");
                    }
                }
            }
        }

        #[test]
        fn cover_every_key() {
            for key in Key::ALL {
                assert!(
                    STORED_KEY_TOKENS
                        .iter()
                        .any(|&(_, canonical)| canonical == key.name()),
                    "{key:?} is accepted but missing from the stored-token table"
                );
            }
        }
    }

    mod stored_modifier_tokens {
        use super::*;

        #[rstest]
        #[case::ctrl("ctrl", "Ctrl")]
        #[case::control("control", "Ctrl")]
        #[case::shift("shift", "Shift")]
        #[case::alt("alt", "Alt")]
        #[case::option("option", "Alt")]
        #[case::meta("meta", "Meta")]
        #[case::cmd("cmd", "Meta")]
        #[case::super_key("super", "Meta")]
        #[case::win("win", "Meta")]
        #[case::cmdorctrl("cmdorctrl", primary_modifier())]
        #[case::commandorcontrol("commandorcontrol", primary_modifier())]
        fn keep_canonical_form(
            #[case] token: &str,
            #[case] canonical: &str,
            #[values(false, true)] upper_case: bool,
        ) {
            let spelling = if upper_case {
                token.to_ascii_uppercase()
            } else {
                token.to_owned()
            };

            assert_eq!(
                HotkeyCombo::parse(&format!("{spelling}+F5"))
                    .unwrap()
                    .as_str(),
                format!("{canonical}+F5")
            );
        }
    }

    mod serde {
        use super::*;

        #[test]
        fn round_trips_canonical_form() {
            let combo: HotkeyCombo =
                serde_json::from_value(serde_json::json!("shift+ctrl+pgup")).unwrap();

            assert_eq!(
                serde_json::to_value(&combo).unwrap(),
                serde_json::json!("Ctrl+Shift+PageUp")
            );
        }

        #[rstest]
        #[case::empty(serde_json::json!(""))]
        #[case::trailing_plus(serde_json::json!("Ctrl+"))]
        #[case::unsupported_key(serde_json::json!("Ctrl+PrintScreen"))]
        #[case::unknown_modifier(serde_json::json!("Hyper+A"))]
        #[case::two_keys(serde_json::json!("A+B"))]
        #[case::number(serde_json::json!(5))]
        #[case::null(serde_json::json!(null))]
        #[case::array(serde_json::json!(["Ctrl", "A"]))]
        fn rejects(#[case] bad: serde_json::Value) {
            assert!(serde_json::from_value::<HotkeyCombo>(bad).is_err());
        }
    }
}
