use std::fmt;

use async_trait::async_trait;
use forge_types::Redacted;
use time::{Duration, OffsetDateTime};

use forge_types::PlatformId;

use crate::StorageError;

pub const BAN_LEDGER_LIST_CAP: usize = 500;

pub(crate) const BAN_TERM_MATCH_TOLERANCE: Duration = Duration::SECOND;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BanLedgerKey {
    pub platform: PlatformId,
    pub channel_id: String,
    pub viewer_id: String,
}

impl fmt::Debug for BanLedgerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BanLedgerKey")
            .field("platform", &self.platform)
            .field("channel_id", &self.channel_id)
            .field("viewer_id", &Redacted)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BanOrigin {
    IssuedByForge,
    Observed,
}

impl BanOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IssuedByForge => "forge",
            Self::Observed => "observed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "forge" => Some(Self::IssuedByForge),
            "observed" => Some(Self::Observed),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct BanLedgerEntry {
    pub key: BanLedgerKey,
    pub viewer_name: String,
    pub reason: Option<String>,
    pub moderator: Option<String>,
    pub banned_at: OffsetDateTime,
    pub expires_at: Option<OffsetDateTime>,
    pub platform_ban_id: Option<String>,
    pub origin: BanOrigin,
}

impl BanLedgerEntry {
    pub fn is_active_at(&self, now: OffsetDateTime) -> bool {
        self.expires_at.is_none_or(|expires_at| expires_at > now)
    }

    pub(crate) fn has_same_term_as(&self, other: &Self) -> bool {
        match (self.expires_at, other.expires_at) {
            (None, None) => true,
            (Some(own_expiry), Some(other_expiry)) => {
                let own_term = own_expiry - self.banned_at;
                let other_term = other_expiry - other.banned_at;
                (own_term - other_term).abs() < BAN_TERM_MATCH_TOLERANCE
            }
            _ => false,
        }
    }
}

impl fmt::Debug for BanLedgerEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BanLedgerEntry")
            .field("key", &self.key)
            .field("viewer_name", &Redacted)
            .field("reason", &self.reason.as_ref().map(|_| Redacted))
            .field("moderator", &self.moderator.as_ref().map(|_| Redacted))
            .field("banned_at", &self.banned_at)
            .field("expires_at", &self.expires_at)
            .field(
                "platform_ban_id",
                &self.platform_ban_id.as_ref().map(|_| Redacted),
            )
            .field("origin", &self.origin)
            .finish()
    }
}

