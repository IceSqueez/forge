use forge_types::IntegrationId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailExtension {
    TwitchBotSection,
    ObsSettingsModal,
}

fn registered_extensions() -> [(IntegrationId, DetailExtension); 2] {
    [
        (
            forge_platform_twitch::TWITCH_INTEGRATION.id,
            DetailExtension::TwitchBotSection,
        ),
        (
            forge_obs::OBS_INTEGRATION.id,
            DetailExtension::ObsSettingsModal,
        ),
    ]
}

pub(crate) fn has_extension(id: &IntegrationId, extension: DetailExtension) -> bool {
    registered_extensions()
        .iter()
        .any(|(owner, registered)| owner == id && *registered == extension)
}
