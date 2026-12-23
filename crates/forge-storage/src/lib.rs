mod action;
mod ban_ledger;
mod catalog;
mod chat_history;
pub mod credentials;
mod donation;
mod error;
mod event_log;
mod follow_knowledge;
mod globals;
mod history;
mod integration_state;
mod latest_value;
mod media;
mod overlay;
mod platform_data;
mod provider;
mod queue;
mod realtime_connection;
mod scheduled_run;
mod schema_file;
mod script;
pub mod settings;
mod sign_out_intent;
mod soundboard;
#[cfg(feature = "test-support")]
pub mod test_support;
mod transit;
mod trigger_instance;
mod tts_filters;
mod unit_of_work;
mod user_globals;
mod viewer;
mod voice_aliases;

pub use action::{ActionExecution, ActionRepo, ActionTelemetry, ExecutionStatus};
pub use ban_ledger::{
    BAN_LEDGER_LIST_CAP, BanLedgerEntry, BanLedgerKey, BanLedgerRepo, BanOrigin, merge_ban_entry,
};
pub use catalog::{
    CatalogChanges, CatalogRevision, RevisingActionRepo, RevisingQueueRepo, RevisingScriptRepo,
    RevisingTriggerInstanceRepo,
};
pub use chat_history::{
    AUTHORLESS_CHAT_HISTORY_RETAINED, ChatAuthorKey, ChatAuthorPage, ChatAuthorTally,
    ChatHistoryCursor, ChatHistoryRepo, ChatModerationTarget,
};
pub use credentials::{
    CredentialId, CredentialsRepo, SERVER_BEARER_CREDENTIAL_ID, SERVER_OVERLAY_TOKEN_CREDENTIAL_ID,
    is_regenerable_credential,
};
pub use donation::{DonationRepo, StoredDonation};
pub use error::StorageError;
pub use event_log::{
    DEFAULT_EVENT_LOG_RETENTION_DAYS, EventLogRepo, MAX_EVENT_LOG_RETENTION_DAYS,
    MIN_EVENT_LOG_RETENTION_DAYS, event_log_retention_days, set_event_log_retention_days,
};
pub use follow_knowledge::{
    FollowKnowledgeEntry, FollowKnowledgeKey, FollowKnowledgeRepo, KnownFollow,
};
pub use globals::{GlobalEntry, GlobalsRepo};
pub use history::{
    ActionStats, HistoryRepo, MAX_ACTION_HISTORY_RETENTION_DAYS, MIN_ACTION_HISTORY_RETENTION_DAYS,
    action_history_retention_days, clamp_action_history_retention_days,
    set_action_history_retention_days,
};
#[cfg(feature = "test-support")]
pub use integration_state::integration_enabled_key;
pub use integration_state::{
    has_credentials_for, resolve_integration_enabled, set_integration_enabled,
};
pub use latest_value::{LatestRecord, LatestValueRepo};
pub use media::{
    MEDIA_CONTENT_DIGEST_BYTES, MediaBlob, MediaBlobId, MediaFormat, MediaKind, MediaReferrer,
    MediaReferrerKind, MediaRefusal, MediaRepo, accept_media, library_referrer, sanitize_label,
    sniff,
};
pub use overlay::{
    NewOverlay, OVERLAY_TOKEN_PREFIX, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo,
    is_token_shaped, unique_overlay_id,
};
pub use platform_data::{PLATFORM_DATA_RETENTION_DAYS, PlatformDataErasure};
pub use provider::{
    DATABASE_FILE_NAME, DataProvider, EXPECTED_SCHEMA_VERSION, LAST_PRE_BASELINE_RELEASE,
    RESTORE_AGE_OUT_MARKER_FILE_NAME, database_unit_file_names,
};
pub use queue::QueueRepo;
pub use realtime_connection::{RealtimeConnection, RealtimeConnectionRepo};
pub use scheduled_run::{
    MissedRunPolicy, RevisingScheduledRunRepo, RunRefusal, ScheduledRun, ScheduledRunId,
    ScheduledRunOutcome, ScheduledRunPlacement, ScheduledRunRepo, ScheduledRunSpec,
    ScheduledRunState,
};
pub use schema_file::{DatabaseFileSchema, StoredDatabase, StoredSchema};
pub use script::{
    SCRIPT_NAME_KEY, SCRIPT_RUN_NAMED_KIND, ScriptRecord, ScriptReferences, ScriptReferrer,
    ScriptRepo, ScriptTelemetry,
};
pub use settings::catalog::{SettingSkip, SettingsCatalog};
pub use settings::disclosure::{SettingDisclosure, disclose_rows};
pub use settings::engine_params;
pub use settings::favorites::rename_favorite_ids;
pub use settings::portability::SettingPortability;
pub use settings::record_credentials_key_loss;
pub use settings::row::{RowClasses, RowGate, SettingRow, load_setting_rows};
pub use settings::spec::{SettingEncoding, SettingKey, SettingSpec};
pub use settings::typed::{Choice, OptionalInstant, Verbosity};
pub use settings::typed::{
    Count, Flag, JsonDocument, Level, OptionalText, PlainText, Setting, SettingCodec,
    SettingFamily, Tally, read_family_setting, read_setting, read_setting_or_default,
    read_stored_setting, reset_family_setting, reset_setting, setting_row, write_family_setting,
    write_setting,
};
pub use settings::{
    CredentialsKeyLoss, DEFAULT_CHAT_HISTORY_DISPLAY_LIMIT, DEFAULT_CHAT_HISTORY_PER_VIEWER_LIMIT,
    DEFAULT_DIAGNOSTIC_LOG_LEVEL, EngineParams, Language, MAX_CHAT_HISTORY_PER_VIEWER_LIMIT,
    MIN_CHAT_HISTORY_PER_VIEWER_LIMIT, SERVER_HTTP_OVERLAY_REQUIRE_TOKEN_DEFAULT, SettingsRepo,
    UNLIMITED_CHAT_HISTORY_PER_VIEWER_LIMIT, VOICE_GATE_DEFAULT_HOLD_MS,
    VOICE_GATE_DEFAULT_THRESHOLD, VoiceGateSettings,
};
pub use settings::{
    chat_history_display_limit, chat_history_per_viewer_limit, clamp_chat_history_per_viewer_limit,
    diagnostic_log_level, disabled_tts_engines,
};
pub use settings::{log_level_as_str, master_volume};
pub use settings::{
    set_chat_history_display_limit, set_chat_history_per_viewer_limit, set_diagnostic_log_level,
    set_disabled_tts_engines, set_engine_params, set_master_volume, set_voice_gate_enabled,
    set_voice_gate_hold_ms, set_voice_gate_input_device_id, set_voice_gate_threshold,
    set_voice_test_text,
};
pub use settings::{
    stored_display_formats, synthesis_defaults, take_credentials_key_loss, voice_gate_settings,
    voice_test_text,
};
pub use sign_out_intent::{
    PendingSignOut, clear_sign_out_intent, move_sign_out_instant, pending_sign_outs,
    record_sign_out_credentials_forgotten, record_sign_out_intent, sign_out_credentials_forgotten,
};
pub use soundboard::{
    CLIP_SOURCE_SLOT, SoundboardClipsRepo, StoredClip, clip_source_referrer, is_local_clip_path,
};
pub use transit::{GlobalTransit, GlobalsExport};
pub use trigger_instance::{TriggerChanges, TriggerInstanceRepo, TriggerWiring};
pub use tts_filters::{
    BlocklistMode, DEFAULT_LONGER_THAN_MAX_CHARS, FilterRule, FilterRuleKind, LanguageAwareVoice,
    SkipRegex, TtsFiltersRepo, TtsPipelineSettings, UrlMode,
};
pub use unit_of_work::StoreChange;
pub use user_globals::{UserGlobalEntry, UserGlobalKey, UserGlobalViewer, UserGlobalsRepo};
pub use viewer::{Viewer, ViewerMessage, ViewerRepo};
pub use voice_aliases::VoiceAliasRepo;

