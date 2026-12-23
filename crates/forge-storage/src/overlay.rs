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

    async fn restore(&self, definition: &OverlayDefinition) -> Result<(), StorageError>;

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

    #[test]
    fn a_name_opening_with_the_token_prefix_in_any_case_or_padding_is_token_shaped() {
        for shaped in [
            "fgo_",
            "fgo_b8f1c07a4e2d9a6b",
            "FGO_B8F1C07A",
            "Fgo_mixed",
            "  fgo_padded  ",
            "\tfgo_tabbed\n",
        ] {
            assert!(is_token_shaped(shaped), "{shaped:?} was not refused");
        }
    }

    #[test]
    fn a_name_that_only_resembles_the_token_prefix_is_not_token_shaped() {
        for plain in [
            "",
            "   ",
            "fgo",
            "fgo-alert",
            "fgo alert",
            "fg_bearer",
            "xfgo_alert",
            "alert fgo_box",
            "fgo\u{0416}",
            "\u{0416}fgo_",
        ] {
            assert!(!is_token_shaped(plain), "{plain:?} was refused");
        }
    }

    #[test]
    fn debug_output_never_carries_the_overlay_credential() {
        let credential = OverlayCredential::new(TOKEN);

        assert!(
            !format!("{credential:?}").contains(TOKEN),
            "credential leaked from its own Debug"
        );
        assert!(
            !format!("{:?}", definition()).contains(TOKEN),
            "credential leaked through the definition Debug"
        );
    }
}
