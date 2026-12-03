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
    use super::*;
    use crate::test_support::MemorySettings;

    fn signed_out_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_796_292_000).unwrap()
    }

    fn later() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp_nanos(1_796_292_330_250_000_123).unwrap()
    }

    #[tokio::test]
    async fn pending_sign_outs_lists_recorded_platforms_with_their_instant_until_cleared() {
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
    async fn moving_the_sign_out_instant_replaces_the_recorded_one() {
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
    async fn moving_the_sign_out_instant_keeps_the_progress_mark() {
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

    #[tokio::test]
    async fn pending_sign_outs_skip_members_that_name_no_platform_or_hold_no_instant() {
        let settings = MemorySettings::new();
        settings
            .seed_family(
                &PLATFORM_SIGN_OUT_PENDING,
                "retired-platform",
                &Some(signed_out_at()),
            )
            .unwrap();
        for (platform, raw) in [
            (PlatformId::YouTube, "true"),
            (PlatformId::Twitch, ""),
            (PlatformId::Kick, "2026-12-03"),
        ] {
            settings
                .seed_raw_family(&PLATFORM_SIGN_OUT_PENDING, platform.as_str(), raw)
                .unwrap();
        }

        assert_eq!(pending_sign_outs(&settings).await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_new_sign_out_intent_resets_the_progress_mark_of_an_earlier_one() {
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

    #[tokio::test]
    async fn clearing_a_sign_out_intent_clears_its_progress_mark_too() {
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

        assert_eq!(
            (
                pending_sign_outs(&settings).await.unwrap(),
                sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
                    .await
                    .unwrap()
            ),
            (Vec::new(), false)
        );
    }

    #[tokio::test]
    async fn the_progress_mark_is_unset_for_every_platform_it_was_not_recorded_for() {
        let settings = MemorySettings::new();
        for platform in [PlatformId::Twitch, PlatformId::Kick] {
            record_sign_out_intent(&settings, platform, signed_out_at())
                .await
                .unwrap();
        }
        record_sign_out_credentials_forgotten(&settings, PlatformId::Twitch)
            .await
            .unwrap();

        let mut marks = Vec::new();
        for platform in [PlatformId::Twitch, PlatformId::Kick] {
            marks.push(
                sign_out_credentials_forgotten(&settings, platform)
                    .await
                    .unwrap(),
            );
        }

        assert_eq!(marks, vec![true, false]);
    }
}
