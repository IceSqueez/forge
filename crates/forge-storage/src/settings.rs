use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use forge_speech_types::SynthesisDefaults;
use forge_types::LogLevel;
use serde::{Deserialize, Serialize};

use crate::StorageError;
use row::{RowClasses, RowGate, SettingRow};
pub use typed::log_level_as_str;
use typed::{
    read_setting, read_stored_family_setting, read_stored_setting, reset_setting,
    write_family_setting, write_setting,
};

pub const SERVER_HTTP_OVERLAY_REQUIRE_TOKEN_DEFAULT: bool = true;

pub(crate) mod catalog;
pub mod core_settings;
pub(crate) mod disclosure;
pub(crate) mod favorites;
pub(crate) mod portability;
pub(crate) mod row;
pub(crate) mod spec;
pub(crate) mod typed;

pub const DEFAULT_NOTIFICATIONS_SCHEDULED_BACKUP_FAILURE_OS_NOTICE: bool = true;
pub const DEFAULT_BACKUP_SCHEDULE_ENABLED: bool = false;
pub const DEFAULT_BACKUP_SCHEDULE_INTERVAL_MINUTES: u32 = 60;
pub const MIN_BACKUP_SCHEDULE_INTERVAL_MINUTES: u32 = 30;
pub const MAX_BACKUP_SCHEDULE_INTERVAL_MINUTES: u32 = 10_080;
pub const DEFAULT_BACKUP_SCHEDULE_KEEP_NEWEST: u32 = 20;
pub const MIN_BACKUP_SCHEDULE_KEEP_NEWEST: u32 = 1;
pub const MAX_BACKUP_SCHEDULE_KEEP_NEWEST: u32 = 1000;
pub const DEFAULT_BACKUP_SCHEDULE_KEEP_DAILY_DAYS: u32 = 30;
pub const MIN_BACKUP_SCHEDULE_KEEP_DAILY_DAYS: u32 = 0;
pub const MAX_BACKUP_SCHEDULE_KEEP_DAILY_DAYS: u32 = 3650;
pub const DEFAULT_BACKUP_SCHEDULE_INCLUDE_CATEGORY: bool = true;
pub const DEFAULT_SAFETY_COPIES_KEEP_NEWEST: u32 = 5;
pub const MIN_SAFETY_COPIES_KEEP_NEWEST: u32 = 1;
pub const MAX_SAFETY_COPIES_KEEP_NEWEST: u32 = 1000;
pub const SAFETY_COPIES_MODE_KEEP_NEWEST: &str = "keep_newest";
pub const SAFETY_COPIES_MODE_DELETE_AFTER_DAYS: &str = "delete_after_days";
pub const SAFETY_COPIES_MODE_NEVER: &str = "never";
pub(crate) const SAFETY_COPIES_MODES: &[&str] = &[
    SAFETY_COPIES_MODE_KEEP_NEWEST,
    SAFETY_COPIES_MODE_DELETE_AFTER_DAYS,
    SAFETY_COPIES_MODE_NEVER,
];
pub const DEFAULT_SAFETY_COPIES_DELETE_AFTER_DAYS: u32 = 30;
pub const MIN_SAFETY_COPIES_DELETE_AFTER_DAYS: u32 = 1;
pub const MAX_SAFETY_COPIES_DELETE_AFTER_DAYS: u32 = 3650;
pub const DEFAULT_CHAT_HISTORY_DISPLAY_LIMIT: u32 = 500;
pub const DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT: u32 = 50;
pub const UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT: u32 = 0;
pub const MIN_CHAT_HISTORY_PER_VIEWER_LIMIT: u32 = 1;
pub const MAX_CHAT_HISTORY_PER_VIEWER_LIMIT: u32 = 10_000;
pub(crate) const MIN_CHAT_HISTORY_DISPLAY_LIMIT: u32 = 1;
pub(crate) const MAX_CHAT_HISTORY_DISPLAY_LIMIT: u32 = 10_000;
pub(crate) const MIN_VOICE_GATE_HOLD_MS: u32 = 0;
pub(crate) const MAX_VOICE_GATE_HOLD_MS: u32 = 10_000;
pub const SILENT_LEVEL: f32 = 0.0;
pub const FULL_LEVEL: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Uk,
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Language::En => f.write_str("en"),
            Language::Uk => f.write_str("uk"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnknownLanguage(pub String);

impl fmt::Display for UnknownLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown language code: {}", self.0)
    }
}

