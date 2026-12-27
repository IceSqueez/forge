use async_trait::async_trait;
use forge_platform_core::{
    BanDuration, BanEntry, BanListOutcome, BanListSource, BanListUnavailable, BanPage,
    BanPageToken, RestrictionStatusOutcome, UnbanAbility, UnbanRefusal, ViewerRestriction,
    distinct_viewer_ids,
};
use forge_storage::{BAN_LEDGER_LIST_CAP, BanLedgerEntry, BanLedgerKey};
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::builtin::YouTubeIntegrationBundle;

fn unban_ability_of(entry: &BanLedgerEntry) -> UnbanAbility {
    if entry.platform_ban_id.is_some() {
        UnbanAbility::Allowed
    } else {
        UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge)
    }
}

fn duration_of(entry: &BanLedgerEntry) -> BanDuration {
    entry
        .expires_at
        .map_or(BanDuration::Permanent, BanDuration::Until)
}

fn ban_entry_of(entry: BanLedgerEntry) -> BanEntry {
    BanEntry {
        unban: unban_ability_of(&entry),
        duration: duration_of(&entry),
        viewer_id: entry.key.viewer_id,
        name: entry.viewer_name,
        reason: entry.reason,
        moderator: entry.moderator,
        created_at: Some(entry.banned_at),
    }
}

#[async_trait]
impl BanListSource for YouTubeIntegrationBundle {
    async fn list_bans(&self, _after: Option<&BanPageToken>) -> BanListOutcome {
        let platform = self.platform();
        let broadcaster_channel_id = platform.channel_id();
        if broadcaster_channel_id.is_empty() {
            return BanListOutcome::Unavailable(BanListUnavailable::NotConnected);
        }
        match platform
            .ban_ledger()
            .list_active(
                PlatformId::YouTube,
                &broadcaster_channel_id,
                OffsetDateTime::now_utc(),
                BAN_LEDGER_LIST_CAP,
            )
            .await
        {
            Ok(entries) => {
                if entries.len() >= BAN_LEDGER_LIST_CAP {
                    tracing::warn!(
                        cap = BAN_LEDGER_LIST_CAP,
                        "youtube ban list truncated at the ledger cap"
                    );
                }
                BanListOutcome::Page(BanPage {
                    entries: entries.into_iter().map(ban_entry_of).collect(),
                    next: None,
                })
            }
            Err(error) => {
                tracing::warn!(%error, "youtube ban ledger list failed");
                BanListOutcome::Unavailable(BanListUnavailable::Transport)
            }
        }
    }

    async fn restriction_status(&self, viewer_ids: &[String]) -> RestrictionStatusOutcome {
        let platform = self.platform();
        let broadcaster_channel_id = platform.channel_id();
        if broadcaster_channel_id.is_empty() {
            return RestrictionStatusOutcome::Unavailable(BanListUnavailable::NotConnected);
        }
        let now = OffsetDateTime::now_utc();
        let ledger = platform.ban_ledger();
        let mut restrictions = Vec::new();
        for viewer_id in distinct_viewer_ids(viewer_ids) {
            let key = BanLedgerKey {
                platform: PlatformId::YouTube,
                channel_id: broadcaster_channel_id.clone(),
                viewer_id: viewer_id.to_owned(),
            };
            match ledger.get(&key, now).await {
                Ok(Some(entry)) => restrictions.push(ViewerRestriction {
                    unban: unban_ability_of(&entry),
                    duration: duration_of(&entry),
                    viewer_id: entry.key.viewer_id,
                }),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "youtube ban ledger lookup failed");
                    return RestrictionStatusOutcome::Unavailable(BanListUnavailable::Transport);
                }
            }
        }
        RestrictionStatusOutcome::Restricted(restrictions)
    }
}

#[cfg(test)]
mod tests {

    use std::sync::Arc;

    use forge_storage::credentials::MockCredentialsRepo;
    use forge_storage::{BanLedgerKey, BanLedgerRepo, BanOrigin};
    use time::Duration;

    use rstest::rstest;

    use super::*;
    use crate::account::credentials_manager::YouTubeCredentialsManager;
    use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use crate::chat::ban_ledger_test_support::{LedgerOp, MemoryBanLedger};
    use crate::chat::chat_platform::YouTubePlatform;

    const BROADCASTER: &str = "UCbroadcaster";

