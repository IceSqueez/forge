use std::collections::BTreeMap;

use async_trait::async_trait;
use forge_types::OverlayCredential;
use forge_types::Variant;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::StorageError;

pub const OVERLAY_TOKEN_PREFIX: &str = "fgo_";

pub fn is_token_shaped(candidate: &str) -> bool {
    candidate
        .trim()
        .get(..OVERLAY_TOKEN_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(OVERLAY_TOKEN_PREFIX))
}

pub type OverlayConfig = BTreeMap<String, Variant>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OverlayId(String);

impl OverlayId {
    pub fn new(slug: impl Into<String>) -> Self {
        Self(slug.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for OverlayId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayDefinition {
    pub id: OverlayId,
    pub display_name: String,
    pub kind_id: String,
    pub enabled: bool,
    pub position: i64,
    pub config: OverlayConfig,
    pub config_schema_version: u32,
    pub generator_version: u32,
    pub source_overrides: Vec<String>,
    pub credential: OverlayCredential,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewOverlay {
    pub id: OverlayId,
    pub display_name: String,
    pub kind_id: String,
    pub enabled: bool,
    pub position: Option<i64>,
    pub config: OverlayConfig,
    pub config_schema_version: u32,
    pub source_overrides: Vec<String>,
}

pub(crate) fn overlay_slug(input: &str) -> String {
    let mut slug = String::new();
    let mut prev_hyphen = true;

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else if !prev_hyphen {
            slug.push('-');
            prev_hyphen = true;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }

    if slug.is_empty() {
        "overlay".to_string()
    } else {
        slug
    }
}

pub fn unique_overlay_id(base: &str, is_taken: impl Fn(&OverlayId) -> bool) -> OverlayId {
    let base_slug = overlay_slug(base);
    let mut candidate = OverlayId::new(base_slug.as_str());
    let mut suffix: u32 = 1;
    while is_taken(&candidate) {
        suffix += 1;
        candidate = OverlayId::new(format!("{base_slug}-{suffix}"));
    }
    candidate
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait OverlayRepo: Send + Sync {
    async fn list(&self) -> Result<Vec<OverlayDefinition>, StorageError>;

    async fn get(&self, id: &OverlayId) -> Result<Option<OverlayDefinition>, StorageError>;

    async fn get_by_credential(
        &self,
        credential: &OverlayCredential,
    ) -> Result<Option<OverlayDefinition>, StorageError>;

    async fn create(
        &self,
        display_name: &str,
        kind_id: &str,
        config_schema_version: u32,
    ) -> Result<OverlayDefinition, StorageError>;

    async fn reissue_all_credentials(&self) -> Result<Vec<OverlayId>, StorageError>;

    async fn save(&self, definition: &OverlayDefinition) -> Result<(), StorageError>;

    async fn update_config(
        &self,
        id: &OverlayId,
        config: &OverlayConfig,
    ) -> Result<bool, StorageError> {
        let Some(mut definition) = self.get(id).await? else {
            return Ok(false);
        };
        definition.config = config.clone();
        self.save(&definition).await?;
        Ok(true)
    }

    async fn rename(&self, id: &OverlayId, display_name: &str) -> Result<bool, StorageError> {
        let Some(mut definition) = self.get(id).await? else {
            return Ok(false);
        };
        display_name.clone_into(&mut definition.display_name);
        self.save(&definition).await?;
        Ok(true)
    }

    async fn set_enabled(&self, id: &OverlayId, enabled: bool) -> Result<bool, StorageError>;

    async fn delete(&self, id: &OverlayId) -> Result<bool, StorageError>;

    async fn get_retained_content(
        &self,
        id: &OverlayId,
    ) -> Result<Option<OverlayConfig>, StorageError>;

    async fn set_retained_content(
        &self,
        id: &OverlayId,
        content: &OverlayConfig,
    ) -> Result<(), StorageError>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const TOKEN: &str = "b8f1c07a4e2d9a6b5c4d3e2f1a0b9c8d";

    fn definition() -> OverlayDefinition {
        OverlayDefinition {
            id: OverlayId::new("alert-box"),
            display_name: "Alert Box".to_owned(),
            kind_id: "forge.chat".to_owned(),
            enabled: true,
            position: 0,
            config: OverlayConfig::new(),
            config_schema_version: 1,
            generator_version: 0,
            source_overrides: Vec::new(),
            credential: OverlayCredential::new(TOKEN),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    mod is_token_shaped {
        use super::*;

        #[rstest]
        #[case::bare_prefix("fgo_")]
        #[case::lower("fgo_b8f1c07a4e2d9a6b")]
        #[case::upper("FGO_B8F1C07A")]
        #[case::mixed("Fgo_mixed")]
        #[case::padded("  fgo_padded  ")]
        #[case::tabbed("\tfgo_tabbed\n")]
        fn accepts_prefixed_name(#[case] name: &str) {
            assert!(is_token_shaped(name));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::no_separator("fgo")]
        #[case::hyphen_separator("fgo-alert")]
        #[case::space_separator("fgo alert")]
        #[case::shorter_prefix("fg_bearer")]
        #[case::leading_letter("xfgo_alert")]
        #[case::prefix_mid_name("alert fgo_box")]
        #[case::cyrillic_after_prefix("fgo\u{0416}")]
        #[case::cyrillic_before_prefix("\u{0416}fgo_")]
        fn rejects_lookalike_name(#[case] name: &str) {
            assert!(!is_token_shaped(name));
        }
    }

    mod overlay_slug {
        use super::*;

        #[rstest]
        #[case::spaced("Alert Box", "alert-box")]
        #[case::upper_case("UPPER Case", "upper-case")]
        #[case::padded_punctuation("  Chat   Overlay!!  ", "chat-overlay")]
        #[case::hyphenated("a-b", "a-b")]
        #[case::mixed_script("Hello Мир", "hello")]
        fn derives_slug_from_display_name(#[case] name: &str, #[case] slug: &str) {
            assert_eq!(super::super::overlay_slug(name), slug);
        }

        #[rstest]
        #[case::cyrillic("Привіт Світ")]
        #[case::punctuation("!!!")]
        #[case::empty("")]
        fn falls_back_to_overlay_without_ascii_alphanumerics(#[case] name: &str) {
            assert_eq!(super::super::overlay_slug(name), "overlay");
        }
    }

    mod unique_overlay_id {
        use super::*;

        #[rstest]
        #[case::free(&[], "alert-box")]
        #[case::base_taken(&["alert-box"], "alert-box-2")]
        #[case::second_taken(&["alert-box", "alert-box-2"], "alert-box-3")]
        #[case::freed_suffix(&["alert-box", "alert-box-3"], "alert-box-2")]
        fn takes_first_free_numeric_suffix(#[case] taken: &[&str], #[case] expected: &str) {
            let id = super::super::unique_overlay_id("Alert Box", |candidate| {
                taken.contains(&candidate.as_str())
            });

            assert_eq!(id.as_str(), expected);
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn credential_omits_token() {
            assert!(!format!("{:?}", OverlayCredential::new(TOKEN)).contains(TOKEN));
        }

        #[test]
        fn definition_omits_token() {
            assert!(!format!("{:?}", definition()).contains(TOKEN));
        }
    }
}
