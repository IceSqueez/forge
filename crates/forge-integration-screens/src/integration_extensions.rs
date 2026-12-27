use forge_types::IntegrationId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailExtension {
    TwitchBotSection,
    ObsSettingsModal,
    VTubeConnectForm,
}

fn registered_extensions() -> [(IntegrationId, DetailExtension); 3] {
    [
        (
            forge_platform_twitch::TWITCH_INTEGRATION.id,
            DetailExtension::TwitchBotSection,
        ),
        (
            forge_obs::OBS_INTEGRATION.id,
            DetailExtension::ObsSettingsModal,
        ),
        (
            forge_vtube::VTUBE_INTEGRATION.id,
            DetailExtension::VTubeConnectForm,
        ),
    ]
}

pub(crate) fn has_extension(id: &IntegrationId, extension: DetailExtension) -> bool {
    registered_extensions()
        .iter()
        .any(|(owner, registered)| owner == id && *registered == extension)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::twitch_bot_section(forge_platform_twitch::TWITCH_INTEGRATION.id, DetailExtension::TwitchBotSection)]
    #[case::obs_settings_modal(forge_obs::OBS_INTEGRATION.id, DetailExtension::ObsSettingsModal)]
    #[case::vtube_connect_form(forge_vtube::VTUBE_INTEGRATION.id, DetailExtension::VTubeConnectForm)]
    fn extension_is_registered_for_its_integration(
        #[case] integration: IntegrationId,
        #[case] extension: DetailExtension,
    ) {
        assert!(has_extension(&integration, extension));
    }

    #[rstest]
    #[case::twitch_bot_section_on_obs(forge_obs::OBS_INTEGRATION.id, DetailExtension::TwitchBotSection)]
    #[case::obs_settings_modal_on_vtube(forge_vtube::VTUBE_INTEGRATION.id, DetailExtension::ObsSettingsModal)]
    #[case::vtube_connect_form_on_obs(forge_obs::OBS_INTEGRATION.id, DetailExtension::VTubeConnectForm)]
    fn extension_is_absent_from_other_integrations(
        #[case] integration: IntegrationId,
        #[case] extension: DetailExtension,
    ) {
        assert!(!has_extension(&integration, extension));
    }
}
