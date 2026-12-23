use std::sync::Arc;

use forge_events::{DonationReceived, EventPublisher, EventSource, TypedEvent};
use forge_net::TaskOwner;
use forge_platform_core::DonationStream;
use forge_storage::DonationRepo;
use forge_types::{Donation, DonationOrigin, EventId, IntegrationId, Shared};
use futures_util::StreamExt;
use time::{Duration, OffsetDateTime};
use tracing::{debug, warn};

use crate::donations::catch_up::{CatchUpHold, CatchUpWaker, DonationAudience};

pub(crate) const DONATION_CATCH_UP: Duration = Duration::minutes(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Announce,
    RecordOnly,
}

pub struct DonationIngest {
    ledger: Arc<dyn DonationRepo>,
    publisher: Arc<dyn EventPublisher>,
    anonymous_donor: Shared<String>,
    started_at: OffsetDateTime,
    catch_up: Option<Arc<CatchUpHold>>,
}

impl Drop for DonationIngest {
    fn drop(&mut self) {
        if let Some(waker) = self.catch_up_waker() {
            waker.wake();
        }
    }
}

impl DonationIngest {
    pub fn new(
        ledger: Arc<dyn DonationRepo>,
        publisher: Arc<dyn EventPublisher>,
        anonymous_donor: Shared<String>,
    ) -> Self {
        Self {
            ledger,
            publisher,
            anonymous_donor,
            started_at: OffsetDateTime::now_utc(),
            catch_up: None,
        }
    }

    pub fn holding_catch_up(mut self) -> Self {
        self.catch_up = Some(Arc::default());
        self
    }

    pub fn catch_up_waker(&self) -> Option<CatchUpWaker> {
        self.catch_up.clone().map(CatchUpWaker)
    }

    pub fn spawn_catch_up_release(
        self: &Arc<Self>,
        audience: Arc<dyn DonationAudience>,
        tasks: &TaskOwner,
    ) {
        let Some(hold) = self.catch_up.clone() else {
            return;
        };
        let ingest = Arc::downgrade(self);
        tasks.spawn_until_stopped(async move {
            while let Some(ingest) = ingest.upgrade() {
                if !hold.is_empty() && audience.may_release_held().await {
                    for donation in hold.take_in_order() {
                        ingest
                            .announce_recorded(&donation, OffsetDateTime::now_utc())
                            .await;
                    }
                }
                drop(ingest);
                hold.woken().await;
            }
        });
    }

    pub async fn recover_unannounced(&self) {
        let now = OffsetDateTime::now_utc();
        let horizon = now.saturating_sub(DONATION_CATCH_UP);
        match self.ledger.list_unannounced_occurred_since(horizon).await {
            Ok(pending) => {
                for stored in pending {
                    self.announce_caught_up(stored.donation, now).await;
                }
            }
            Err(error) => warn!(error = %error, "unannounced donations could not be read"),
        }
        if let Err(error) = self
            .ledger
            .mark_announced_all_occurred_before(horizon, now)
            .await
        {
            warn!(error = %error, "stale donations could not be marked announced");
        }
    }

    pub async fn drain(&self, provider: IntegrationId, mut stream: DonationStream) {
        let mut baseline = match self.ledger.has_donations_from(&provider).await {
            Ok(seen_before) => !seen_before,
            Err(error) => {
                warn!(provider = %provider, error = %error, "donation ledger unreadable; earlier donations are recorded without alerts");
                true
            }
        };
        let mut failing = false;
        while let Some(item) = stream.next().await {
            match item {
                Ok(donation) => {
                    failing = false;
                    self.ingest(donation, &mut baseline).await;
                }
                Err(error) if failing => {
                    debug!(provider = %provider, error = %error, "donation provider attempt failed");
                }
                Err(error) => {
                    failing = true;
                    warn!(provider = %provider, error = %error, "donation provider attempt failed");
                }
            }
        }
    }

    pub(crate) fn announce_test(&self, donation: &Donation, caused_by: Option<EventId>) -> bool {
        self.publish(donation, caused_by)
    }

    async fn ingest(&self, donation: Donation, baseline: &mut bool) {
        if donation.origin == DonationOrigin::Test {
            self.publish(&donation, None);
            return;
        }
        if donation.origin == DonationOrigin::Live {
            *baseline = false;
        }
        let now = OffsetDateTime::now_utc();
        match self.ledger.insert_if_new(&donation, now).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                warn!(provider = %donation.provider, error = %error, "donation could not be recorded");
                return;
            }
        }
        match verdict(&donation, *baseline, now) {
            Verdict::Announce if donation.occurred_at < self.started_at => {
                self.announce_caught_up(donation, now).await;
            }
            Verdict::Announce => self.announce_recorded(&donation, now).await,
            Verdict::RecordOnly => self.mark_announced(&donation, now).await,
        }
    }

    async fn announce_caught_up(&self, donation: Donation, now: OffsetDateTime) {
        match &self.catch_up {
            Some(hold) => hold.hold(donation),
            None => self.announce_recorded(&donation, now).await,
        }
    }

    async fn announce_recorded(&self, donation: &Donation, now: OffsetDateTime) {
        let alert = Donation {
            origin: DonationOrigin::Live,
            ..donation.clone()
        };
        if self.publish(&alert, None) {
            self.mark_announced(donation, now).await;
        }
    }

    async fn mark_announced(&self, donation: &Donation, now: OffsetDateTime) {
        if let Err(error) = self
            .ledger
            .mark_announced(&donation.provider, &donation.donation_id, now)
            .await
        {
            warn!(provider = %donation.provider, error = %error, "donation could not be marked announced");
        }
    }

    fn publish(&self, donation: &Donation, caused_by: Option<EventId>) -> bool {
        let anonymous = self.anonymous_donor.load();
        let Some(payload) = DonationReceived::announce(donation, anonymous.as_str()) else {
            return false;
        };
        payload.publish(self.publisher.as_ref(), EventSource::Donation, caused_by);
        true
    }
}

fn verdict(donation: &Donation, baseline: bool, now: OffsetDateTime) -> Verdict {
    let baseline_history = baseline && donation.origin == DonationOrigin::History;
    let within_catch_up = donation.occurred_at >= now.saturating_sub(DONATION_CATCH_UP);
    if within_catch_up && !baseline_history {
        Verdict::Announce
    } else {
        Verdict::RecordOnly
    }
}
