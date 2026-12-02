use forge_types::PlatformId;

use crate::settings::core_settings::{
    PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN, PLATFORM_SIGN_OUT_PENDING,
};
use crate::settings::typed::{
    family_members, read_family_setting, reset_family_setting, write_family_setting,
};
use crate::{SettingsRepo, StorageError};

pub async fn record_sign_out_intent(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<(), StorageError> {
    reset_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_CREDENTIALS_FORGOTTEN,
        platform.as_str(),
    )
    .await?;
    write_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_PENDING,
        platform.as_str(),
        &true,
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
) -> Result<Vec<PlatformId>, StorageError> {
    Ok(family_members(settings, &PLATFORM_SIGN_OUT_PENDING)
        .await?
        .into_iter()
        .filter(|(_, pending)| *pending)
        .filter_map(|(member, _)| PlatformId::from_canonical(&member))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::MemorySettings;

    #[tokio::test]
    async fn pending_sign_outs_lists_recorded_platforms_until_cleared() {
        let settings = MemorySettings::new();
        record_sign_out_intent(&settings, PlatformId::Twitch)
            .await
            .unwrap();
        record_sign_out_intent(&settings, PlatformId::Kick)
            .await
            .unwrap();

        clear_sign_out_intent(&settings, PlatformId::Kick)
            .await
            .unwrap();

        assert_eq!(
            pending_sign_outs(&settings).await.unwrap(),
            vec![PlatformId::Twitch]
        );
    }

    #[tokio::test]
    async fn pending_sign_outs_skip_members_that_name_no_platform_or_are_not_set() {
        let settings = MemorySettings::new();
        settings
            .seed_family(&PLATFORM_SIGN_OUT_PENDING, "retired-platform", &true)
            .unwrap();
        settings
            .seed_family(
                &PLATFORM_SIGN_OUT_PENDING,
                PlatformId::YouTube.as_str(),
                &false,
            )
            .unwrap();

        assert_eq!(pending_sign_outs(&settings).await.unwrap(), Vec::new());
    }
}
