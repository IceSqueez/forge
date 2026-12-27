use std::time::Duration;

use forge_platform_core::{
    BanListScope, CatalogLabel, ChatEchoBounds, ChatLimits, ConnectionAffordance,
    ConnectionStripMark, IntegrationCatalogGroup, IntegrationCategory, IntegrationDeclaration,
    IntegrationIdentity, IntegrationNotice, IntegrationTint, NoticeKind, NoticeSegment,
    NoticeSurface, SignInRoute, SignInTexts, TileMark,
};
use forge_types::{IntegrationId, PlatformId};

use crate::account::policy_links::{FORGE_PRIVACY_POLICY_URL, YOUTUBE_TERMS_OF_SERVICE_URL};
use crate::vocabulary::messages::{
    CONSENT_JOINER, CONSENT_PREFIX, CONSENT_PRIVACY_LINK, CONSENT_SUFFIX, CONSENT_TERMS_LINK,
    SIGN_IN_CREDENTIALS_MISSING, SIGN_IN_DESCRIPTION,
};

pub const YOUTUBE_INTEGRATION: IntegrationDeclaration = IntegrationDeclaration {
    id: IntegrationId::from_static(crate::vocabulary::INTEGRATION_ID),
    brand_name: "YouTube",
    category: IntegrationCategory::STREAMING,
    description_key: "integration_youtube_description",
    connection: ConnectionAffordance::Connectable,
    sign_in: SignInRoute::ChatPlatform(PlatformId::YouTube),
    identity: IntegrationIdentity {
        icon: "broadcast",
        monogram: "Y",
        tile_mark: TileMark::Monogram,
        accent: IntegrationTint::PlatformBrand(PlatformId::YouTube),
        hero_tint: IntegrationTint::Danger,
    },
    catalog_group: IntegrationCatalogGroup {
        label: CatalogLabel::Brand("YouTube"),
        filter_label: CatalogLabel::Brand("YouTube"),
        step_tint: IntegrationTint::PlatformBrand(PlatformId::YouTube),
        trigger_tint: IntegrationTint::PlatformBrand(PlatformId::YouTube),
    },
    connection_strip: Some(ConnectionStripMark {
        label: "YouTube",
        dot_tint: IntegrationTint::PlatformBrand(PlatformId::YouTube),
    }),
    sign_in_texts: Some(SignInTexts {
        description: SIGN_IN_DESCRIPTION,
        credentials_missing: SIGN_IN_CREDENTIALS_MISSING,
    }),
    notices: &[IntegrationNotice {
        kind: NoticeKind::Disclosure,
        surfaces: &[NoticeSurface::Detail, NoticeSurface::SignIn],
        headline: None,
        summary: None,
        body: &[
            NoticeSegment::Text(CONSENT_PREFIX),
            NoticeSegment::Link {
                label: CONSENT_TERMS_LINK,
                url: YOUTUBE_TERMS_OF_SERVICE_URL,
            },
            NoticeSegment::Text(CONSENT_JOINER),
            NoticeSegment::Link {
                label: CONSENT_PRIVACY_LINK,
                url: FORGE_PRIVACY_POLICY_URL,
            },
            NoticeSegment::Text(CONSENT_SUFFIX),
        ],
    }],
};

const MAX_CHAT_MESSAGE_CHARS: usize = 200;

const CHAT_ECHO_BOUND: Duration = Duration::from_secs(145);

pub const YOUTUBE_CHAT_LIMITS: ChatLimits = ChatLimits {
    max_message_chars: MAX_CHAT_MESSAGE_CHARS,
    replies_to_messages: false,
    follow_lookup: true,
    ban_list: BanListScope::SeenByForge,
    echo: ChatEchoBounds::over_gateway(CHAT_ECHO_BOUND),
};
