use std::time::Duration;

use forge_platform_core::{
    BanListScope, CatalogLabel, ChatEchoBounds, ChatLimits, ConnectionAffordance,
    ConnectionStripMark, IntegrationCatalogGroup, IntegrationCategory, IntegrationDeclaration,
    IntegrationIdentity, IntegrationNotice, IntegrationTint, NoticeKind, NoticeSegment,
    NoticeSurface, SignInGrant, SignInRoute, SignInTexts, TileMark,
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
    sign_in: SignInRoute::ChatPlatform(PlatformId::YouTube, SignInGrant::Loopback),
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

#[cfg(test)]
mod tests {
    use forge_types::MessageCode;
    use rstest::rstest;

    use super::*;

    fn consent_notice() -> &'static IntegrationNotice {
        match YOUTUBE_INTEGRATION.notices {
            [notice] => notice,
            other => panic!("expected the consent notice alone, found {other:?}"),
        }
    }

    mod sign_in_texts {
        use super::*;

        #[test]
        fn use_flow_description_and_missing_credentials_text() {
            assert_eq!(
                YOUTUBE_INTEGRATION.sign_in_texts,
                Some(SignInTexts {
                    description: SIGN_IN_DESCRIPTION,
                    credentials_missing: SIGN_IN_CREDENTIALS_MISSING,
                })
            );
        }
    }

    mod consent_notice {
        use super::*;

        #[rstest]
        #[case::sign_in(NoticeSurface::SignIn)]
        #[case::detail(NoticeSurface::Detail)]
        fn applies_to_surface(#[case] surface: NoticeSurface) {
            assert!(consent_notice().applies_to(surface));
        }

        #[test]
        fn renders_as_disclosure() {
            assert_eq!(consent_notice().kind, NoticeKind::Disclosure);
        }

        #[test]
        fn links_terms_to_youtube_and_privacy_policy_to_forge() {
            let links: Vec<(MessageCode, &str)> = consent_notice()
                .body
                .iter()
                .filter_map(|segment| match segment {
                    NoticeSegment::Link { label, url } => Some((label.clone(), *url)),
                    NoticeSegment::Text(_) => None,
                })
                .collect();

            assert_eq!(
                links,
                vec![
                    (CONSENT_TERMS_LINK, YOUTUBE_TERMS_OF_SERVICE_URL),
                    (CONSENT_PRIVACY_LINK, FORGE_PRIVACY_POLICY_URL),
                ]
            );
        }
    }
}
