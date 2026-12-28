use std::path::PathBuf;

use forge_storage::settings::core_settings::{
    BACKUP_SCHEDULE_CONTENT_FINGERPRINT, BACKUP_SCHEDULE_DESTINATION, BACKUP_SCHEDULE_ENABLED,
    BACKUP_SCHEDULE_INCLUDE_ASSETS, BACKUP_SCHEDULE_INCLUDE_MEDIA,
    BACKUP_SCHEDULE_INCLUDE_OVERLAYS, BACKUP_SCHEDULE_INCLUDE_VOICES,
    BACKUP_SCHEDULE_INTERVAL_MINUTES, BACKUP_SCHEDULE_KEEP_DAILY_DAYS, BACKUP_SCHEDULE_KEEP_NEWEST,
    BACKUP_SCHEDULE_KEY, BACKUP_SCHEDULE_LAST_SUCCESS_AT,
};
use forge_storage::settings::{
    DEFAULT_BACKUP_SCHEDULE_ENABLED, DEFAULT_BACKUP_SCHEDULE_INTERVAL_MINUTES,
    DEFAULT_BACKUP_SCHEDULE_KEEP_DAILY_DAYS, DEFAULT_BACKUP_SCHEDULE_KEEP_NEWEST,
};
use forge_storage::{Flag, Setting, SettingsRepo, StorageError, read_setting, write_setting};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

use crate::bundle::category::BackupCategory;
use crate::bundle::schedule_key::ScheduleKey;
use crate::bundle::settings_read::optional_text;
use crate::scheduled::retention::RetentionPolicy;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum StoredScheduleKey {
    #[default]
    Absent,
    Unreadable,
    Readable(ScheduleKey),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScheduleSettings {
    pub(crate) enabled: bool,
    pub(crate) interval_minutes: u32,
    pub(crate) retention: RetentionPolicy,
    pub(crate) categories: Vec<BackupCategory>,
    pub(crate) destination: Option<PathBuf>,
    pub(crate) key: StoredScheduleKey,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            enabled: DEFAULT_BACKUP_SCHEDULE_ENABLED,
            interval_minutes: DEFAULT_BACKUP_SCHEDULE_INTERVAL_MINUTES,
            retention: RetentionPolicy {
                keep_newest: DEFAULT_BACKUP_SCHEDULE_KEEP_NEWEST,
                keep_daily_days: DEFAULT_BACKUP_SCHEDULE_KEEP_DAILY_DAYS,
            },
            categories: BackupCategory::all(),
            destination: None,
            key: StoredScheduleKey::Absent,
        }
    }
}

impl ScheduleSettings {
    pub(crate) fn interval(&self) -> Duration {
        Duration::minutes(i64::from(self.interval_minutes))
    }

