use async_trait::async_trait;
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanPageToken(String);

impl BanPageToken {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BanDuration {
    Permanent,
    Until(OffsetDateTime),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnbanRefusal {
    BannedOutsideForge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnbanAbility {
    Allowed,
    Refused(UnbanRefusal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanEntry {
    pub viewer_id: String,
    pub name: String,
    pub reason: Option<String>,
    pub moderator: Option<String>,
    pub created_at: Option<OffsetDateTime>,
    pub duration: BanDuration,
    pub unban: UnbanAbility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanPage {
    pub entries: Vec<BanEntry>,
    pub next: Option<BanPageToken>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BanListUnavailable {
    NotConnected,
    MissingScope,
    Transport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BanListOutcome {
    Page(BanPage),
    Unavailable(BanListUnavailable),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerRestriction {
    pub viewer_id: String,
    pub duration: BanDuration,
    pub unban: UnbanAbility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestrictionStatusOutcome {
    Restricted(Vec<ViewerRestriction>),
    Unavailable(BanListUnavailable),
}

pub fn distinct_viewer_ids(viewer_ids: &[String]) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    viewer_ids
        .iter()
        .map(|viewer_id| viewer_id.trim())
        .filter(|viewer_id| !viewer_id.is_empty() && seen.insert(*viewer_id))
        .collect()
}

#[async_trait]
pub trait BanListSource: Send + Sync {
    async fn list_bans(&self, after: Option<&BanPageToken>) -> BanListOutcome;

    async fn restriction_status(&self, viewer_ids: &[String]) -> RestrictionStatusOutcome;
}

#[cfg(test)]
mod tests {
    mod distinct_viewer_ids {
        use super::super::distinct_viewer_ids;

        fn ids(raw: &[&str]) -> Vec<String> {
            raw.iter().map(|id| (*id).to_owned()).collect()
        }

        #[test]
        fn trims_surrounding_whitespace() {
            assert_eq!(distinct_viewer_ids(&ids(&[" a ", "\tb\n"])), ["a", "b"]);
        }

        #[test]
        fn drops_blank_ids() {
            assert_eq!(distinct_viewer_ids(&ids(&["", "  ", "c"])), ["c"]);
        }

        #[test]
        fn keeps_first_sighting_order_when_deduplicating() {
            assert_eq!(
                distinct_viewer_ids(&ids(&["b", "a", " b ", "a", "c"])),
                ["b", "a", "c"]
            );
        }

        #[test]
        fn keeps_non_ascii_ids() {
            assert_eq!(distinct_viewer_ids(&ids(&["ü"])), ["ü"]);
        }
    }
}
