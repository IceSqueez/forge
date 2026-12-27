use crate::vocabulary::labels;
use forge_platform_core::{SENDER_FIELD, SenderPreference};
use forge_registry::{
    BoundedTextField, ChoiceField, ConfigChoice, ConfigReason, FieldLiteral, FormField, TextEditor,
    TextField, TypedField, ValueBounds,
};
use forge_types::MessageCode;
use forge_types::Variant;

use crate::account::user_target::TargetFields;
use crate::custom_rewards::is_valid_hex_color;
use crate::vocabulary::{config_keys, messages};

const UNRESOLVED_REFERENCE_MARKER: char = '%';
const USER_LOGIN_PLACEHOLDER: &str = "%user_login%";
pub(crate) const MAX_REASON_CHARS: i64 = 500;

pub(crate) const TARGET_LOGIN: TextField = TextField {
    key: config_keys::TARGET_USER_LOGIN,
    label: "Target Username",
    editor: TextEditor::Line {
        placeholder: USER_LOGIN_PLACEHOLDER,
    },
    default: "",
    required: true,
};

pub(crate) const MODERATION_TARGET: TargetFields = TargetFields {
    id: TextField {
        key: config_keys::TARGET_USER_ID,
        label: "Target User ID",
        editor: TextEditor::Line { placeholder: "" },
        default: "",
        required: false,
    },
    login: TextField {
        required: false,
        ..TARGET_LOGIN
    },
};

pub(crate) const OPTIONAL_REASON: BoundedTextField = BoundedTextField {
    key: config_keys::REASON,
    label: "Reason (optional, max 500 chars)",
    editor: TextEditor::Line { placeholder: "" },
    default: "",
    required: false,
    length: ValueBounds {
        min: None,
        max: Some(MAX_REASON_CHARS),
    },
};

pub(crate) const SENDER: ChoiceField<SendAs> = ChoiceField {
    key: SENDER_FIELD,
    label: "Send As",
    default: SendAs(SenderPreference::Default),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SendAs(pub(crate) SenderPreference);

impl ConfigChoice for SendAs {
    const ALL: &'static [Self] = &[
        SendAs(SenderPreference::Default),
        SendAs(SenderPreference::Streamer),
        SendAs(SenderPreference::BotOnly),
    ];
    const WIRE_NAMES: &'static [&'static str] = SenderPreference::WIRE_NAMES;

    fn wire_name(self) -> &'static str {
        self.0.as_str()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeToggle {
    Unchanged,
    On,
    Off,
}

impl ModeToggle {
    pub(crate) fn applied(self) -> Option<bool> {
        match self {
            Self::Unchanged => None,
            Self::On => Some(true),
            Self::Off => Some(false),
        }
    }

    pub(crate) fn label(self) -> MessageCode {
        match self {
            Self::Unchanged => labels::UNCHANGED,
            Self::On => labels::ON,
            Self::Off => labels::OFF,
        }
    }
}

impl ConfigChoice for ModeToggle {
    const ALL: &'static [Self] = &[Self::Unchanged, Self::On, Self::Off];
    const WIRE_NAMES: &'static [&'static str] = &["unchanged", "on", "off"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

pub(crate) const fn mode_toggle(key: &'static str, label: &'static str) -> ChoiceField<ModeToggle> {
    ChoiceField {
        key,
        label,
        default: ModeToggle::Unchanged,
    }
}

pub(crate) struct ResolvedIdField {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) default: &'static str,
}

impl TypedField for ResolvedIdField {
    type Value = String;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        FormField::Text {
            key: self.key,
            label: self.label,
            placeholder: self.default,
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(self.default.to_owned())
    }

    fn literal<'a>(&self, value: &'a Variant) -> Result<FieldLiteral<'a, String>, ConfigReason> {
        let Variant::String(text) = value else {
            return Err(ConfigReason::NotText);
        };
        match FieldLiteral::of_text(text) {
            Some(template) => Ok(template),
            None => self.parse_text(text).map(FieldLiteral::Value),
        }
    }

    fn parse_text(&self, text: &str) -> Result<String, ConfigReason> {
        if text.trim().is_empty() {
            Err(ConfigReason::Required)
        } else if text.contains(UNRESOLVED_REFERENCE_MARKER) {
            Err(ConfigReason::Coded(messages::unresolved_reference()))
        } else {
            Ok(text.to_owned())
        }
    }
}

pub(crate) struct HexColorField {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) placeholder: &'static str,
}

impl TypedField for HexColorField {
    type Value = String;

