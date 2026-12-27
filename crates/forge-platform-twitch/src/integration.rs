use crate::vocabulary::PLATFORM_ID;
use std::time::Duration;

use forge_platform_core::{
    BanListScope, CatalogLabel, ChatEchoBounds, ChatLimits, ConnectionAffordance,
    ConnectionStripMark, IntegrationCatalogGroup, IntegrationCategory, IntegrationDeclaration,
    IntegrationIdentity, IntegrationTint, SignInGrant, SignInRoute, SignInTexts, TileMark,
};
use forge_types::{IntegrationId, PlatformId};

use crate::vocabulary::messages::{CREDENTIALS_MISSING, SIGN_IN_DESCRIPTION};

pub const TWITCH_INTEGRATION: IntegrationDeclaration = IntegrationDeclaration {
    id: IntegrationId::from_static(PLATFORM_ID),
    brand_name: "Twitch",
    category: IntegrationCategory::STREAMING,
    description_key: "integration_twitch_description",
    connection: ConnectionAffordance::Connectable,
    sign_in: SignInRoute::ChatPlatform(PlatformId::Twitch, SignInGrant::DeviceCode),
    identity: IntegrationIdentity {
        icon: "broadcast",
        monogram: "T",
        tile_mark: TileMark::Monogram,
        accent: IntegrationTint::PlatformBrand(PlatformId::Twitch),
        hero_tint: IntegrationTint::ThemeBrand,
    },
    catalog_group: IntegrationCatalogGroup {
        label: CatalogLabel::Brand("Twitch"),
        filter_label: CatalogLabel::Brand("Twitch"),
        step_tint: IntegrationTint::ThemeBrand,
        trigger_tint: IntegrationTint::PlatformBrand(PlatformId::Twitch),
    },
    connection_strip: Some(ConnectionStripMark {
        label: "Twitch",
        dot_tint: IntegrationTint::PlatformBrand(PlatformId::Twitch),
    }),
    sign_in_texts: Some(SignInTexts {
        description: SIGN_IN_DESCRIPTION,
        credentials_missing: CREDENTIALS_MISSING,
    }),
    notices: &[],
};

const CHAT_ECHO_BOUND: Duration = Duration::from_secs(30);

pub const TWITCH_CHAT_LIMITS: ChatLimits = ChatLimits {
    max_message_chars: crate::chat::MAX_MESSAGE_LEN,
    replies_to_messages: true,
    follow_lookup: true,
    ban_list: BanListScope::WholeChannel,
    echo: ChatEchoBounds::over_gateway(CHAT_ECHO_BOUND),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_describes_the_device_flow_and_explains_missing_client_configuration() {
        assert_eq!(
            TWITCH_INTEGRATION.sign_in_texts,
            Some(SignInTexts {
                description: SIGN_IN_DESCRIPTION,
                credentials_missing: CREDENTIALS_MISSING,
            })
        );
    }
}
