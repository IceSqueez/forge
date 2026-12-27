use forge_types::{IntegrationId, MessageCode, PlatformId};

use crate::integration_notice::{IntegrationNotice, NoticeSurface};

use crate::chat_echo_bounds::ChatEchoBounds;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IntegrationCategory {
    key: &'static str,
    label_key: &'static str,
    blurb_key: &'static str,
}

impl IntegrationCategory {
    pub const STREAMING: Self = Self {
        key: "streaming",
        label_key: "integration_category_streaming",
        blurb_key: "integration_category_streaming_blurb",
    };
    pub const DONATIONS: Self = Self {
        key: "donations",
        label_key: "integration_category_donations",
        blurb_key: "integration_category_donations_blurb",
    };
    pub const APPS: Self = Self {
        key: "apps",
        label_key: "integration_category_apps",
        blurb_key: "integration_category_apps_blurb",
    };
    pub const COMMUNITY: Self = Self {
        key: "community",
        label_key: "integration_category_community",
        blurb_key: "integration_category_community_blurb",
    };
    pub const AUDIO: Self = Self {
        key: "audio",
        label_key: "integration_category_audio",
        blurb_key: "integration_category_audio_blurb",
    };
    pub const CONTROLS: Self = Self {
        key: "controls",
        label_key: "integration_category_controls",
        blurb_key: "integration_category_controls_blurb",
    };
    pub const TOOLS: Self = Self {
        key: "tools",
        label_key: "integration_category_tools",
        blurb_key: "integration_category_tools_blurb",
    };