    fn bundle_over(
        broadcaster_channel_id: &str,
        ledger: Arc<dyn BanLedgerRepo>,
    ) -> Arc<YouTubeIntegrationBundle> {
        let manager = Arc::new(YouTubeCredentialsManager::new(
            Arc::new(MockCredentialsRepo::new()),
            crate::endpoints_test_support::unreachable_oauth_client(),
            crate::endpoints_test_support::unreachable_data_api(),
        ));
        let platform = Arc::new(YouTubePlatform::new(
            crate::endpoints_test_support::unreachable_data_api(),
            Arc::clone(&manager),
            ledger,
            crate::YouTubePlatformConfig {
                channel_id: broadcaster_channel_id.to_owned(),
                live_chat_id: LiveChatIdHandle::new(),
                active_broadcast_id: ActiveBroadcastIdHandle::new(),
                avatars: crate::AvatarBook::default(),
                lookup_wake: crate::BroadcastLookupWake::new(),
                timings: crate::ChatPollTimings::DEFAULT,
            },
        ));
        let bundle = YouTubeIntegrationBundle::new(platform, manager);
        YouTubeIntegrationBundle::start_background_tasks(&bundle);
        bundle
    }

    fn row(
        channel_id: &str,
        viewer_id: &str,
        expires_in: Option<Duration>,
        platform_ban_id: Option<&str>,
    ) -> BanLedgerEntry {
        let banned_at = OffsetDateTime::now_utc() - Duration::minutes(5);
        BanLedgerEntry {
            key: BanLedgerKey {
                platform: PlatformId::YouTube,
                channel_id: channel_id.to_owned(),
                viewer_id: viewer_id.to_owned(),
            },
            viewer_name: format!("name-{viewer_id}"),
            reason: None,
            moderator: Some("ModAlice".to_owned()),
            banned_at,
            expires_at: expires_in.map(|term| OffsetDateTime::now_utc() + term),
            platform_ban_id: platform_ban_id.map(str::to_owned),
            origin: if platform_ban_id.is_some() {
                BanOrigin::IssuedByForge
            } else {
                BanOrigin::Observed
            },
        }
    }

