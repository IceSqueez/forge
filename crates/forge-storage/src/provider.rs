use std::sync::Arc;

use async_trait::async_trait;
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::{
    ActionRepo, BanLedgerRepo, CatalogRevision, ChatHistoryRepo, CredentialsRepo, DonationRepo,
    EventLogRepo, FollowKnowledgeRepo, GlobalsRepo, HistoryRepo, LatestValueRepo, MediaRepo,
    OverlayRepo, PlatformDataErasure, QueueRepo, RealtimeConnectionRepo, ScheduledRunRepo,
    ScriptRepo, SettingsRepo, SoundboardClipsRepo, StorageError, StoreChange, TriggerInstanceRepo,
    TtsFiltersRepo, UserGlobalsRepo, ViewerRepo, VoiceAliasRepo,
};

pub const EXPECTED_SCHEMA_VERSION: u32 = 88;

pub const DATABASE_FILE_NAME: &str = "forge.db";
pub const RESTORE_AGE_OUT_MARKER_FILE_NAME: &str = "restore-age-out-pending";
const WAL_SUFFIX: &str = "-wal";
const SHARED_MEMORY_SUFFIX: &str = "-shm";

pub fn database_unit_file_names() -> [String; 3] {
    [
        DATABASE_FILE_NAME.to_owned(),
        format!("{DATABASE_FILE_NAME}{WAL_SUFFIX}"),
        format!("{DATABASE_FILE_NAME}{SHARED_MEMORY_SUFFIX}"),
    ]
}

pub const LAST_PRE_BASELINE_RELEASE: &str = "0.6.3";

#[async_trait]
pub trait DataProvider: Send + Sync {
    fn globals_repo(&self) -> Arc<dyn GlobalsRepo>;
    fn user_globals_repo(&self) -> Arc<dyn UserGlobalsRepo>;
    fn settings_repo(&self) -> Arc<dyn SettingsRepo>;
    fn script_repo(&self) -> Arc<dyn ScriptRepo>;
    fn credentials_repo(&self) -> Arc<dyn CredentialsRepo>;
    fn action_repo(&self) -> Arc<dyn ActionRepo>;
    fn trigger_instance_repo(&self) -> Arc<dyn TriggerInstanceRepo>;
    fn queue_repo(&self) -> Arc<dyn QueueRepo>;
    fn history_repo(&self) -> Arc<dyn HistoryRepo>;
    fn event_log_repo(&self) -> Arc<dyn EventLogRepo>;
    fn soundboard_clips_repo(&self) -> Arc<dyn SoundboardClipsRepo>;
    fn voice_alias_repo(&self) -> Arc<dyn VoiceAliasRepo>;
    fn viewer_repo(&self) -> Arc<dyn ViewerRepo>;
    fn tts_filters_repo(&self) -> Arc<dyn TtsFiltersRepo>;
    fn chat_history_repo(&self) -> Arc<dyn ChatHistoryRepo>;
    fn overlay_repo(&self) -> Arc<dyn OverlayRepo>;
    fn media_repo(&self) -> Arc<dyn MediaRepo>;
    fn donation_repo(&self) -> Arc<dyn DonationRepo>;
    fn latest_value_repo(&self) -> Arc<dyn LatestValueRepo>;
    fn ban_ledger_repo(&self) -> Arc<dyn BanLedgerRepo>;
    fn follow_knowledge_repo(&self) -> Arc<dyn FollowKnowledgeRepo>;
    fn realtime_connection_repo(&self) -> Arc<dyn RealtimeConnectionRepo>;

    fn scheduled_run_repo(&self) -> Arc<dyn ScheduledRunRepo>;

    fn catalog_revision(&self) -> CatalogRevision;

    fn scheduled_run_revision(&self) -> CatalogRevision;

    async fn commit_changes(&self, changes: &[StoreChange]) -> Result<(), StorageError>;

    async fn erase_platform_data(
        &self,
        _platform: PlatformId,
        _recorded_before: OffsetDateTime,
    ) -> Result<PlatformDataErasure, StorageError> {
        Err(StorageError::Connection {
            reason: "this backend cannot erase platform data".to_owned(),
        })
    }

    async fn export(&self, path: &std::path::Path) -> Result<(), StorageError>;

    async fn schema_version(&self) -> Result<u32, StorageError>;

    async fn shutdown(&self);
}