    pub const DISPLAY_ORDER: &'static [Self] = &[
        Self::STREAMING,
        Self::DONATIONS,
        Self::APPS,
        Self::COMMUNITY,
        Self::AUDIO,
        Self::CONTROLS,
        Self::TOOLS,
    ];

    pub fn from_key(key: &str) -> Option<Self> {
        Self::DISPLAY_ORDER
            .iter()
            .copied()
            .find(|category| category.key == key)
    }

    pub const fn key(self) -> &'static str {
        self.key
    }

    pub const fn label_key(self) -> &'static str {
        self.label_key
    }

    pub const fn blurb_key(self) -> &'static str {
        self.blurb_key
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionAffordance {
    Connectable,
    Configured,
    Connectionless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInGrant {
    DeviceCode,
    Loopback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInRoute {
    ChatPlatform(PlatformId, SignInGrant),
    CredentialForm,
    NotNeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrationTint {
    PlatformBrand(PlatformId),
    ThemeBrand,
    AccentPinkLight,
    AccentTeal,
    AccentPeach,
    TextSecondary,
    Success,
    Warning,
    Danger,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileMark {
    Monogram,
    Glyph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrationIdentity {
    pub icon: &'static str,
    pub monogram: &'static str,
    pub tile_mark: TileMark,
    pub accent: IntegrationTint,
    pub hero_tint: IntegrationTint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInTexts {
    pub description: MessageCode,
    pub credentials_missing: MessageCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogLabel {
    Brand(&'static str),
    Localized(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrationCatalogGroup {
    pub label: CatalogLabel,
    pub filter_label: CatalogLabel,
    pub step_tint: IntegrationTint,
    pub trigger_tint: IntegrationTint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionStripMark {
    pub label: &'static str,
    pub dot_tint: IntegrationTint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BanListScope {
    WholeChannel,
    SeenByForge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatLimits {
    pub max_message_chars: usize,
    pub replies_to_messages: bool,
    pub follow_lookup: bool,
    pub ban_list: BanListScope,
    pub echo: ChatEchoBounds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationDeclaration {
    pub id: IntegrationId,
    pub brand_name: &'static str,
    pub category: IntegrationCategory,
    pub description_key: &'static str,
    pub connection: ConnectionAffordance,
    pub sign_in: SignInRoute,
    pub identity: IntegrationIdentity,
    pub catalog_group: IntegrationCatalogGroup,
    pub connection_strip: Option<ConnectionStripMark>,
    pub sign_in_texts: Option<SignInTexts>,
    pub notices: &'static [IntegrationNotice],
}

impl IntegrationDeclaration {
    pub const fn chat_platform(&self) -> Option<PlatformId> {
        match self.sign_in {
            SignInRoute::ChatPlatform(platform, _) => Some(platform),
            SignInRoute::CredentialForm | SignInRoute::NotNeeded => None,
        }
    }

    pub fn notices_on(&self, surface: NoticeSurface) -> impl Iterator<Item = &IntegrationNotice> {
        self.notices
            .iter()
            .filter(move |notice| notice.applies_to(surface))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const fn notice_reading(
        name: &'static str,
        surfaces: &'static [NoticeSurface],
    ) -> IntegrationNotice {
        IntegrationNotice {
            kind: crate::integration_notice::NoticeKind::Warning,
            surfaces,
            headline: Some(MessageCode::from_static("notice-test", name)),
            summary: None,
            body: &[],
        }
    }

    const MIXED_SURFACE_NOTICES: &[IntegrationNotice] = &[
        notice_reading("detail", &[NoticeSurface::Detail]),
        notice_reading("both", &[NoticeSurface::SignIn, NoticeSurface::Detail]),
        notice_reading("sign_in", &[NoticeSurface::SignIn]),
    ];

    fn declaring(notices: &'static [IntegrationNotice]) -> IntegrationDeclaration {
        IntegrationDeclaration {
            id: IntegrationId::from_static("notice-test"),
            brand_name: "Notice Test",
            category: IntegrationCategory::TOOLS,
            description_key: "notice_test_description",
            connection: ConnectionAffordance::Connectionless,
            sign_in: SignInRoute::NotNeeded,
            identity: IntegrationIdentity {
                icon: "plug",
                monogram: "N",
                tile_mark: TileMark::Monogram,
                accent: IntegrationTint::Info,
                hero_tint: IntegrationTint::Info,
            },
            catalog_group: IntegrationCatalogGroup {
                label: CatalogLabel::Brand("Notice Test"),
                filter_label: CatalogLabel::Brand("Notice Test"),
                step_tint: IntegrationTint::Info,
                trigger_tint: IntegrationTint::Info,
            },
            connection_strip: None,
            sign_in_texts: None,
            notices,
        }
    }

    fn shown_on(declaration: &IntegrationDeclaration, surface: NoticeSurface) -> Vec<String> {
        declaration
            .notices_on(surface)
            .filter_map(|notice| notice.headline.as_ref())
            .map(|headline| headline.name().to_owned())
            .collect()
    }

    mod notices_on {
        use super::*;

        #[rstest]
        #[case::detail(NoticeSurface::Detail, &["detail", "both"])]
        #[case::sign_in(NoticeSurface::SignIn, &["both", "sign_in"])]
        fn keeps_surface_notices_in_declared_order(
            #[case] surface: NoticeSurface,
            #[case] expected: &[&str],
        ) {
            let declaration = declaring(MIXED_SURFACE_NOTICES);

            assert_eq!(shown_on(&declaration, surface), expected);
        }
    }

    mod category_from_key {
        use super::*;

        #[test]
        fn resolves_every_displayed_category_from_its_own_key() {
            for category in IntegrationCategory::DISPLAY_ORDER {
                assert_eq!(
                    IntegrationCategory::from_key(category.key()),
                    Some(*category),
                    "{}",
                    category.key()
                );
            }
        }

        #[rstest]
        #[case::empty("")]
        #[case::capitalized("Streaming")]
        #[case::leading_space(" streaming")]
        #[case::trailing_space("streaming ")]
        #[case::longer_key("streaming_platforms")]
        #[case::similar_key("stream_apps")]
        #[case::conjoined_key("devices_and_input")]
        #[case::unknown_key("music")]
        fn returns_none_outside_category_set(#[case] key: &str) {
            assert_eq!(IntegrationCategory::from_key(key), None);
        }
    }
}