impl FromStr for Language {
    type Err = UnknownLanguage;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "en" => Ok(Language::En),
            "uk" => Ok(Language::Uk),
            other => Err(UnknownLanguage(other.to_owned())),
        }
    }
}

#[async_trait]
pub trait SettingsRepo: Send + Sync {
    async fn get_raw(&self, gate: RowGate, key: &str) -> Result<Option<String>, StorageError>;
    async fn delete_raw(&self, gate: RowGate, key: &str) -> Result<bool, StorageError>;
    async fn load_rows(&self, gate: RowGate) -> Result<Vec<SettingRow>, StorageError>;
    async fn put_row(
        &self,
        gate: RowGate,
        key: &str,
        value: &str,
        classes: RowClasses,
    ) -> Result<(), StorageError>;
}

pub(crate) fn decode_bool_setting(s: &str) -> Option<bool> {
    let s = s.trim();
    if s == "1" || s.eq_ignore_ascii_case("true") {
        Some(true)
    } else if s == "0" || s.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredDisplayFormats {
    pub region: Option<String>,
    pub date_format: Option<String>,
    pub time_format: Option<String>,
    pub first_day_of_week: Option<String>,
}

pub async fn stored_display_formats(
    repo: &dyn SettingsRepo,
) -> Result<StoredDisplayFormats, StorageError> {
    Ok(StoredDisplayFormats {
        region: read_setting(repo, &core_settings::REGION).await?,
        date_format: read_setting(repo, &core_settings::DATE_FORMAT).await?,
        time_format: read_setting(repo, &core_settings::TIME_FORMAT).await?,
        first_day_of_week: read_setting(repo, &core_settings::FIRST_DAY_OF_WEEK).await?,
    })
}

pub fn clamp_chat_history_per_viewer_limit(limit: u32) -> u32 {
    core_settings::CHAT_HISTORY_PER_VIEWER_LIMIT
        .codec()
        .clamp(limit)
}

pub async fn chat_history_per_viewer_limit(repo: &dyn SettingsRepo) -> Result<u32, StorageError> {
    read_setting(repo, &core_settings::CHAT_HISTORY_PER_VIEWER_LIMIT).await
}

pub async fn set_chat_history_per_viewer_limit(
    repo: &dyn SettingsRepo,
    limit: u32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::CHAT_HISTORY_PER_VIEWER_LIMIT, &limit).await
}

pub async fn disabled_tts_engines(repo: &dyn SettingsRepo) -> Result<Vec<String>, StorageError> {
    Ok(
        read_stored_setting(repo, &core_settings::TTS_DISABLED_ENGINES)
            .await?
            .unwrap_or_default(),
    )
}

pub async fn set_disabled_tts_engines(
    repo: &dyn SettingsRepo,
    engine_ids: &[String],
) -> Result<(), StorageError> {
    write_setting(
        repo,
        &core_settings::TTS_DISABLED_ENGINES,
        &engine_ids.to_vec(),
    )
    .await
}

pub async fn voice_test_text(repo: &dyn SettingsRepo) -> Result<Option<String>, StorageError> {
    read_setting(repo, &core_settings::TTS_VOICE_TEST_TEXT).await
}

pub async fn set_voice_test_text(
    repo: &dyn SettingsRepo,
    text: Option<String>,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::TTS_VOICE_TEST_TEXT, &text).await
}

