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
    QuotaExhausted,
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
    use super::distinct_viewer_ids;

    #[test]
    fn distinct_viewer_ids_trims_drops_blanks_and_keeps_the_first_sighting_order() {
        let asked: Vec<String> = ["b", " a ", "", "  ", "\tb\n", "a", "c", "ü"]
            .into_iter()
            .map(str::to_owned)
            .collect();

        assert_eq!(distinct_viewer_ids(&asked), ["b", "a", "c", "ü"]);
    }
}
