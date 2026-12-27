use std::fmt;

use forge_platform_core::IntegrationCategory;
use forge_types::IntegrationId;
use forge_types::{ActionId, TriggerInstanceId};

use super::sections::{SettingsSection, TtsSection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    Home,
    Chat,
    Actions(Option<ActionId>),
    Triggers(Option<TriggerInstanceId>),
    Queues,
    EventFeed,
    Globals,
    Scripts,
    Integrations(Option<IntegrationCategory>),
    BuiltinDetail(IntegrationId),
    Tts(Option<TtsSection>),
    Soundboard,
    Overlays,
    Server,
    Settings(Option<SettingsSection>),
}

impl Screen {
    pub fn same_nav(&self, other: &Screen) -> bool {
        matches!(
            (self, other),
            (Screen::Triggers(_), Screen::Triggers(_))
                | (Screen::Actions(_), Screen::Actions(_))
                | (Screen::Settings(_), Screen::Settings(_))
                | (Screen::Tts(_), Screen::Tts(_))
                | (Screen::Integrations(_), Screen::Integrations(_))
        ) || self == other
    }
}

const SCREEN_CLI_NAMES: &[&str] = &[
    "welcome",
    "home",
    "chat",
    "actions",
    "triggers",
    "queues",
    "event-feed",
    "globals",
    "scripts",
    "integrations",
    "builtin-detail",
    "tts",
    "soundboard",
    "overlays",
    "server",
    "settings",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenArgError {
    UnknownScreen(String),
    UnknownSection {
        screen: &'static str,
        section: String,
    },
    MissingBuiltinId,
    SelectNotSupported,
    InvalidSelectId,
}

impl fmt::Display for ScreenArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScreenArgError::UnknownScreen(name) => write!(
                f,
                "unknown screen '{name}'; accepted screens: {}",
                SCREEN_CLI_NAMES.join(", ")
            ),
            ScreenArgError::UnknownSection { screen, section } => {
                write!(f, "unknown {screen} section '{section}'")
            }
            ScreenArgError::MissingBuiltinId => {
                write!(
                    f,
                    "builtin-detail requires an id, e.g. builtin-detail:twitch"
                )
            }
            ScreenArgError::SelectNotSupported => write!(
                f,
                "--select is only supported for the actions and triggers screens"
            ),
            ScreenArgError::InvalidSelectId => write!(f, "--select value is not a valid id"),
        }
    }
}