pub async fn synthesis_defaults(
    repo: &dyn SettingsRepo,
) -> Result<SynthesisDefaults, StorageError> {
    read_setting(repo, &core_settings::TTS_SYNTHESIS_DEFAULTS).await
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EngineParams {
    pub pitch_semitones: f32,
    pub rate_multiplier: f32,
    pub gain: f32,
}

impl Default for EngineParams {
    fn default() -> Self {
        Self {
            pitch_semitones: 0.0,
            rate_multiplier: 1.0,
            gain: 1.0,
        }
    }
}

pub async fn engine_params(
    repo: &dyn SettingsRepo,
    engine_id: &str,
) -> Result<EngineParams, StorageError> {
    Ok(
        read_stored_family_setting(repo, &core_settings::TTS_ENGINE_PARAMS, engine_id)
            .await?
            .unwrap_or_default(),
    )
}

pub async fn set_engine_params(
    repo: &dyn SettingsRepo,
    engine_id: &str,
    params: EngineParams,
) -> Result<(), StorageError> {
    write_family_setting(repo, &core_settings::TTS_ENGINE_PARAMS, engine_id, &params).await
}

pub async fn master_volume(repo: &dyn SettingsRepo) -> Result<f32, StorageError> {
    read_setting(repo, &core_settings::TTS_MASTER_VOLUME).await
}

pub async fn set_master_volume(repo: &dyn SettingsRepo, volume: f32) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::TTS_MASTER_VOLUME, &volume).await
}

pub const VOICE_GATE_DEFAULT_THRESHOLD: f32 = 0.15;
pub const VOICE_GATE_DEFAULT_HOLD_MS: u32 = 800;

#[derive(Debug, Clone, PartialEq)]
pub struct VoiceGateSettings {
    pub enabled: bool,
    pub input_device_id: Option<String>,
    pub threshold: f32,
    pub hold_ms: u32,
}

impl Default for VoiceGateSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            input_device_id: None,
            threshold: VOICE_GATE_DEFAULT_THRESHOLD,
            hold_ms: VOICE_GATE_DEFAULT_HOLD_MS,
        }
    }
}

pub async fn voice_gate_settings(
    repo: &dyn SettingsRepo,
) -> Result<VoiceGateSettings, StorageError> {
    let enabled = read_setting(repo, &core_settings::AUDIO_VOICE_GATE_ENABLED).await?;
    let input_device_id =
        read_setting(repo, &core_settings::AUDIO_VOICE_GATE_INPUT_DEVICE_ID).await?;
    let threshold = read_setting(repo, &core_settings::AUDIO_VOICE_GATE_THRESHOLD).await?;
    let hold_ms = read_setting(repo, &core_settings::AUDIO_VOICE_GATE_HOLD_MS).await?;
    Ok(VoiceGateSettings {
        enabled,
        input_device_id,
        threshold,
        hold_ms,
    })
}

pub async fn set_voice_gate_enabled(
    repo: &dyn SettingsRepo,
    enabled: bool,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::AUDIO_VOICE_GATE_ENABLED, &enabled).await
}

pub async fn set_voice_gate_input_device_id(
    repo: &dyn SettingsRepo,
    device_id: Option<String>,
) -> Result<(), StorageError> {
    write_setting(
        repo,
        &core_settings::AUDIO_VOICE_GATE_INPUT_DEVICE_ID,
        &device_id,
    )
    .await
}

pub async fn set_voice_gate_threshold(
    repo: &dyn SettingsRepo,
    threshold: f32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::AUDIO_VOICE_GATE_THRESHOLD, &threshold).await
}

pub async fn set_voice_gate_hold_ms(
    repo: &dyn SettingsRepo,
    hold_ms: u32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::AUDIO_VOICE_GATE_HOLD_MS, &hold_ms).await
}

pub async fn chat_history_display_limit(repo: &dyn SettingsRepo) -> Result<u32, StorageError> {
    read_setting(repo, &core_settings::CHAT_HISTORY_DISPLAY_LIMIT).await
}

pub async fn set_chat_history_display_limit(
    repo: &dyn SettingsRepo,
    limit: u32,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::CHAT_HISTORY_DISPLAY_LIMIT, &limit).await
}

pub const DEFAULT_DIAGNOSTIC_LOG_LEVEL: LogLevel = LogLevel::Info;

pub async fn diagnostic_log_level(repo: &dyn SettingsRepo) -> Result<LogLevel, StorageError> {
    read_setting(repo, &core_settings::DIAGNOSTICS_LOG_LEVEL).await
}

