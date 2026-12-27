use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::settings::core_settings::{
    PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN, PLATFORM_SIGN_OUT_PENDING,
};
use crate::settings::typed::{
    family_members, read_family_setting, reset_family_setting, write_family_setting,
};
use crate::{SettingsRepo, StorageError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingSignOut {
    pub platform: PlatformId,
    pub signed_out_at: OffsetDateTime,
}

pub async fn record_sign_out_intent(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
    signed_out_at: OffsetDateTime,
) -> Result<(), StorageError> {
    reset_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN,
        platform.as_str(),
    )
    .await?;
    move_sign_out_instant(settings, platform, signed_out_at).await
}

pub async fn move_sign_out_instant(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
    signed_out_at: OffsetDateTime,
) -> Result<(), StorageError> {
    write_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_PENDING,
        platform.as_str(),
        &Some(signed_out_at),
    )
    .await
}

pub async fn record_sign_out_credentials_forgotten(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<(), StorageError> {
    write_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN,
        platform.as_str(),
        &true,
    )
    .await
}

pub async fn sign_out_credentials_forgotten(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<bool, StorageError> {
    read_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN,
        platform.as_str(),
    )
    .await
}

pub async fn clear_sign_out_intent(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<(), StorageError> {
    reset_family_setting(settings, &PLATFORM_SIGN_OUT_PENDING, platform.as_str()).await?;
    reset_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN,
        platform.as_str(),
    )
    .await
    .map(drop)
}

pub async fn pending_sign_outs(
    settings: &dyn SettingsRepo,
) -> Result<Vec<PendingSignOut>, StorageError> {
    Ok(family_members(settings, &PLATFORM_SIGN_OUT_PENDING)
        .await?
        .into_iter()
        .filter_map(|(member, signed_out_at)| {
            Some(PendingSignOut {
                platform: PlatformId::from_canonical(&member)?,
                signed_out_at: signed_out_at?,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::test_support::MemorySettings;

    fn signed_out_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_796_292_000).unwrap()
    }

    fn later() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp_nanos(1_796_292_330_250_000_123).unwrap()
    }

    mod pending_sign_outs {
        use super::*;

        #[tokio::test]
        async fn lists_recorded_platforms_except_cleared() {
            let settings = MemorySettings::new();
            record_sign_out_intent(&settings, PlatformId::Twitch, signed_out_at())
                .await
                .unwrap();
            record_sign_out_intent(&settings, PlatformId::Kick, later())
                .await
                .unwrap();

            clear_sign_out_intent(&settings, PlatformId::Kick)
                .await
                .unwrap();

            assert_eq!(
                pending_sign_outs(&settings).await.unwrap(),
                vec![PendingSignOut {
                    platform: PlatformId::Twitch,
                    signed_out_at: signed_out_at(),
                }]
            );
        }

        #[tokio::test]
        async fn skips_member_naming_unknown_platform() {
            let settings = MemorySettings::new();
            settings
                .seed_family(
                    &PLATFORM_SIGN_OUT_PENDING,
                    "retired-platform",
                    &Some(signed_out_at()),
                )
                .unwrap();

            assert_eq!(pending_sign_outs(&settings).await.unwrap(), Vec::new());
        }

        #[rstest]
        #[case::bool_value("true")]
        #[case::empty_value("")]
        #[case::date_only("2026-12-03")]
        #[tokio::test]
        async fn skips_member_holding_no_instant(#[case] raw: &str) {
            let settings = MemorySettings::new();
            settings
                .seed_raw_family(&PLATFORM_SIGN_OUT_PENDING, PlatformId::Kick.as_str(), raw)
                .unwrap();

            assert_eq!(pending_sign_outs(&settings).await.unwrap(), Vec::new());
        }
    }

    mod move_sign_out_instant {
        use super::*;

        #[tokio::test]
        async fn replaces_recorded_instant() {
            let settings = MemorySettings::new();
            record_sign_out_intent(&settings, PlatformId::YouTube, signed_out_at())
                .await
                .unwrap();

            move_sign_out_instant(&settings, PlatformId::YouTube, later())
                .await
                .unwrap();

            assert_eq!(
                pending_sign_outs(&settings).await.unwrap(),
                vec![PendingSignOut {
                    platform: PlatformId::YouTube,
                    signed_out_at: later(),
                }]
            );
        }

        #[tokio::test]
        async fn keeps_progress_mark() {
            let settings = MemorySettings::new();
            record_sign_out_intent(&settings, PlatformId::YouTube, signed_out_at())
                .await
                .unwrap();
            record_sign_out_credentials_forgotten(&settings, PlatformId::YouTube)
                .await
                .unwrap();

            move_sign_out_instant(&settings, PlatformId::YouTube, later())
                .await
                .unwrap();

            assert!(
                sign_out_credentials_forgotten(&settings, PlatformId::YouTube)
                    .await
                    .unwrap()
            );
        }
    }

    mod record_sign_out_intent {
        use super::*;

        #[tokio::test]
        async fn resets_earlier_progress_mark() {
            let settings = MemorySettings::new();
            record_sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                .await
                .unwrap();

            record_sign_out_intent(&settings, PlatformId::Twitch, signed_out_at())
                .await
                .unwrap();

            assert!(
                !sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                    .await
                    .unwrap()
            );
        }
    }

    mod clear_sign_out_intent {
        use super::*;

        #[tokio::test]
        async fn clears_progress_mark() {
            let settings = MemorySettings::new();
            record_sign_out_intent(&settings, PlatformId::Twitch, signed_out_at())
                .await
                .unwrap();
            record_sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                .await
                .unwrap();

            clear_sign_out_intent(&settings, PlatformId::Twitch)
                .await
                .unwrap();

            assert!(
                !sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                    .await
                    .unwrap()
            );
        }
    }

    mod sign_out_credentials_forgotten {
        use super::*;

        #[tokio::test]
        async fn is_false_for_platform_not_marked() {
            let settings = MemorySettings::new();
            for platform in [PlatformId::Twitch, PlatformId::Kick] {
                record_sign_out_intent(&settings, platform, signed_out_at())
                    .await
                    .unwrap();
            }
            record_sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                .await
                .unwrap();

            assert!(
                !sign_out_credentials_forgotten(&settings, PlatformId::Kick)
                    .await
                    .unwrap()
            );
        }
    }
}
