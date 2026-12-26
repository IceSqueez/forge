use std::time::Duration;

use forge_platform_core::{
    BanListScope, CatalogLabel, ChatEchoBounds, ChatLimits, ConnectionAffordance,
    ConnectionStripMark, IntegrationCatalogGroup, IntegrationCategory, IntegrationDeclaration,
    IntegrationIdentity, IntegrationNotice, IntegrationTint, NoticeSegment, NoticeSurface,
    SignInRoute, TileMark,
};
use forge_types::{IntegrationId, PlatformId};

use crate::vocabulary::messages::{UNOFFICIAL_CHAT_NOTICE, UNOFFICIAL_CHAT_NOTICE_SUMMARY};

pub const KICK_INTEGRATION: IntegrationDeclaration = IntegrationDeclaration {
    id: IntegrationId::from_static(crate::vocabulary::INTEGRATION_ID),
    brand_name: "Kick",
    category: IntegrationCategory::STREAMING,
    description_key: "integration_kick_description",
    connection: ConnectionAffordance::Connectable,
    sign_in: SignInRoute::ChatPlatform(PlatformId::Kick),
    identity: IntegrationIdentity {
        icon: "broadcast",
        monogram: "K",
        tile_mark: TileMark::Monogram,
        accent: IntegrationTint::PlatformBrand(PlatformId::Kick),
        hero_tint: IntegrationTint::Info,
    },
    catalog_group: IntegrationCatalogGroup {
        label: CatalogLabel::Brand("Kick"),
        filter_label: CatalogLabel::Brand("Kick"),
        step_tint: IntegrationTint::PlatformBrand(PlatformId::Kick),
        trigger_tint: IntegrationTint::PlatformBrand(PlatformId::Kick),
    },
    connection_strip: Some(ConnectionStripMark {
        label: "Kick",
        dot_tint: IntegrationTint::PlatformBrand(PlatformId::Kick),
    }),
    sign_in_texts: None,
    notices: &[IntegrationNotice {
        surfaces: &[NoticeSurface::Detail],
        headline: None,
        summary: Some(UNOFFICIAL_CHAT_NOTICE_SUMMARY),
        body: &[NoticeSegment::Text(UNOFFICIAL_CHAT_NOTICE)],
    }],
};

const MAX_CHAT_MESSAGE_CHARS: usize = 500;

const CHAT_ECHO_BOUND: Duration = Duration::from_secs(105);

pub const KICK_CHAT_LIMITS: ChatLimits = ChatLimits {
    max_message_chars: MAX_CHAT_MESSAGE_CHARS,
    replies_to_messages: false,
    follow_lookup: false,
    ban_list: BanListScope::SeenByForge,
    echo: ChatEchoBounds::over_gateway(CHAT_ECHO_BOUND),
};
