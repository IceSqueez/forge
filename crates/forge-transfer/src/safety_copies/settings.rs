use forge_storage::settings::core_settings::{
    SAFETY_COPIES_DELETE_AFTER_DAYS, SAFETY_COPIES_KEEP_NEWEST, SAFETY_COPIES_MODE,
};
use forge_storage::settings::{
    DEFAULT_SAFETY_COPIES_DELETE_AFTER_DAYS, DEFAULT_SAFETY_COPIES_KEEP_NEWEST,
    MAX_SAFETY_COPIES_DELETE_AFTER_DAYS, MAX_SAFETY_COPIES_KEEP_NEWEST,
    MIN_SAFETY_COPIES_DELETE_AFTER_DAYS, MIN_SAFETY_COPIES_KEEP_NEWEST,
    SAFETY_COPIES_MODE_DELETE_AFTER_DAYS, SAFETY_COPIES_MODE_KEEP_NEWEST, SAFETY_COPIES_MODE_NEVER,
};
use forge_storage::{SettingsRepo, StorageError, read_setting, write_setting};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SafetyCopyMode {
    #[default]
    KeepNewest,
    DeleteAfterDays,
    Never,
}

impl SafetyCopyMode {
    fn as_stored(self) -> &'static str {
        match self {
            Self::KeepNewest => SAFETY_COPIES_MODE_KEEP_NEWEST,
            Self::DeleteAfterDays => SAFETY_COPIES_MODE_DELETE_AFTER_DAYS,
            Self::Never => SAFETY_COPIES_MODE_NEVER,
        }
    }

    fn from_stored(raw: &str) -> Option<Self> {
        match raw.trim() {
            SAFETY_COPIES_MODE_KEEP_NEWEST => Some(Self::KeepNewest),
            SAFETY_COPIES_MODE_DELETE_AFTER_DAYS => Some(Self::DeleteAfterDays),
            SAFETY_COPIES_MODE_NEVER => Some(Self::Never),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafetyCopySettings {
    pub mode: SafetyCopyMode,
    pub keep_newest: u32,
    pub delete_after_days: u32,
}

impl Default for SafetyCopySettings {
    fn default() -> Self {
        Self {
            mode: SafetyCopyMode::default(),
            keep_newest: DEFAULT_SAFETY_COPIES_KEEP_NEWEST,
            delete_after_days: DEFAULT_SAFETY_COPIES_DELETE_AFTER_DAYS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SafetyRetention {
    KeepNewest(u32),
    DeleteAfterDays(u32),
    Never,
}

impl SafetyCopySettings {
    pub async fn load(repo: &dyn SettingsRepo) -> Result<Self, StorageError> {
        Ok(Self {
            mode: SafetyCopyMode::from_stored(&read_setting(repo, &SAFETY_COPIES_MODE).await?)
                .unwrap_or_default(),
            keep_newest: read_setting(repo, &SAFETY_COPIES_KEEP_NEWEST).await?,
            delete_after_days: read_setting(repo, &SAFETY_COPIES_DELETE_AFTER_DAYS).await?,
        })
    }

    #[must_use]
    pub(crate) fn clamped(self) -> Self {
        Self {
            mode: self.mode,
            keep_newest: self
                .keep_newest
                .clamp(MIN_SAFETY_COPIES_KEEP_NEWEST, MAX_SAFETY_COPIES_KEEP_NEWEST),
            delete_after_days: self.delete_after_days.clamp(
                MIN_SAFETY_COPIES_DELETE_AFTER_DAYS,
                MAX_SAFETY_COPIES_DELETE_AFTER_DAYS,
            ),
        }
    }

    pub async fn save(&self, repo: &dyn SettingsRepo) -> Result<(), StorageError> {
        let settings = self.clamped();
        write_setting(
            repo,
            &SAFETY_COPIES_MODE,
            &settings.mode.as_stored().to_owned(),
        )
        .await?;
        write_setting(repo, &SAFETY_COPIES_KEEP_NEWEST, &settings.keep_newest).await?;
        write_setting(
            repo,
            &SAFETY_COPIES_DELETE_AFTER_DAYS,
            &settings.delete_after_days,
        )
        .await
    }

    pub(crate) fn retention(&self) -> SafetyRetention {
        let settings = self.clamped();
        match settings.mode {
            SafetyCopyMode::KeepNewest => SafetyRetention::KeepNewest(settings.keep_newest),
            SafetyCopyMode::DeleteAfterDays => {
                SafetyRetention::DeleteAfterDays(settings.delete_after_days)
            }
            SafetyCopyMode::Never => SafetyRetention::Never,
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::settings::core_settings::{
        SAFETY_COPIES_DELETE_AFTER_DAYS, SAFETY_COPIES_KEEP_NEWEST, SAFETY_COPIES_MODE,
    };
    use forge_storage::settings::{
        MAX_SAFETY_COPIES_DELETE_AFTER_DAYS, MIN_SAFETY_COPIES_KEEP_NEWEST,
    };
    use forge_storage::test_support::MemorySettings;

    use super::{SafetyCopyMode, SafetyCopySettings, SafetyRetention};

    const KEEP: u32 = 7;
    const DAYS: u32 = 45;

    mod load {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn returns_default_policy_when_store_empty() {
            let repo = MemorySettings::new();

            let loaded = SafetyCopySettings::load(&repo).await.unwrap();

            assert_eq!(loaded, SafetyCopySettings::default());
        }

        #[rstest]
        #[case::keep_newest("keep_newest", SafetyCopyMode::KeepNewest)]
        #[case::delete_after_days("delete_after_days", SafetyCopyMode::DeleteAfterDays)]
        #[case::never("never", SafetyCopyMode::Never)]
        #[tokio::test]
        async fn selects_mode_from_stored_name(
            #[case] stored: &str,
            #[case] expected: SafetyCopyMode,
        ) {
            let repo = MemorySettings::new();
            repo.seed_raw(&SAFETY_COPIES_MODE, stored);

            let loaded = SafetyCopySettings::load(&repo).await.unwrap();

            assert_eq!(loaded.mode, expected);
        }

        #[tokio::test]
        async fn falls_back_to_keep_newest_keeping_numbers_when_mode_unknown() {
            let repo = MemorySettings::new();
            repo.seed_raw(&SAFETY_COPIES_MODE, "keep_forever");
            repo.seed_raw(&SAFETY_COPIES_KEEP_NEWEST, &KEEP.to_string());
            repo.seed_raw(&SAFETY_COPIES_DELETE_AFTER_DAYS, &DAYS.to_string());

            let loaded = SafetyCopySettings::load(&repo).await.unwrap();

            assert_eq!(
                loaded,
                SafetyCopySettings {
                    mode: SafetyCopyMode::KeepNewest,
                    keep_newest: KEEP,
                    delete_after_days: DAYS,
                }
            );
        }
    }

    mod save {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::delete_after_days(SafetyCopyMode::DeleteAfterDays)]
        #[case::never(SafetyCopyMode::Never)]
        #[case::keep_newest(SafetyCopyMode::KeepNewest)]
        #[tokio::test]
        async fn keeps_both_numbers_when_mode_switches(#[case] mode: SafetyCopyMode) {
            let repo = MemorySettings::new();
            let settings = SafetyCopySettings {
                mode,
                keep_newest: KEEP,
                delete_after_days: DAYS,
            };

            settings.save(&repo).await.unwrap();

            assert_eq!(SafetyCopySettings::load(&repo).await.unwrap(), settings);
        }

        #[tokio::test]
        async fn stores_numbers_clamped_into_bounds() {
            let repo = MemorySettings::new();
            SafetyCopySettings {
                mode: SafetyCopyMode::KeepNewest,
                keep_newest: 0,
                delete_after_days: u32::MAX,
            }
            .save(&repo)
            .await
            .unwrap();

            let stored = (
                repo.row(SAFETY_COPIES_KEEP_NEWEST.name())
                    .map(|row| row.value),
                repo.row(SAFETY_COPIES_DELETE_AFTER_DAYS.name())
                    .map(|row| row.value),
            );

            assert_eq!(
                stored,
                (
                    Some(MIN_SAFETY_COPIES_KEEP_NEWEST.to_string()),
                    Some(MAX_SAFETY_COPIES_DELETE_AFTER_DAYS.to_string())
                )
            );
        }
    }

    mod retention {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::keep_newest(
            SafetyCopyMode::KeepNewest,
            SafetyRetention::KeepNewest(MIN_SAFETY_COPIES_KEEP_NEWEST)
        )]
        #[case::delete_after_days(
            SafetyCopyMode::DeleteAfterDays,
            SafetyRetention::DeleteAfterDays(MAX_SAFETY_COPIES_DELETE_AFTER_DAYS)
        )]
        #[case::never(SafetyCopyMode::Never, SafetyRetention::Never)]
        fn uses_mode_number_clamped_into_bounds(
            #[case] mode: SafetyCopyMode,
            #[case] expected: SafetyRetention,
        ) {
            let settings = SafetyCopySettings {
                mode,
                keep_newest: 0,
                delete_after_days: u32::MAX,
            };

            assert_eq!(settings.retention(), expected);
        }
    }
}
