mod bundle;
mod documents;
mod error;
mod full;
mod messages;
mod overlay_import_sweep;
mod pack;
mod safety_copies;
mod scheduled;
mod setup;
mod staging_sweep;
#[cfg(test)]
mod test_support;
#[cfg(feature = "test-support")]
mod test_surface;

pub use bundle::TransferHeldWatch;
pub use bundle::{
    ARCHIVE_ROOT, BUNDLE_EXTENSION, BUNDLE_FORMAT_VERSION, BackupCategory, BundleKind,
    BundleOrigin, BundleSummary, CancelFlag, ContentEntry, ENCRYPTED_PAYLOAD_ENTRY_NAME,
    EncryptionScheme, FullManifest, MANIFEST_ENTRY_NAME, MIN_PASSPHRASE_CHARS,
    PRE_UPDATE_SNAPSHOT_EXTENSION, Passphrase, PublicManifest, ScheduleKey, TransferExclusivity,
    TransferGuard, backup_file_stem, backups_dir, change_schedule_passphrase, create_schedule_key,
    read_bundle_kind, read_bundle_summary, renew_schedule_key, unique_suffix,
};
pub use documents::GlobalDocument;
pub use documents::ScriptDocument;
pub use documents::{
    ActionDocument, ClipDocument, ClipSourceDocument, ClosureRegistries, MediaDocument,
    OverlayDocument, OverlayFileDocument, PACK_DOCUMENTS_VERSION, PackDocuments, PackInventory,
    PackReference, PackSelection, QueueDocument, StepDocument, TriggerDocument,
    load_pack_inventory, resolve_pack_closure,
};
pub use documents::{RollbackFailures, UndoFailure};
pub use error::TransferError;
pub use full::{
    BackupDestination, FullBackupRequest, RESTORE_JOURNAL_FILE, RESTORE_MARKER_FILE,
    RESTORE_STAGING_DIR_NAME, RestoreDeferral, RestoreOutcome, RestoreRollback,
    ScheduledBackupRequest, ScheduledWrite, StageRequest, StagedRestore, UpdateActivity,
    apply_pending_restore, cancel_pending_restore, discard_staged_restore, record_pending_restore,
    restore_in_flight, restore_pending, restore_staging_root, stage_full_restore,
    write_full_backup,
};
#[cfg(feature = "test-support")]
pub use full::{write_scheduled_backup, write_scheduled_backup_unless_unchanged};
pub use messages::TRANSFER_MESSAGES;
pub use overlay_import_sweep::{
    SetAsideSweep, sweep_abandoned_overlay_imports, sweep_set_aside_overlay_files,
};
pub use pack::{
    ExecutableContent, PackConflict, PackExportRequest, PackImportLimit, PackImportOutcome,
    PackImportPlan, PackImportRequest, PackItemKey, PackItemKind, PackManifest, PackMetadata,
    PackPlanItem, PackResolution, PackWarning, PackWrittenItem, StagedPack, apply_pack_import,
    discard_staged_pack, pack_staging_root, plan_pack_import, stage_pack, write_pack,
};
pub use safety_copies::{
    SafetyCopyFailure, SafetyCopyMode, SafetyCopyReport, SafetyCopySettings, SafetyCopyUsage,
    change_safety_copy_settings, clean_up_safety_copies, prune_safety_copies, safety_copy_usage,
};
pub use scheduled::{
    BackupClock, FailureCategory, FailureStreak, ScheduleState, ScheduledBackupHandle,
    ScheduledBackupParts, ScheduledBackupStatus, ScheduledBackupStatusFeed,
    ScheduledBackupStatusWatch, StorageUsed, SystemBackupClock, spawn_scheduled_backups,
};
pub use setup::ClipHotkeyDocument;
pub use setup::{
    SETUP_DOCUMENTS_VERSION, SetupDocuments, SetupExportRequest, SetupImportOutcome,
    SetupImportRequest, SetupLivePart, SetupManifest, SetupQueueChanges, SkippedSetting,
    StagedSetup, TtsDocument, VoicesDocument, apply_setup_import, discard_staged_setup,
    setup_executable_content, setup_staging_root, stage_setup, write_setup,
};
pub use staging_sweep::sweep_import_staging;
#[cfg(feature = "test-support")]
pub use test_surface::{
    INCLUDED_DIRS, MAX_DECRYPT_SCRYPT_WORK_FACTOR, OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION,
    OverlayFallbacks, backfill_overlay_content, delivered_content_keys, overlay_content_fallback,
    overlay_content_fallbacks, write_scheduled_backup_cancellable,
};