    fn key(&self) -> &'static str {
        self.key
    }

    fn form_field(&self) -> FormField {
        FormField::Text {
            key: self.key,
            label: self.label,
            placeholder: self.placeholder,
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(String::new())
    }

    fn literal<'a>(&self, value: &'a Variant) -> Result<FieldLiteral<'a, String>, ConfigReason> {
        match value {
            Variant::String(text) => self.parse_text(text).map(FieldLiteral::Value),
            _ => Err(ConfigReason::NotText),
        }
    }

    fn parse_text(&self, text: &str) -> Result<String, ConfigReason> {
        if text.is_empty() || is_valid_hex_color(text) {
            Ok(text.to_owned())
        } else {
            Err(ConfigReason::Coded(messages::invalid_hex_color()))
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_registry::{ConfigProblem, Interpolation};
    use forge_types::{ArgStack, SubActionConfig};
    use rstest::rstest;

    use super::*;

    const PARENT: ResolvedIdField = ResolvedIdField {
        key: "parent",
        label: "Parent",
        default: "%message_id%",
    };

    const SWATCH: HexColorField = HexColorField {
        key: "swatch",
        label: "Swatch",
        placeholder: "",
    };

    fn stored(key: &str, value: Variant) -> SubActionConfig {
        SubActionConfig::from([(key.to_owned(), value)])
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn message_id(value: &str) -> ArgStack {
        ArgStack::new().set("message_id".to_owned(), text(value))
    }

    fn reason<T: std::fmt::Debug>(result: Result<T, ConfigProblem>) -> ConfigReason {
        result.unwrap_err().reason
    }

    mod resolved_id {
        use super::*;

        #[rstest]
        #[case::literal(stored("parent", text("abc-123")), ArgStack::new())]
        #[case::template(SubActionConfig::new(), message_id("abc-123"))]
        fn reads_id(#[case] config: SubActionConfig, #[case] args: ArgStack) {
            assert_eq!(PARENT.read(&config, &args).unwrap(), "abc-123");
        }

        #[rstest]
        #[case::empty_literal(stored("parent", text("")), ArgStack::new())]
        #[case::whitespace_literal(stored("parent", text("   ")), ArgStack::new())]
        #[case::blank_interpolation(SubActionConfig::new(), message_id("  "))]
        fn refuses_blank_id(#[case] config: SubActionConfig, #[case] args: ArgStack) {
            assert_eq!(reason(PARENT.read(&config, &args)), ConfigReason::Required);
        }

        #[rstest]
        #[case::missing_argument(SubActionConfig::new(), ArgStack::new())]
        #[case::partially_resolved(
            stored("parent", text("%message_id%-%typo%")),
            message_id("abc")
        )]
        #[case::stray_percent(stored("parent", text("abc%")), ArgStack::new())]
        fn refuses_unresolved_reference(#[case] config: SubActionConfig, #[case] args: ArgStack) {
            assert_eq!(
                reason(PARENT.read(&config, &args)),
                ConfigReason::Coded(messages::unresolved_reference())
            );
        }

        #[test]
        fn refuses_non_text_value() {
            assert_eq!(
                reason(PARENT.read(&stored("parent", Variant::Int(7)), &ArgStack::new())),
                ConfigReason::NotText
            );
        }

        #[test]
        fn defers_template_until_run_time() {
            assert_eq!(
                PARENT.peek(&SubActionConfig::new(), Interpolation::Deferred),
                Ok(None)
            );
        }
    }

    mod hex_color {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::uppercase("#9147FF")]
        #[case::lowercase("#00aa00")]
        fn admits_value(#[case] literal: &str) {
            assert_eq!(
                SWATCH
                    .read(&stored("swatch", text(literal)), &ArgStack::new())
                    .unwrap(),
                literal
            );
        }

        #[rstest]
        #[case::five_digits("#9147F")]
        #[case::missing_hash("9147FF0")]
        #[case::non_hex_digit("#9147FZ")]
        #[case::seven_digits("#9147FF0")]
        #[case::template("%color%")]
        fn refuses_malformed_color(#[case] literal: &str) {
            assert_eq!(
                reason(SWATCH.read(&stored("swatch", text(literal)), &ArgStack::new())),
                ConfigReason::Coded(messages::invalid_hex_color())
            );
        }

        #[test]
        fn refuses_non_text_value() {
            assert_eq!(
                reason(SWATCH.read(&stored("swatch", Variant::Int(1)), &ArgStack::new())),
                ConfigReason::NotText
            );
        }
    }

    mod sender {
        use super::*;

        #[rstest]
        #[case::absent(None, SenderPreference::Default)]
        #[case::default(Some("default"), SenderPreference::Default)]
        #[case::streamer(Some("streamer"), SenderPreference::Streamer)]
        #[case::bot(Some("bot"), SenderPreference::BotOnly)]
        fn reads_preference(#[case] raw: Option<&str>, #[case] expected: SenderPreference) {
            let config = raw
                .map(|raw| stored(SENDER_FIELD, text(raw)))
                .unwrap_or_default();

            assert_eq!(
                SENDER.read(&config, &ArgStack::new()).unwrap(),
                SendAs(expected)
            );
        }

        #[rstest]
        #[case::capitalized(text("Bot"))]
        #[case::unknown_name(text("bot_only"))]
        #[case::empty(text(""))]
        #[case::non_text(Variant::Int(1))]
        fn refuses_value(#[case] rejected: Variant) {
            assert!(matches!(
                reason(SENDER.read(&stored(SENDER_FIELD, rejected), &ArgStack::new())),
                ConfigReason::InvalidChoice(_)
            ));
        }
    }
}
