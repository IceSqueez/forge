use std::time::Duration;

use forge_platform_core::{
    BanListScope, BotSendEcho, CatalogLabel, ChatEchoBounds, ChatLimits, ConnectionAffordance,
    ConnectionStripMark, IntegrationCatalogGroup, IntegrationCategory, IntegrationDeclaration,
    IntegrationIdentity, IntegrationNotice, IntegrationTint, NoticeKind, NoticeSegment,
    NoticeSurface, SignInGrant, SignInRoute, SignInTexts, TileMark,
};
use forge_types::{IntegrationId, PlatformId};

use crate::vocabulary::messages::{
    HYBRID_TRANSPORT_HEADLINE, KICK_COMMUNITY_NOTE, SIGN_IN_CREDENTIALS_MISSING,
    SIGN_IN_DESCRIPTION, UNOFFICIAL_CHAT_NOTICE, UNOFFICIAL_CHAT_NOTICE_SUMMARY,
};

pub const KICK_INTEGRATION: IntegrationDeclaration = IntegrationDeclaration {
    id: IntegrationId::from_static(crate::vocabulary::INTEGRATION_ID),
    brand_name: "Kick",
    category: IntegrationCategory::STREAMING,
    description_key: "integration_kick_description",
    connection: ConnectionAffordance::Connectable,
    sign_in: SignInRoute::ChatPlatform(PlatformId::Kick, SignInGrant::Loopback),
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
    sign_in_texts: Some(SignInTexts {
        description: SIGN_IN_DESCRIPTION,
        credentials_missing: SIGN_IN_CREDENTIALS_MISSING,
    }),
    notices: &[
        IntegrationNotice {
            kind: NoticeKind::Warning,
            surfaces: &[NoticeSurface::Detail],
            headline: None,
            summary: Some(UNOFFICIAL_CHAT_NOTICE_SUMMARY),
            body: &[NoticeSegment::Text(UNOFFICIAL_CHAT_NOTICE)],
        },
        IntegrationNotice {
            kind: NoticeKind::Warning,
            surfaces: &[NoticeSurface::SignIn],
            headline: Some(HYBRID_TRANSPORT_HEADLINE),
            summary: None,
            body: &[NoticeSegment::Text(KICK_COMMUNITY_NOTE)],
        },
    ],
};

const MAX_CHAT_MESSAGE_CHARS: usize = 500;

const CHAT_ECHO_BOUND: Duration = Duration::from_secs(105);

pub const KICK_CHAT_LIMITS: ChatLimits = ChatLimits {
    max_message_chars: MAX_CHAT_MESSAGE_CHARS,
    replies_to_messages: false,
    follow_lookup: false,
    ban_list: BanListScope::SeenByForge,
    echo: ChatEchoBounds::over_gateway(CHAT_ECHO_BOUND)
        .echoing_bot_sends_as(BotSendEcho::BotOrStreamerAccount),
};

#[cfg(test)]
mod tests {
    use forge_types::MessageCode;

    use super::*;

    #[test]
    fn sign_in_describes_the_flow_and_explains_missing_client_configuration() {
        assert_eq!(
            KICK_INTEGRATION.sign_in_texts,
            Some(SignInTexts {
                description: SIGN_IN_DESCRIPTION,
                credentials_missing: SIGN_IN_CREDENTIALS_MISSING,
            })
        );
    }

    fn notice_bodies_on(surface: NoticeSurface) -> Vec<MessageCode> {
        KICK_INTEGRATION
            .notices
            .iter()
            .filter(|notice| notice.applies_to(surface))
            .flat_map(|notice| notice.body)
            .filter_map(|segment| match segment {
                NoticeSegment::Text(code) => Some(code.clone()),
                NoticeSegment::Link { .. } => None,
            })
            .collect()
    }

    #[test]
    fn the_unofficial_chat_notice_stays_on_detail_and_the_transport_note_on_sign_in() {
        assert_eq!(
            (
                notice_bodies_on(NoticeSurface::Detail),
                notice_bodies_on(NoticeSurface::SignIn)
            ),
            (vec![UNOFFICIAL_CHAT_NOTICE], vec![KICK_COMMUNITY_NOTE])
        );
    }

    #[test]
    fn the_sign_in_transport_note_is_headed_as_the_hybrid_transport() {
        let headlines: Vec<Option<MessageCode>> = KICK_INTEGRATION
            .notices
            .iter()
            .filter(|notice| notice.applies_to(NoticeSurface::SignIn))
            .map(|notice| notice.headline.clone())
            .collect();

        assert_eq!(headlines, vec![Some(HYBRID_TRANSPORT_HEADLINE)]);
    }
}