#[cfg(feature = "test-support")]
pub use ban_ledger::MockBanLedgerRepo;
#[cfg(feature = "test-support")]
pub use donation::MockDonationRepo;
#[cfg(feature = "test-support")]
pub use follow_knowledge::MockFollowKnowledgeRepo;
#[cfg(feature = "test-support")]
pub use latest_value::MockLatestValueRepo;
#[cfg(feature = "test-support")]
pub use media::MockMediaRepo;
#[cfg(feature = "test-support")]
pub use overlay::MockOverlayRepo;
#[cfg(feature = "test-support")]
pub use scheduled_run::MockScheduledRunRepo;
#[cfg(feature = "test-support")]
pub use trigger_instance::MockTriggerInstanceRepo;

#[cfg(feature = "test-support")]
pub use action::MockActionRepo;
#[cfg(feature = "test-support")]
pub use chat_history::MockChatHistoryRepo;
#[cfg(feature = "test-support")]
pub use event_log::MockEventLogRepo;
#[cfg(feature = "test-support")]
pub use globals::MockGlobalsRepo;
pub use globals::{append_bounded, remove_matching, type_mismatch};
#[cfg(feature = "test-support")]
pub use history::MockHistoryRepo;
pub use media::AcceptedMedia;
#[cfg(feature = "test-support")]
pub use queue::MockQueueRepo;
#[cfg(feature = "test-support")]
pub use realtime_connection::MockRealtimeConnectionRepo;
#[cfg(feature = "test-support")]
pub use script::MockScriptRepo;
#[cfg(feature = "test-support")]
pub use soundboard::MockSoundboardClipsRepo;
#[cfg(feature = "test-support")]
pub use tts_filters::MockTtsFiltersRepo;
#[cfg(feature = "test-support")]
pub use user_globals::MockUserGlobalsRepo;
pub use user_globals::incremented;
#[cfg(feature = "test-support")]
pub use viewer::MockViewerRepo;
#[cfg(feature = "test-support")]
pub use voice_aliases::MockVoiceAliasRepo;