pub async fn set_diagnostic_log_level(
    repo: &dyn SettingsRepo,
    level: &LogLevel,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::DIAGNOSTICS_LOG_LEVEL, level).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CredentialsKeyLoss {
    pub stranded: u64,
}

pub async fn record_credentials_key_loss(
    repo: &dyn SettingsRepo,
    loss: CredentialsKeyLoss,
) -> Result<(), StorageError> {
    write_setting(repo, &core_settings::CREDENTIALS_KEY_LOSS, &loss.stranded).await
}

pub async fn take_credentials_key_loss(
    repo: &dyn SettingsRepo,
) -> Result<Option<CredentialsKeyLoss>, StorageError> {
    let stranded = match read_stored_setting(repo, &core_settings::CREDENTIALS_KEY_LOSS).await {
        Ok(Some(stranded)) => Some(stranded),
        Ok(None) => return Ok(None),
        Err(StorageError::UndecodableSetting { key }) => {
            tracing::warn!(
                key,
                "stored credentials key loss record cannot be decoded; clearing it"
            );
            None
        }
        Err(error) => return Err(error),
    };
    reset_setting(repo, &core_settings::CREDENTIALS_KEY_LOSS).await?;
    Ok(stranded.map(|stranded| CredentialsKeyLoss { stranded }))
}

#[cfg(test)]
mod tests {
    use forge_types::LogLevel;
    use rstest::rstest;
    use serde::{Deserialize, Serialize};

    use super::core_settings::{
        CHAT_HISTORY_PER_VIEWER_LIMIT, CREDENTIALS_KEY_LOSS, DIAGNOSTICS_LOG_LEVEL,
        FIRST_DAY_OF_WEEK, REGION, TIME_FORMAT, TTS_DISABLED_ENGINES, TTS_ENGINE_PARAMS,
    };
    use super::{
        CredentialsKeyLoss, DEFAULT_DIAGNOSTIC_LOG_LEVEL, EngineParams, Language,
        StoredDisplayFormats, VoiceGateSettings, chat_history_per_viewer_limit,
        diagnostic_log_level, disabled_tts_engines, engine_params, record_credentials_key_loss,
        set_diagnostic_log_level, stored_display_formats, take_credentials_key_loss,
        voice_gate_settings,
    };
    use crate::test_support::{INJECTED_FAILURE_REASON, MemorySettings};
    use crate::{
        Flag, JsonDocument, Setting, SettingDisclosure, SettingPortability, StorageError,
        read_setting, read_stored_setting,
    };

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Sample {
        name: String,
        count: u32,
    }

    const SAMPLE: Setting<JsonDocument<Sample>> = Setting::new(
        "test.sample",
        JsonDocument::new(),
        SettingPortability::Portable,
        SettingDisclosure::Verbatim,
    );
    const FLAG_DEFAULT_ON: Setting<Flag> = Setting::new(
        "test.flag_on",
        Flag { default: true },
        SettingPortability::Portable,
        SettingDisclosure::Verbatim,
    );
    const FLAG_DEFAULT_OFF: Setting<Flag> = Setting::new(
        "test.flag_off",
        Flag { default: false },
        SettingPortability::Portable,
        SettingDisclosure::Verbatim,
    );

    fn unreachable_repo() -> MemorySettings {
        let repo = MemorySettings::new();
        repo.fail_reads(true);
        repo
    }

    fn is_undecodable(error: &StorageError, key: &str) -> bool {
        matches!(error, StorageError::UndecodableSetting { key: named } if named == key)
    }

    fn stored_value(repo: &MemorySettings, name: &str) -> Option<String> {
        repo.row(name).map(|row| row.value)
    }

    mod json_document {
        use super::*;

