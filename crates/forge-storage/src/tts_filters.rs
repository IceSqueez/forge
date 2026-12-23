use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlocklistMode {
    #[default]
    Censor,
    Suppress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UrlMode {
    #[default]
    Speak,
    Replace,
    Suppress,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FilterRuleKind {
    Literal {
        pattern: String,
        replacement: String,
        #[serde(default)]
        match_inside_words: bool,
    },
    Regex {
        pattern: String,
        replacement: String,
    },
    Blocklist {
        words: Vec<String>,
        mode: BlocklistMode,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub position: u32,
    pub kind: FilterRuleKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkipRegex {
    pub pattern: String,
    pub enabled: bool,
}

impl SkipRegex {
    pub fn enabled(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Option<bool>", into = "Option<bool>")]
pub enum LanguageAwareVoice {
    #[default]
    NotAdded,
    Off,
    On,
}

impl LanguageAwareVoice {
    pub fn is_on(self) -> bool {
        self == Self::On
    }
}

impl From<Option<bool>> for LanguageAwareVoice {
    fn from(stored: Option<bool>) -> Self {
        match stored {
            None => Self::NotAdded,
            Some(false) => Self::Off,
            Some(true) => Self::On,
        }
    }
}

impl From<LanguageAwareVoice> for Option<bool> {
    fn from(voice: LanguageAwareVoice) -> Self {
        match voice {
            LanguageAwareVoice::NotAdded => None,
            LanguageAwareVoice::Off => Some(false),
            LanguageAwareVoice::On => Some(true),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TtsPipelineSettings {
    pub url_mode: UrlMode,
    pub blocklist_mode: BlocklistMode,
    pub strip_twitch_emotes: bool,
    pub strip_reward_emotes: bool,
    #[serde(default)]
    pub strip_emoji: bool,
    #[serde(default)]
    pub skip_contains_url: bool,
    #[serde(default)]
    pub skip_starts_with_bang: bool,
    #[serde(default)]
    pub skip_prefix: Option<String>,
    #[serde(default = "default_row_enabled")]
    pub skip_prefix_enabled: bool,
    #[serde(default)]
    pub skip_from_bot_accounts: bool,
    #[serde(default)]
    pub bot_accounts: Vec<String>,
    #[serde(default)]
    pub skip_longer_than: bool,
    #[serde(default = "default_longer_than_max_chars")]
    pub longer_than_max_chars: u32,
    #[serde(default)]
    pub skip_repeat_of_recent: bool,
    #[serde(default = "default_repeat_of_recent_window")]
    pub repeat_of_recent_window: u32,
    #[serde(default)]
    pub output_read_display_name_first: bool,
    #[serde(default)]
    pub output_emote_to_word: bool,
    #[serde(default)]
    pub skip_emote_only: bool,
    #[serde(default)]
    pub skip_mostly_non_latin: bool,
    #[serde(default)]
    pub skip_custom_regexes: Vec<SkipRegex>,
    #[serde(default)]
    pub output_sanitize_punctuation: bool,
    #[serde(default)]
    pub output_max_duration_secs: Option<u32>,
    #[serde(default = "default_row_enabled")]
    pub output_max_duration_enabled: bool,
    #[serde(default)]
    pub output_language_aware_voice: LanguageAwareVoice,
}

fn default_row_enabled() -> bool {
    true
}

pub const DEFAULT_LONGER_THAN_MAX_CHARS: u32 = 200;

fn default_longer_than_max_chars() -> u32 {
    DEFAULT_LONGER_THAN_MAX_CHARS
}

fn default_repeat_of_recent_window() -> u32 {
    3
}

impl Default for TtsPipelineSettings {
    fn default() -> Self {
        Self {
            url_mode: UrlMode::Speak,
            blocklist_mode: BlocklistMode::Censor,
            strip_twitch_emotes: true,
            strip_reward_emotes: true,
            strip_emoji: false,
            skip_contains_url: false,
            skip_starts_with_bang: false,
            skip_prefix: None,
            skip_prefix_enabled: default_row_enabled(),
            skip_from_bot_accounts: false,
            bot_accounts: Vec::new(),
            skip_longer_than: false,
            longer_than_max_chars: default_longer_than_max_chars(),
            skip_repeat_of_recent: false,
            repeat_of_recent_window: default_repeat_of_recent_window(),
            output_read_display_name_first: false,
            output_emote_to_word: false,
            skip_emote_only: false,
            skip_mostly_non_latin: false,
            skip_custom_regexes: Vec::new(),
            output_sanitize_punctuation: false,
            output_max_duration_secs: None,
            output_max_duration_enabled: default_row_enabled(),
            output_language_aware_voice: LanguageAwareVoice::NotAdded,
        }
    }
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait TtsFiltersRepo: Send + Sync {
    async fn list_rules(&self) -> Result<Vec<FilterRule>, StorageError>;

    async fn replace_rules(&self, rules: &[FilterRule]) -> Result<(), StorageError>;

    async fn get_pipeline_settings(&self) -> Result<TtsPipelineSettings, StorageError>;

    async fn set_pipeline_settings(
        &self,
        settings: &TtsPipelineSettings,
    ) -> Result<(), StorageError>;
}
