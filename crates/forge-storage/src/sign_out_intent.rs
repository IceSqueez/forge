use forge_types::PlatformId;

use crate::settings::core_settings::PLATFORM_SIGN_OUT_PENDING;
use crate::settings::typed::{family_members, reset_family_setting, write_family_setting};
use crate::{SettingsRepo, StorageError};

pub async fn record_sign_out_intent(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<(), StorageError> {
    write_family_setting(
        settings,
        &PLATFORM_SIGN_OUT_PENDING,
        platform.as_str(),
        &true,
    )
    .await
}

pub async fn clear_sign_out_intent(
    settings: &dyn SettingsRepo,
    platform: PlatformId,
) -> Result<(), StorageError> {
    reset_family_setting(settings, &PLATFORM_SIGN_OUT_PENDING, platform.as_str())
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