        #[tokio::test]
        async fn decodes_valid_object() {
            let repo = MemorySettings::new();
            repo.seed_raw(&SAMPLE, r#"{"name":"nova","count":3}"#);

            assert_eq!(
                read_stored_setting(&repo, &SAMPLE).await.unwrap(),
                Some(Sample {
                    name: "nova".into(),
                    count: 3,
                })
            );
        }

        #[rstest]
        #[case::truncated(r#"{"name":"nova""#)]
        #[case::array(r#"["nova"]"#)]
        #[case::negative_count(r#"{"name":"nova","count":-1}"#)]
        #[case::empty("")]
        #[tokio::test]
        async fn rejects_malformed_value(#[case] raw: &str) {
            let repo = MemorySettings::new();
            repo.seed_raw(&SAMPLE, raw);

            let error = read_stored_setting(&repo, &SAMPLE).await.unwrap_err();

            assert!(is_undecodable(&error, SAMPLE.name()));
        }
    }

    mod flag {
        use super::*;

        #[rstest]
        #[case::true_word("true", true)]
        #[case::upper_true("TRUE", true)]
        #[case::one("1", true)]
        #[case::padded_true(" true\n", true)]
        #[case::false_word("false", false)]
        #[case::zero("0", false)]
        #[case::padded_false("\tFalse ", false)]
        #[tokio::test]
        async fn decodes_accepted_spelling(#[case] raw: &str, #[case] expected: bool) {
            let repo = MemorySettings::new();
            repo.seed_raw(&FLAG_DEFAULT_ON, raw);

            assert_eq!(
                read_stored_setting(&repo, &FLAG_DEFAULT_ON).await.unwrap(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::maybe("maybe")]
        #[case::two("2")]
        #[case::yes("yes")]
        #[tokio::test]
        async fn rejects_unknown_spelling(#[case] raw: &str) {
            let repo = MemorySettings::new();
            repo.seed_raw(&FLAG_DEFAULT_ON, raw);

            let error = read_stored_setting(&repo, &FLAG_DEFAULT_ON)
                .await
                .unwrap_err();

            assert!(is_undecodable(&error, FLAG_DEFAULT_ON.name()));
        }

        #[rstest]
        #[case::default_on(&FLAG_DEFAULT_ON, true)]
        #[case::default_off(&FLAG_DEFAULT_OFF, false)]
        #[tokio::test]
        async fn reads_declared_default_when_absent(
            #[case] setting: &Setting<Flag>,
            #[case] expected: bool,
        ) {
            assert_eq!(
                read_setting(&MemorySettings::new(), setting).await.unwrap(),
                expected
            );
        }
    }

    mod disabled_tts_engines {
        use super::*;

        #[tokio::test]
        async fn returns_empty_when_absent() {
            assert_eq!(
                disabled_tts_engines(&MemorySettings::new()).await.unwrap(),
                Vec::<String>::new()
            );
        }

        #[tokio::test]
        async fn returns_stored_list() {
            let repo = MemorySettings::new();
            repo.seed_raw(&TTS_DISABLED_ENGINES, r#"["piper","espeak"]"#);

            assert_eq!(
                disabled_tts_engines(&repo).await.unwrap(),
                vec!["piper".to_owned(), "espeak".to_owned()]
            );
        }

        #[tokio::test]
        async fn fails_naming_key_when_undecodable() {
            let repo = MemorySettings::new();
            repo.seed_raw(&TTS_DISABLED_ENGINES, r#"{"piper":true}"#);

            let error = disabled_tts_engines(&repo).await.unwrap_err();

            assert!(is_undecodable(&error, TTS_DISABLED_ENGINES.name()));
        }

        #[tokio::test]
        async fn passes_store_failure_through() {
            let error = disabled_tts_engines(&unreachable_repo()).await.unwrap_err();

            assert!(
                matches!(&error, StorageError::Connection { reason } if reason == INJECTED_FAILURE_REASON)
            );
        }
    }

    mod engine_params {
        use super::*;

        const LOUD_GAIN: &str = r#"{"gain":"loud"}"#;

        fn custom() -> EngineParams {
            EngineParams {
                pitch_semitones: 3.0,
                rate_multiplier: 1.5,
                gain: 0.25,
            }
        }

        fn repo_with_piper_params(raw: &str) -> MemorySettings {
            let repo = MemorySettings::new();
            repo.seed_raw_family(&TTS_ENGINE_PARAMS, "piper", raw)
                .unwrap();
            repo
        }

        #[tokio::test]
        async fn returns_default_when_absent() {
            assert_eq!(
                engine_params(&MemorySettings::new(), "piper")
                    .await
                    .unwrap(),
                EngineParams::default()
            );
        }

        #[tokio::test]
        async fn returns_stored_params() {
            let repo = repo_with_piper_params(&serde_json::to_string(&custom()).unwrap());

            assert_eq!(engine_params(&repo, "piper").await.unwrap(), custom());
        }

        #[tokio::test]
        async fn fails_naming_member_key_when_undecodable() {
            let repo = repo_with_piper_params(LOUD_GAIN);

            let error = engine_params(&repo, "piper").await.unwrap_err();

            assert!(is_undecodable(
                &error,
                &TTS_ENGINE_PARAMS.member_key("piper").unwrap()
            ));
        }

        #[tokio::test]
        async fn omits_raw_text_when_undecodable() {
            let repo = repo_with_piper_params(LOUD_GAIN);

            let error = engine_params(&repo, "piper").await.unwrap_err();

            assert!(!error.to_string().contains("loud"));
        }

        #[tokio::test]
        async fn passes_store_failure_through() {
            let error = engine_params(&unreachable_repo(), "piper")
                .await
                .unwrap_err();

            assert!(
                matches!(&error, StorageError::Connection { reason } if reason == INJECTED_FAILURE_REASON)
            );
        }
    }

    mod language {
        use super::*;

        #[test]
        fn defaults_to_english() {
            assert_eq!(Language::default(), Language::En);
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn round_trips_through_display(#[case] language: Language) {
            assert_eq!(language.to_string().parse::<Language>().unwrap(), language);
        }

        #[rstest]
        #[case::upper("EN")]
        #[case::title("En")]
        #[case::unknown("fr")]
        #[case::empty("")]
        #[case::leading_space(" en")]
        #[case::trailing_space("en ")]
        fn from_str_rejects_non_canonical_code_preserving_input(#[case] code: &str) {
            assert_eq!(code.parse::<Language>().unwrap_err().0, code);
        }
    }

    mod diagnostic_log_level {
        use super::*;

        #[rstest]
        #[case::trace(LogLevel::Trace, "trace")]
        #[case::debug(LogLevel::Debug, "debug")]
        #[case::info(LogLevel::Info, "info")]
        #[case::warn(LogLevel::Warn, "warn")]
        #[case::error(LogLevel::Error, "error")]
        #[tokio::test]
        async fn persists_lowercase_spelling(#[case] level: LogLevel, #[case] spelling: &str) {
            let repo = MemorySettings::new();

            set_diagnostic_log_level(&repo, &level).await.unwrap();

            assert_eq!(
                stored_value(&repo, DIAGNOSTICS_LOG_LEVEL.name()).as_deref(),
                Some(spelling)
            );
        }

        #[rstest]
        #[case::trace(LogLevel::Trace)]
        #[case::debug(LogLevel::Debug)]
        #[case::info(LogLevel::Info)]
        #[case::warn(LogLevel::Warn)]
        #[case::error(LogLevel::Error)]
        #[tokio::test]
        async fn reads_back_persisted_level(#[case] level: LogLevel) {
            let repo = MemorySettings::new();
            set_diagnostic_log_level(&repo, &level).await.unwrap();

            assert_eq!(diagnostic_log_level(&repo).await.unwrap(), level);
        }

        #[tokio::test]
        async fn returns_default_when_absent() {
            assert_eq!(
                diagnostic_log_level(&MemorySettings::new()).await.unwrap(),
                DEFAULT_DIAGNOSTIC_LOG_LEVEL,
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::verbose("verbose")]
        #[case::warning("warning")]
        #[case::plural("traces")]
        #[case::digit("5")]
        #[case::list("info,debug")]
        #[tokio::test]
        async fn returns_default_when_undecodable(#[case] stored: &str) {
            let repo = MemorySettings::new();
            repo.seed_raw(&DIAGNOSTICS_LOG_LEVEL, stored);

            assert_eq!(
                diagnostic_log_level(&repo).await.unwrap(),
                DEFAULT_DIAGNOSTIC_LOG_LEVEL,
            );
        }

        #[rstest]
        #[case::padded(" trace ", LogLevel::Trace)]
        #[case::upper("DEBUG", LogLevel::Debug)]
        #[case::tab_padded("\twarn\n", LogLevel::Warn)]
        #[case::mixed_case("eRrOr", LogLevel::Error)]
        #[tokio::test]
        async fn decodes_lenient_spelling(#[case] stored: &str, #[case] expected: LogLevel) {
            let repo = MemorySettings::new();
            repo.seed_raw(&DIAGNOSTICS_LOG_LEVEL, stored);

            assert_eq!(diagnostic_log_level(&repo).await.unwrap(), expected);
        }
    }

    mod credentials_key_loss {
        use super::*;

        const LOSS: CredentialsKeyLoss = CredentialsKeyLoss { stranded: 3 };

        async fn repo_with_recorded_loss() -> MemorySettings {
            let repo = MemorySettings::new();
            record_credentials_key_loss(&repo, LOSS).await.unwrap();
            repo
        }

        #[tokio::test]
        async fn take_returns_none_when_nothing_recorded() {
            assert_eq!(
                take_credentials_key_loss(&MemorySettings::new())
                    .await
                    .unwrap(),
                None
            );
        }

        #[tokio::test]
        async fn take_returns_recorded_loss() {
            let repo = repo_with_recorded_loss().await;

            assert_eq!(take_credentials_key_loss(&repo).await.unwrap(), Some(LOSS));
        }

        #[tokio::test]
        async fn take_returns_none_when_loss_already_taken() {
            let repo = repo_with_recorded_loss().await;
            take_credentials_key_loss(&repo).await.unwrap();

            assert_eq!(take_credentials_key_loss(&repo).await.unwrap(), None);
        }

        fn repo_with_non_numeric_record() -> MemorySettings {
            let repo = MemorySettings::new();
            repo.seed_raw(&CREDENTIALS_KEY_LOSS, "not-a-count");
            repo
        }

        #[tokio::test]
        async fn take_returns_none_when_non_numeric() {
            let repo = repo_with_non_numeric_record();

            assert_eq!(take_credentials_key_loss(&repo).await.unwrap(), None);
        }

        #[tokio::test]
        async fn take_clears_non_numeric_record() {
            let repo = repo_with_non_numeric_record();

            take_credentials_key_loss(&repo).await.unwrap();

            assert_eq!(stored_value(&repo, CREDENTIALS_KEY_LOSS.name()), None);
        }
    }

    mod chat_history_per_viewer_limit {
        use super::*;

        #[rstest]
        #[case::absent(None)]
        #[case::word(Some("many"))]
        #[tokio::test]
        async fn defaults_to_fifty_when_unreadable(#[case] stored: Option<&str>) {
            let repo = MemorySettings::new();
            if let Some(raw) = stored {
                repo.seed_raw(&CHAT_HISTORY_PER_VIEWER_LIMIT, raw);
            }

            assert_eq!(chat_history_per_viewer_limit(&repo).await.unwrap(), 50);
        }
    }

    mod voice_gate_settings {
        use super::*;

        #[tokio::test]
        async fn returns_struct_default_when_unset() {
            assert_eq!(
                voice_gate_settings(&MemorySettings::new()).await.unwrap(),
                VoiceGateSettings::default()
            );
        }
    }

    mod stored_display_formats {
        use super::*;

        #[tokio::test]
        async fn reads_stored_keys_leaving_absent_as_none() {
            let repo = MemorySettings::new();
            repo.seed_raw(&REGION, "GB");
            repo.seed_raw(&TIME_FORMAT, "12h");
            repo.seed_raw(&FIRST_DAY_OF_WEEK, "sat");

            assert_eq!(
                stored_display_formats(&repo).await.unwrap(),
                StoredDisplayFormats {
                    region: Some("GB".to_owned()),
                    date_format: None,
                    time_format: Some("12h".to_owned()),
                    first_day_of_week: Some("sat".to_owned()),
                }
            );
        }
    }
}