    pub(crate) async fn load(repo: &dyn SettingsRepo) -> Result<Self, StorageError> {
        let include = |setting: &'static Setting<Flag>, category: BackupCategory| async move {
            read_setting(repo, setting)
                .await
                .map(|included| included.then_some(category))
        };
        let optional_categories = [
            include(&BACKUP_SCHEDULE_INCLUDE_MEDIA, BackupCategory::Media).await?,
            include(&BACKUP_SCHEDULE_INCLUDE_VOICES, BackupCategory::Voices).await?,
            include(&BACKUP_SCHEDULE_INCLUDE_OVERLAYS, BackupCategory::Overlays).await?,
            include(&BACKUP_SCHEDULE_INCLUDE_ASSETS, BackupCategory::Assets).await?,
        ];
        let categories = std::iter::once(BackupCategory::Database)
            .chain(optional_categories.into_iter().flatten())
            .collect();
        let stored_key = optional_text(repo, &BACKUP_SCHEDULE_KEY).await?;
        let key = match stored_key.as_deref().map(ScheduleKey::decode) {
            None => StoredScheduleKey::Absent,
            Some(Ok(key)) => StoredScheduleKey::Readable(key),
            Some(Err(_)) => StoredScheduleKey::Unreadable,
        };
        Ok(Self {
            enabled: read_setting(repo, &BACKUP_SCHEDULE_ENABLED).await?,
            interval_minutes: read_setting(repo, &BACKUP_SCHEDULE_INTERVAL_MINUTES).await?,
            retention: RetentionPolicy {
                keep_newest: read_setting(repo, &BACKUP_SCHEDULE_KEEP_NEWEST).await?,
                keep_daily_days: read_setting(repo, &BACKUP_SCHEDULE_KEEP_DAILY_DAYS).await?,
            },
            categories,
            destination: optional_text(repo, &BACKUP_SCHEDULE_DESTINATION)
                .await?
                .map(PathBuf::from),
            key,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub(crate) last_success_at: Option<OffsetDateTime>,
    pub(crate) fingerprint: Option<String>,
}

impl Progress {
    pub(crate) async fn load(repo: &dyn SettingsRepo) -> Result<Self, StorageError> {
        Ok(Self {
            last_success_at: optional_text(repo, &BACKUP_SCHEDULE_LAST_SUCCESS_AT)
                .await?
                .and_then(|raw| OffsetDateTime::parse(&raw, &Rfc3339).ok()),
            fingerprint: optional_text(repo, &BACKUP_SCHEDULE_CONTENT_FINGERPRINT).await?,
        })
    }

    pub(crate) async fn save(&self, repo: &dyn SettingsRepo) -> Result<(), StorageError> {
        if let Some(at) = self.last_success_at.and_then(|at| at.format(&Rfc3339).ok()) {
            write_setting(repo, &BACKUP_SCHEDULE_LAST_SUCCESS_AT, &Some(at)).await?;
        }
        if let Some(fingerprint) = &self.fingerprint {
            write_setting(
                repo,
                &BACKUP_SCHEDULE_CONTENT_FINGERPRINT,
                &Some(fingerprint.clone()),
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::StorageError;
    use forge_storage::settings::MAX_BACKUP_SCHEDULE_INTERVAL_MINUTES;
    use forge_storage::settings::core_settings::{
        BACKUP_SCHEDULE_ENABLED, BACKUP_SCHEDULE_INCLUDE_ASSETS, BACKUP_SCHEDULE_INCLUDE_MEDIA,
        BACKUP_SCHEDULE_INCLUDE_OVERLAYS, BACKUP_SCHEDULE_INCLUDE_VOICES,
        BACKUP_SCHEDULE_INTERVAL_MINUTES, BACKUP_SCHEDULE_KEY, BACKUP_SCHEDULE_LAST_SUCCESS_AT,
    };
    use forge_storage::test_support::MemorySettings;
    use time::{Date, Month};

    use super::{Progress, ScheduleSettings, StoredScheduleKey};
    use crate::bundle::category::BackupCategory;
    use crate::bundle::schedule_key::ScheduleKey;

    mod schedule_settings {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn reads_interval_through_bounded_setting() {
            let repo = MemorySettings::new();
            repo.seed_raw(
                &BACKUP_SCHEDULE_INTERVAL_MINUTES,
                &(MAX_BACKUP_SCHEDULE_INTERVAL_MINUTES + 1).to_string(),
            );

            let loaded = ScheduleSettings::load(&repo).await.unwrap();

            assert_eq!(
                loaded.interval_minutes,
                MAX_BACKUP_SCHEDULE_INTERVAL_MINUTES
            );
        }

        #[tokio::test]
        async fn keeps_database_when_every_optional_category_off() {
            let repo = MemorySettings::new();
            for setting in [
                &BACKUP_SCHEDULE_INCLUDE_MEDIA,
                &BACKUP_SCHEDULE_INCLUDE_VOICES,
                &BACKUP_SCHEDULE_INCLUDE_OVERLAYS,
                &BACKUP_SCHEDULE_INCLUDE_ASSETS,
            ] {
                repo.seed(setting, &false).unwrap();
            }

            let loaded = ScheduleSettings::load(&repo).await.unwrap();

            assert_eq!(loaded.categories, [BackupCategory::Database]);
        }

        #[tokio::test]
        async fn load_fails_when_switch_read_fails() {
            let switches = [
                BACKUP_SCHEDULE_ENABLED.name(),
                BACKUP_SCHEDULE_INCLUDE_MEDIA.name(),
                BACKUP_SCHEDULE_INCLUDE_VOICES.name(),
                BACKUP_SCHEDULE_INCLUDE_OVERLAYS.name(),
                BACKUP_SCHEDULE_INCLUDE_ASSETS.name(),
            ];

            let mut loaded_despite_failure = Vec::new();
            for key in switches {
                let repo = MemorySettings::new();
                repo.fail_reads_for(key);
                let loaded = ScheduleSettings::load(&repo).await;
                if !matches!(loaded, Err(StorageError::Connection { .. })) {
                    loaded_despite_failure.push(key);
                }
            }

            assert_eq!(loaded_despite_failure, Vec::<&str>::new());
        }

        fn readable_key() -> ScheduleKey {
            ScheduleKey {
                recipient: "age1recipient".to_owned(),
                wrapped_identity: "wrapped".to_owned(),
            }
        }

        #[rstest]
        #[case::absent(None, StoredScheduleKey::Absent)]
        #[case::readable(
        Some(readable_key().encode().unwrap()),
        StoredScheduleKey::Readable(readable_key())
    )]
        #[case::undecodable_is_unreadable(Some("{not json".to_owned()), StoredScheduleKey::Unreadable)]
        #[tokio::test]
        async fn loads_stored_key_state(
            #[case] stored: Option<String>,
            #[case] expected: StoredScheduleKey,
        ) {
            let repo = MemorySettings::new();
            repo.seed(&BACKUP_SCHEDULE_KEY, &stored).unwrap();

            let settings = ScheduleSettings::load(&repo).await.unwrap();

            assert_eq!(settings.key, expected);
        }
    }

    mod progress {
        use super::*;

        #[tokio::test]
        async fn round_trips_through_machine_local_settings() {
            let repo = MemorySettings::new();
            let progress = Progress {
                last_success_at: Some(
                    Date::from_calendar_date(2026, Month::October, 21)
                        .unwrap()
                        .with_hms(12, 30, 5)
                        .unwrap()
                        .assume_utc(),
                ),
                fingerprint: Some("abc123".to_owned()),
            };

            progress.save(&repo).await.unwrap();

            assert_eq!(Progress::load(&repo).await.unwrap(), progress);
        }

        #[tokio::test]
        async fn reads_never_ran_when_last_success_unparseable() {
            let repo = MemorySettings::new();
            repo.seed_raw(&BACKUP_SCHEDULE_LAST_SUCCESS_AT, "yesterday");

            let loaded = Progress::load(&repo).await.unwrap();

            assert_eq!(loaded.last_success_at, None);
        }
    }
}