pub fn merge_ban_entry(
    stored: Option<BanLedgerEntry>,
    incoming: BanLedgerEntry,
    now: OffsetDateTime,
) -> BanLedgerEntry {
    let Some(stored) = stored else {
        return incoming;
    };
    let continues_stored_ban = incoming.origin == BanOrigin::Observed
        && stored.is_active_at(now)
        && stored.has_same_term_as(&incoming);
    if !continues_stored_ban {
        return incoming;
    }
    BanLedgerEntry {
        viewer_name: incoming.viewer_name,
        reason: stored.reason.or(incoming.reason),
        moderator: stored.moderator.or(incoming.moderator),
        platform_ban_id: stored.platform_ban_id.or(incoming.platform_ban_id),
        ..stored
    }
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait BanLedgerRepo: Send + Sync {
    async fn upsert(
        &self,
        entry: &BanLedgerEntry,
        now: OffsetDateTime,
    ) -> Result<BanLedgerEntry, StorageError>;

    async fn remove(&self, key: &BanLedgerKey) -> Result<bool, StorageError>;

    async fn get(
        &self,
        key: &BanLedgerKey,
        now: OffsetDateTime,
    ) -> Result<Option<BanLedgerEntry>, StorageError>;

    async fn list_active(
        &self,
        platform: PlatformId,
        channel_id: &str,
        now: OffsetDateTime,
        limit: usize,
    ) -> Result<Vec<BanLedgerEntry>, StorageError>;
}

#[cfg(test)]
mod tests {
    use time::{Duration, OffsetDateTime};

    use super::{
        BAN_TERM_MATCH_TOLERANCE, BanLedgerEntry, BanLedgerKey, BanOrigin, merge_ban_entry,
    };
    use forge_types::PlatformId;

    const TEN_MINUTES: Duration = Duration::minutes(10);

    fn at(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_790_000_000 + seconds).expect("a valid instant")
    }

    fn entry(
        origin: BanOrigin,
        banned_at: OffsetDateTime,
        term: Option<Duration>,
        name: &str,
    ) -> BanLedgerEntry {
        BanLedgerEntry {
            key: BanLedgerKey {
                platform: PlatformId::Kick,
                channel_id: "channel".to_owned(),
                viewer_id: "viewer".to_owned(),
            },
            viewer_name: name.to_owned(),
            reason: None,
            moderator: None,
            banned_at,
            expires_at: term.map(|term| banned_at + term),
            platform_ban_id: None,
            origin,
        }
    }

    fn stored_with_ban_id(term: Option<Duration>) -> BanLedgerEntry {
        BanLedgerEntry {
            reason: Some("stored reason".to_owned()),
            moderator: Some("stored moderator".to_owned()),
            platform_ban_id: Some("stale-ban-id".to_owned()),
            ..entry(BanOrigin::IssuedByForge, at(0), term, "old_name")
        }
    }

    fn observed(banned_at: OffsetDateTime, term: Option<Duration>) -> BanLedgerEntry {
        entry(BanOrigin::Observed, banned_at, term, "new_name")
    }

    mod merge_ban_entry {
        use rstest::rstest;

        use super::*;

        fn issued_by_forge() -> BanLedgerEntry {
            entry(
                BanOrigin::IssuedByForge,
                at(30),
                Some(TEN_MINUTES),
                "forge_name",
            )
        }

        #[rstest]
        #[case::no_stored(None, observed(at(30), Some(TEN_MINUTES)), at(30))]
        #[case::issued_by_forge(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            issued_by_forge(),
            at(30)
        )]
        #[case::at_expiry(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(600), Some(TEN_MINUTES)),
            at(600)
        )]
        #[case::after_expiry(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(5_000), Some(TEN_MINUTES)),
            at(5_000)
        )]
        #[case::different_term(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(30), Some(Duration::minutes(20))),
            at(30)
        )]
        #[case::timeout_over_permanent(
            Some(stored_with_ban_id(None)),
            observed(at(30), Some(TEN_MINUTES)),
            at(30)
        )]
        #[case::permanent_over_timeout(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(30), None),
            at(30)
        )]
        #[case::term_longer_by_tolerance(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(30), Some(TEN_MINUTES + BAN_TERM_MATCH_TOLERANCE)),
            at(30)
        )]
        #[case::term_shorter_by_tolerance(
            Some(stored_with_ban_id(Some(TEN_MINUTES))),
            observed(at(30), Some(TEN_MINUTES - BAN_TERM_MATCH_TOLERANCE)),
            at(30)
        )]
        fn returns_incoming_when_not_continuation(
            #[case] stored: Option<BanLedgerEntry>,
            #[case] incoming: BanLedgerEntry,
            #[case] now: OffsetDateTime,
        ) {
            assert_eq!(merge_ban_entry(stored, incoming.clone(), now), incoming);
        }

        const JUST_UNDER_TOLERANCE: Duration =
            BAN_TERM_MATCH_TOLERANCE.saturating_sub(Duration::MILLISECOND);

        #[rstest]
        #[case::both_permanent(None, observed(at(30), None), at(30))]
        #[case::same_term(Some(TEN_MINUTES), observed(at(30), Some(TEN_MINUTES)), at(30))]
        #[case::longer_under_tolerance(
            Some(TEN_MINUTES),
            observed(at(30), Some(TEN_MINUTES + JUST_UNDER_TOLERANCE)),
            at(30)
        )]
        #[case::shorter_under_tolerance(
            Some(TEN_MINUTES),
            observed(at(30), Some(TEN_MINUTES - JUST_UNDER_TOLERANCE)),
            at(30)
        )]
        #[case::before_expiry(
            Some(TEN_MINUTES),
            observed(at(30), Some(TEN_MINUTES)),
            at(600) - Duration::MILLISECOND
        )]
        fn keeps_stored_identity_with_new_name_when_continuation(
            #[case] stored_term: Option<Duration>,
            #[case] incoming: BanLedgerEntry,
            #[case] now: OffsetDateTime,
        ) {
            let stored = stored_with_ban_id(stored_term);
            let expected = BanLedgerEntry {
                viewer_name: "new_name".to_owned(),
                ..stored.clone()
            };

            assert_eq!(merge_ban_entry(Some(stored), incoming, now), expected);
        }

        fn incoming_with_details() -> BanLedgerEntry {
            BanLedgerEntry {
                reason: Some("incoming reason".to_owned()),
                moderator: Some("incoming moderator".to_owned()),
                platform_ban_id: Some("incoming-ban-id".to_owned()),
                ..observed(at(30), Some(TEN_MINUTES))
            }
        }

        fn details(entry: &BanLedgerEntry) -> (Option<&str>, Option<&str>, Option<&str>) {
            (
                entry.reason.as_deref(),
                entry.moderator.as_deref(),
                entry.platform_ban_id.as_deref(),
            )
        }

        #[test]
        fn fills_missing_details_when_continuation() {
            let bare_stored = entry(BanOrigin::Observed, at(0), Some(TEN_MINUTES), "old_name");

            let merged = merge_ban_entry(Some(bare_stored), incoming_with_details(), at(30));

            assert_eq!(
                details(&merged),
                (
                    Some("incoming reason"),
                    Some("incoming moderator"),
                    Some("incoming-ban-id"),
                )
            );
        }

        #[test]
        fn keeps_present_details_when_continuation() {
            let merged = merge_ban_entry(
                Some(stored_with_ban_id(Some(TEN_MINUTES))),
                incoming_with_details(),
                at(30),
            );

            assert_eq!(
                details(&merged),
                (
                    Some("stored reason"),
                    Some("stored moderator"),
                    Some("stale-ban-id"),
                )
            );
        }
    }

    mod debug {
        use super::*;

        fn rendered() -> String {
            let entry = BanLedgerEntry {
                key: BanLedgerKey {
                    platform: PlatformId::Kick,
                    channel_id: "channel".to_owned(),
                    viewer_id: "SENTINEL_VIEWER_ID".to_owned(),
                },
                viewer_name: "SENTINEL_NAME".to_owned(),
                reason: Some("SENTINEL_REASON".to_owned()),
                moderator: Some("SENTINEL_MODERATOR".to_owned()),
                banned_at: at(0),
                expires_at: None,
                platform_ban_id: Some("SENTINEL_BAN_ID".to_owned()),
                origin: BanOrigin::Observed,
            };
            format!("{entry:?} {:?}", entry.key)
        }

        #[test]
        fn omits_sensitive_fields() {
            assert!(!rendered().contains("SENTINEL"));
        }

        #[test]
        fn shows_platform() {
            assert!(rendered().contains("Kick"));
        }
    }
}