    fn viewer_ids(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|id| (*id).to_owned()).collect()
    }

    fn restricted_ids(outcome: RestrictionStatusOutcome) -> Vec<String> {
        let RestrictionStatusOutcome::Restricted(restrictions) = outcome else {
            panic!("expected restrictions, got {outcome:?}");
        };
        restrictions
            .into_iter()
            .map(|restriction| restriction.viewer_id)
            .collect()
    }

    mod list_bans {
        use super::*;

        #[tokio::test]
        async fn allows_unban_only_when_row_holds_ban_id() {
            let ledger = Arc::new(MemoryBanLedger::default());
            let issued = row(BROADCASTER, "UCissued", None, Some("ban-1"));
            let observed = row(BROADCASTER, "UCobserved", Some(Duration::hours(1)), None);
            ledger.seed(issued.clone());
            ledger.seed(observed.clone());
            ledger.seed(row("UCotherchannel", "UCelsewhere", None, Some("ban-2")));
            let bundle = bundle_over(BROADCASTER, ledger);

            let BanListOutcome::Page(page) = bundle.list_bans(None).await else {
                panic!("expected a page");
            };

            let mut entries = page.entries;
            entries.sort_by(|a, b| a.viewer_id.cmp(&b.viewer_id));
            assert_eq!(
                entries,
                [
                    BanEntry {
                        viewer_id: "UCissued".to_owned(),
                        name: "name-UCissued".to_owned(),
                        reason: None,
                        moderator: Some("ModAlice".to_owned()),
                        created_at: Some(issued.banned_at),
                        duration: BanDuration::Permanent,
                        unban: UnbanAbility::Allowed,
                    },
                    BanEntry {
                        viewer_id: "UCobserved".to_owned(),
                        name: "name-UCobserved".to_owned(),
                        reason: None,
                        moderator: Some("ModAlice".to_owned()),
                        created_at: Some(observed.banned_at),
                        duration: BanDuration::Until(observed.expires_at.unwrap()),
                        unban: UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
                    },
                ]
            );
            assert_eq!(page.next, None);
        }
        #[rstest]
        #[case::not_connected("", None, BanListUnavailable::NotConnected)]
        #[case::ledger_unreadable(BROADCASTER, Some(LedgerOp::List), BanListUnavailable::Transport)]
        #[tokio::test]
        async fn is_unavailable(
            #[case] broadcaster: &str,
            #[case] failing: Option<LedgerOp>,
            #[case] expected: BanListUnavailable,
        ) {
            let ledger = Arc::new(
                failing.map_or_else(MemoryBanLedger::default, MemoryBanLedger::failing_on),
            );
            ledger.seed(row("", "UCviewer", None, Some("ban-1")));
            let bundle = bundle_over(broadcaster, ledger);

            assert_eq!(
                bundle.list_bans(None).await,
                BanListOutcome::Unavailable(expected)
            );
        }
    }

    mod restriction_status {
        use super::*;

        #[tokio::test]
        async fn reports_only_active_rows_of_channel() {
            let ledger = Arc::new(MemoryBanLedger::default());
            ledger.seed(row(BROADCASTER, "UCactive", None, Some("ban-1")));
            ledger.seed(row(
                BROADCASTER,
                "UCexpired",
                Some(Duration::hours(-1)),
                Some("ban-2"),
            ));
            ledger.seed(row("UCotherchannel", "UCelsewhere", None, Some("ban-3")));
            let bundle = bundle_over(BROADCASTER, ledger);

            let outcome = bundle
                .restriction_status(&viewer_ids(&[
                    "UCexpired",
                    "UCelsewhere",
                    "UCunknown",
                    "UCactive",
                ]))
                .await;

            assert_eq!(restricted_ids(outcome), ["UCactive"]);
        }

        #[tokio::test]
        async fn allows_unban_only_when_row_holds_ban_id() {
            let ledger = Arc::new(MemoryBanLedger::default());
            let observed = row(BROADCASTER, "UCobserved", Some(Duration::hours(1)), None);
            ledger.seed(row(BROADCASTER, "UCissued", None, Some("ban-1")));
            ledger.seed(observed.clone());
            let bundle = bundle_over(BROADCASTER, ledger);

            let outcome = bundle
                .restriction_status(&viewer_ids(&["UCissued", "UCobserved"]))
                .await;

            assert_eq!(
                outcome,
                RestrictionStatusOutcome::Restricted(vec![
                    ViewerRestriction {
                        viewer_id: "UCissued".to_owned(),
                        duration: BanDuration::Permanent,
                        unban: UnbanAbility::Allowed,
                    },
                    ViewerRestriction {
                        viewer_id: "UCobserved".to_owned(),
                        duration: BanDuration::Until(observed.expires_at.unwrap()),
                        unban: UnbanAbility::Refused(UnbanRefusal::BannedOutsideForge),
                    },
                ])
            );
        }
        #[rstest]
        #[case::not_connected("", None, BanListUnavailable::NotConnected)]
        #[case::ledger_unreadable(BROADCASTER, Some(LedgerOp::Get), BanListUnavailable::Transport)]
        #[tokio::test]
        async fn is_unavailable(
            #[case] broadcaster: &str,
            #[case] failing: Option<LedgerOp>,
            #[case] expected: BanListUnavailable,
        ) {
            let ledger = Arc::new(
                failing.map_or_else(MemoryBanLedger::default, MemoryBanLedger::failing_on),
            );
            ledger.seed(row("", "UCviewer", None, Some("ban-1")));
            let bundle = bundle_over(broadcaster, ledger);

            assert_eq!(
                bundle.restriction_status(&viewer_ids(&["UCviewer"])).await,
                RestrictionStatusOutcome::Unavailable(expected)
            );
        }
        #[rstest]
        #[case::repeated(&["UCactive", "UCactive"], "UCactive")]
        #[case::padded(&[" UCpadded ", ""], "UCpadded")]
        #[tokio::test]
        async fn deduplicates_ids(#[case] asked: &[&str], #[case] expected: &str) {
            let ledger = Arc::new(MemoryBanLedger::default());
            ledger.seed(row(BROADCASTER, "UCactive", None, Some("ban-1")));
            ledger.seed(row(BROADCASTER, "UCpadded", None, Some("ban-2")));
            let bundle = bundle_over(BROADCASTER, ledger);

            let outcome = bundle.restriction_status(&viewer_ids(asked)).await;

            assert_eq!(restricted_ids(outcome), [expected]);
        }
    }
}