impl Screen {
    pub fn accepted_cli_names() -> &'static [&'static str] {
        SCREEN_CLI_NAMES
    }

    pub fn parse_cli(arg: &str) -> Result<Screen, ScreenArgError> {
        let (name, param) = match arg.split_once(':') {
            Some((name, param)) => (name, Some(param)),
            None => (arg, None),
        };
        match name {
            "welcome" => Ok(Screen::Welcome),
            "home" => Ok(Screen::Home),
            "chat" => Ok(Screen::Chat),
            "actions" => Ok(Screen::Actions(None)),
            "triggers" => Ok(Screen::Triggers(None)),
            "queues" => Ok(Screen::Queues),
            "event-feed" => Ok(Screen::EventFeed),
            "globals" => Ok(Screen::Globals),
            "scripts" => Ok(Screen::Scripts),
            "integrations" => match param {
                None => Ok(Screen::Integrations(None)),
                Some(key) => IntegrationCategory::from_key(key)
                    .map(|category| Screen::Integrations(Some(category)))
                    .ok_or(ScreenArgError::UnknownSection {
                        screen: "integrations",
                        section: key.to_owned(),
                    }),
            },
            "builtin-detail" => param
                .map(|id| Screen::BuiltinDetail(IntegrationId::new(id)))
                .ok_or(ScreenArgError::MissingBuiltinId),
            "tts" => match param {
                None => Ok(Screen::Tts(None)),
                Some(key) => TtsSection::from_key(key)
                    .map(|section| Screen::Tts(Some(section)))
                    .ok_or(ScreenArgError::UnknownSection {
                        screen: "tts",
                        section: key.to_owned(),
                    }),
            },
            "soundboard" => Ok(Screen::Soundboard),
            "overlays" => Ok(Screen::Overlays),
            "server" => Ok(Screen::Server),
            "settings" => match param {
                None => Ok(Screen::Settings(None)),
                Some(key) => SettingsSection::from_key(key)
                    .map(|section| Screen::Settings(Some(section)))
                    .ok_or(ScreenArgError::UnknownSection {
                        screen: "settings",
                        section: key.to_owned(),
                    }),
            },
            _ => Err(ScreenArgError::UnknownScreen(name.to_owned())),
        }
    }

    pub fn with_selected_entity(self, raw: &str) -> Result<Screen, ScreenArgError> {
        match self {
            Screen::Actions(_) => raw
                .parse::<ActionId>()
                .map(|id| Screen::Actions(Some(id)))
                .map_err(|_| ScreenArgError::InvalidSelectId),
            Screen::Triggers(_) => raw
                .parse::<TriggerInstanceId>()
                .map(|id| Screen::Triggers(Some(id)))
                .map_err(|_| ScreenArgError::InvalidSelectId),
            _ => Err(ScreenArgError::SelectNotSupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::section_reached_without_leaf(
        Screen::Settings(Some(SettingsSection::WebSocket)),
        Screen::Settings(None),
        true
    )]
    #[case::screen_section_was_reached_from(
        Screen::Settings(Some(SettingsSection::WebSocket)),
        Screen::Server,
        false
    )]
    #[case::integrations_category(
        Screen::Integrations(Some(IntegrationCategory::AUDIO)),
        Screen::Integrations(None),
        true
    )]
    fn same_nav_lights_leaf_of_section(
        #[case] current: Screen,
        #[case] leaf: Screen,
        #[case] same: bool,
    ) {
        assert_eq!(current.same_nav(&leaf), same);
    }

    mod parse_cli {
        use super::*;

        #[test]
        fn opens_integrations_hub() {
            assert_eq!(
                Screen::parse_cli("integrations"),
                Ok(Screen::Integrations(None))
            );
        }

        #[test]
        fn opens_every_integrations_category() {
            for category in IntegrationCategory::DISPLAY_ORDER {
                assert_eq!(
                    Screen::parse_cli(&format!("integrations:{}", category.key())),
                    Ok(Screen::Integrations(Some(*category))),
                    "{}",
                    category.key()
                );
            }
        }

        #[rstest]
        #[case::empty("")]
        #[case::wrong_case("Streaming")]
        #[case::retired_platforms("platforms")]
        #[case::retired_stream_apps("stream_apps")]
        fn rejects_unknown_integrations_category_naming_it(#[case] section: &str) {
            assert_eq!(
                Screen::parse_cli(&format!("integrations:{section}")),
                Err(ScreenArgError::UnknownSection {
                    screen: "integrations",
                    section: section.to_owned(),
                })
            );
        }

        #[test]
        fn accepts_every_advertised_screen_name() {
            for name in Screen::accepted_cli_names() {
                let parsed = Screen::parse_cli(name);
                assert!(
                    parsed.is_ok() || parsed == Err(ScreenArgError::MissingBuiltinId),
                    "{name} is advertised but rejected"
                );
            }
        }

        #[rstest]
        #[case::platforms("platforms")]
        #[case::stream_apps("stream-apps")]
        fn rejects_screen_name_hub_replaced(#[case] retired: &str) {
            assert_eq!(
                Screen::parse_cli(retired),
                Err(ScreenArgError::UnknownScreen(retired.to_owned()))
            );
        }

        #[rstest]
        #[case::platforms("platforms")]
        #[case::stream_apps("stream-apps")]
        fn never_advertises_screen_name_hub_replaced(#[case] retired: &str) {
            assert!(!Screen::accepted_cli_names().contains(&retired));
        }
    }
}
