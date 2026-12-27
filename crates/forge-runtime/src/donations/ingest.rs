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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;

    use forge_platform_core::PlatformError;
    use forge_storage::{StorageError, StoredDonation};
    use forge_types::{CurrencyCode, Donor, MoneyAmount};
    use tokio::sync::{oneshot, watch};

    use super::*;

    use forge_events::test_support::CapturingPublisher;

    const PLACEHOLDER: &str = "Anonymous donor";

    #[derive(Default)]
    struct Ledger {
        rows: Mutex<Vec<StoredDonation>>,
        unreadable: bool,
        rejects_inserts: bool,
    }

    impl Ledger {
        fn holding(rows: Vec<StoredDonation>) -> Self {
            Self {
                rows: Mutex::new(rows),
                ..Self::default()
            }
        }

        fn announced(&self, donation_id: &str) -> Option<bool> {
            self.rows
                .lock()
                .unwrap()
                .iter()
                .find(|row| row.donation.donation_id == donation_id)
                .map(|row| row.announced_at.is_some())
        }

        fn ids(&self) -> Vec<String> {
            let rows = self.rows.lock().unwrap();
            rows.iter()
                .map(|row| row.donation.donation_id.clone())
                .collect()
        }
    }

    fn failure() -> StorageError {
        StorageError::Connection {
            reason: "disk gone".to_owned(),
        }
    }

    #[async_trait]
    impl DonationRepo for Ledger {
        async fn insert_if_new(
            &self,
            donation: &Donation,
            received_at: OffsetDateTime,
        ) -> Result<bool, StorageError> {
            if self.rejects_inserts {
                return Err(failure());
            }
            let mut rows = self.rows.lock().unwrap();
            if rows.iter().any(|row| {
                row.donation.provider == donation.provider
                    && row.donation.donation_id == donation.donation_id
            }) {
                return Ok(false);
            }
            rows.push(StoredDonation {
                donation: donation.clone(),
                received_at,
                announced_at: None,
            });
            Ok(true)
        }

        async fn mark_announced(
            &self,
            provider: &IntegrationId,
            donation_id: &str,
            announced_at: OffsetDateTime,
        ) -> Result<bool, StorageError> {
            let mut rows = self.rows.lock().unwrap();
            let row = rows.iter_mut().find(|row| {
                &row.donation.provider == provider && row.donation.donation_id == donation_id
            });
            Ok(row
                .map(|row| row.announced_at = Some(announced_at))
                .is_some())
        }

        async fn list_recent(&self, _limit: usize) -> Result<Vec<StoredDonation>, StorageError> {
            Ok(self.rows.lock().unwrap().clone())
        }

        async fn has_donations_from(&self, provider: &IntegrationId) -> Result<bool, StorageError> {
            if self.unreadable {
                return Err(failure());
            }
            let rows = self.rows.lock().unwrap();
            Ok(rows.iter().any(|row| &row.donation.provider == provider))
        }

        async fn list_unannounced_occurred_since(
            &self,
            not_before: OffsetDateTime,
        ) -> Result<Vec<StoredDonation>, StorageError> {
            let rows = self.rows.lock().unwrap();
            Ok(rows
                .iter()
                .filter(|row| row.announced_at.is_none() && row.donation.occurred_at >= not_before)
                .cloned()
                .collect())
        }

        async fn mark_announced_all_occurred_before(
            &self,
            not_before: OffsetDateTime,
            announced_at: OffsetDateTime,
        ) -> Result<u64, StorageError> {
            let mut rows = self.rows.lock().unwrap();
            let mut marked = 0;
            for row in rows
                .iter_mut()
                .filter(|row| row.announced_at.is_none() && row.donation.occurred_at < not_before)
            {
                row.announced_at = Some(announced_at);
                marked += 1;
            }
            Ok(marked)
        }
    }

    fn provider() -> IntegrationId {
        IntegrationId::new("donatello")
    }

    fn donation(id: &str, origin: DonationOrigin, age: Duration) -> Donation {
        Donation {
            provider: provider(),
            donation_id: id.to_owned(),
            donor: Donor::named("Olena"),
            message: None,
            amount: MoneyAmount::from_micros(50_000_000, CurrencyCode::parse("UAH").unwrap()),
            occurred_at: OffsetDateTime::now_utc() - age,
            origin,
        }
    }

    fn fresh(id: &str, origin: DonationOrigin) -> Donation {
        donation(id, origin, Duration::minutes(1))
    }

    fn stored(donation: Donation) -> StoredDonation {
        StoredDonation {
            received_at: donation.occurred_at,
            donation,
            announced_at: None,
        }
    }

    fn already_announced(donation: Donation) -> StoredDonation {
        StoredDonation {
            announced_at: Some(donation.occurred_at),
            ..stored(donation)
        }
    }

    struct Rig {
        ledger: Arc<Ledger>,
        recorder: Arc<CapturingPublisher>,
        anonymous: Shared<String>,
        ingest: DonationIngest,
    }

    fn rig(ledger: Ledger) -> Rig {
        let ledger = Arc::new(ledger);
        let recorder = Arc::new(CapturingPublisher::default());
        let anonymous = Shared::new(PLACEHOLDER.to_owned());
        let ingest = DonationIngest::new(
            Arc::clone(&ledger) as Arc<dyn DonationRepo>,
            Arc::clone(&recorder) as Arc<dyn EventPublisher>,
            anonymous.clone(),
        );
        Rig {
            ledger,
            recorder,
            anonymous,
            ingest,
        }
    }

    fn seen_provider() -> Ledger {
        Ledger::holding(vec![already_announced(donation(
            "earlier",
            DonationOrigin::Live,
            Duration::days(3),
        ))])
    }

    fn stream_of(items: Vec<Result<Donation, PlatformError>>) -> DonationStream {
        Box::pin(futures_util::stream::iter(items))
    }

    async fn drain(rig: &Rig, donations: Vec<Donation>) {
        rig.ingest
            .drain(
                provider(),
                stream_of(donations.into_iter().map(Ok).collect()),
            )
            .await;
    }

    fn announced(recorder: &CapturingPublisher) -> Vec<DonationReceived> {
        recorder
            .events()
            .iter()
            .map(|event| DonationReceived::from_event(event).unwrap())
            .collect()
    }

    fn announced_ids(recorder: &CapturingPublisher) -> Vec<String> {
        announced(recorder)
            .into_iter()
            .map(|received| received.donation_id)
            .collect()
    }

    fn known_live_donation() -> Rig {
        rig(Ledger::holding(vec![stored(fresh(
            "l1",
            DonationOrigin::Live,
        ))]))
    }

    fn recovery_ledger() -> Ledger {
        Ledger::holding(vec![
            stored(donation(
                "fresh",
                DonationOrigin::History,
                Duration::minutes(5),
            )),
            stored(donation(
                "stale",
                DonationOrigin::History,
                Duration::hours(2),
            )),
            already_announced(donation("done", DonationOrigin::Live, Duration::minutes(3))),
        ])
    }

    const RELEASE_BOUND: std::time::Duration = std::time::Duration::from_secs(30);

    struct ScriptedAudience {
        listening: AtomicBool,
        asked: watch::Sender<usize>,
        first_answer_gate: tokio::sync::Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl ScriptedAudience {
        fn new(listening: bool) -> Arc<Self> {
            Arc::new(Self {
                listening: AtomicBool::new(listening),
                asked: watch::Sender::new(0),
                first_answer_gate: tokio::sync::Mutex::new(None),
            })
        }

        fn gated(listening: bool) -> (Arc<Self>, oneshot::Sender<()>) {
            let (open, gate) = oneshot::channel();
            let audience = Arc::new(Self {
                listening: AtomicBool::new(listening),
                asked: watch::Sender::new(0),
                first_answer_gate: tokio::sync::Mutex::new(Some(gate)),
            });
            (audience, open)
        }

        fn start_listening(&self) {
            self.listening.store(true, Ordering::SeqCst);
        }

        async fn asked_at_least(&self, times: usize) {
            let mut asked = self.asked.subscribe();
            tokio::time::timeout(RELEASE_BOUND, asked.wait_for(|count| *count >= times))
                .await
                .expect("the release task consults the audience within the bound")
                .expect("the audience stays alive");
        }
    }

    #[async_trait]
    impl DonationAudience for ScriptedAudience {
        async fn may_release_held(&self) -> bool {
            let gate = self.first_answer_gate.lock().await.take();
            let answer = self.listening.load(Ordering::SeqCst);
            self.asked.send_modify(|count| *count += 1);
            if let Some(gate) = gate {
                gate.await.unwrap();
            }
            answer
        }
    }

    struct HeldRig {
        ledger: Arc<Ledger>,
        recorder: Arc<CapturingPublisher>,
        ingest: Arc<DonationIngest>,
        waker: CatchUpWaker,
    }

    fn held_rig(ledger: Ledger, audience: Arc<ScriptedAudience>) -> HeldRig {
        let ledger = Arc::new(ledger);
        let recorder = Arc::new(CapturingPublisher::default());
        let ingest = Arc::new(
            DonationIngest::new(
                Arc::clone(&ledger) as Arc<dyn DonationRepo>,
                Arc::clone(&recorder) as Arc<dyn EventPublisher>,
                Shared::new(PLACEHOLDER.to_owned()),
            )
            .holding_catch_up(),
        );
        let waker = ingest
            .catch_up_waker()
            .expect("a holding ingest hands out a waker");
        ingest.spawn_catch_up_release(audience, &TaskOwner::new());
        HeldRig {
            ledger,
            recorder,
            ingest,
            waker,
        }
    }

    struct DeafAudience;

    #[async_trait]
    impl DonationAudience for DeafAudience {
        async fn may_release_held(&self) -> bool {
            false
        }
    }

    async fn until_marked(ledger: &Ledger, ids: &[&str]) {
        tokio::time::timeout(RELEASE_BOUND, async {
            while !ids.iter().all(|id| ledger.announced(id) == Some(true)) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the held donations are released within the bound");
    }

    fn missed(id: &str, age: Duration) -> StoredDonation {
        stored(donation(id, DonationOrigin::History, age))
    }

    async fn held_without_listener() -> HeldRig {
        let audience = ScriptedAudience::new(false);
        let rig = held_rig(
            Ledger::holding(vec![missed("missed", Duration::minutes(5))]),
            Arc::clone(&audience),
        );

        rig.ingest.recover_unannounced().await;
        audience.asked_at_least(1).await;
        rig
    }

    mod verdict {
        use super::*;

        #[rstest::rstest]
        #[case::at_boundary_announces(DONATION_CATCH_UP, Verdict::Announce)]
        #[case::one_ms_past_records_only(
            DONATION_CATCH_UP + Duration::milliseconds(1),
            Verdict::RecordOnly
        )]
        fn catch_up_window(#[case] age: Duration, #[case] expected: Verdict) {
            let now = OffsetDateTime::now_utc();
            let late = Donation {
                occurred_at: now - age,
                ..fresh("late", DonationOrigin::Live)
            };

            assert_eq!(verdict(&late, false, now), expected);
        }
    }

    mod drain {
        use super::*;

        #[tokio::test]
        async fn unseen_provider_history_not_announced() {
            let rig = rig(Ledger::default());

            drain(&rig, vec![fresh("h1", DonationOrigin::History)]).await;

            assert_eq!(announced_ids(&rig.recorder), Vec::<String>::new());
        }

        #[tokio::test]
        async fn unseen_provider_history_marked_announced() {
            let rig = rig(Ledger::default());

            drain(&rig, vec![fresh("h1", DonationOrigin::History)]).await;

            assert_eq!(rig.ledger.announced("h1"), Some(true));
        }

        #[tokio::test]
        async fn first_live_donation_lifts_history_baseline() {
            let rig = rig(Ledger::default());

            drain(
                &rig,
                vec![
                    fresh("h1", DonationOrigin::History),
                    fresh("l1", DonationOrigin::Live),
                    fresh("h2", DonationOrigin::History),
                ],
            )
            .await;

            assert_eq!(announced_ids(&rig.recorder), ["l1", "h2"]);
        }

        #[tokio::test]
        async fn unreadable_ledger_treats_history_as_baseline() {
            let rig = rig(Ledger {
                unreadable: true,
                ..seen_provider()
            });

            drain(&rig, vec![fresh("h1", DonationOrigin::History)]).await;

            assert!(announced_ids(&rig.recorder).is_empty());
        }

        #[tokio::test]
        async fn known_provider_history_announced_as_real() {
            let rig = rig(seen_provider());

            drain(&rig, vec![fresh("h1", DonationOrigin::History)]).await;

            let announced = announced(&rig.recorder);
            assert_eq!(
                announced
                    .iter()
                    .map(|received| (received.donation_id.as_str(), received.is_test))
                    .collect::<Vec<_>>(),
                [("h1", false)]
            );
        }

        #[tokio::test]
        async fn marks_announced_donation() {
            let rig = rig(seen_provider());

            drain(&rig, vec![fresh("l1", DonationOrigin::Live)]).await;

            assert_eq!(rig.ledger.announced("l1"), Some(true));
        }

        #[tokio::test]
        async fn known_donation_not_announced() {
            let rig = known_live_donation();

            drain(&rig, vec![fresh("l1", DonationOrigin::Live)]).await;

            assert_eq!(announced_ids(&rig.recorder), Vec::<String>::new());
        }

        #[tokio::test]
        async fn known_donation_not_marked() {
            let rig = known_live_donation();

            drain(&rig, vec![fresh("l1", DonationOrigin::Live)]).await;

            assert_eq!(rig.ledger.announced("l1"), Some(false));
        }

        #[tokio::test]
        async fn unrecordable_donation_not_announced() {
            let rig = rig(Ledger {
                rejects_inserts: true,
                ..seen_provider()
            });

            drain(&rig, vec![fresh("l1", DonationOrigin::Live)]).await;

            assert!(announced_ids(&rig.recorder).is_empty());
        }

        #[tokio::test]
        async fn test_origin_announced_flagged_as_test() {
            let rig = rig(seen_provider());

            drain(&rig, vec![fresh("t1", DonationOrigin::Test)]).await;

            let flags: Vec<bool> = announced(&rig.recorder)
                .iter()
                .map(|received| received.is_test)
                .collect();
            assert_eq!(flags, vec![true]);
        }

        #[tokio::test]
        async fn test_origin_never_recorded() {
            let rig = rig(seen_provider());

            drain(&rig, vec![fresh("t1", DonationOrigin::Test)]).await;

            assert_eq!(rig.ledger.ids(), vec!["earlier".to_owned()]);
        }

        #[tokio::test]
        async fn continues_after_provider_error() {
            let rig = rig(seen_provider());

            rig.ingest
                .drain(
                    provider(),
                    stream_of(vec![
                        Err(PlatformError::Network {
                            reason: "timeout".to_owned(),
                        }),
                        Ok(fresh("l1", DonationOrigin::Live)),
                    ]),
                )
                .await;

            assert_eq!(announced_ids(&rig.recorder), ["l1"]);
        }

        #[tokio::test]
        async fn anonymous_donor_uses_current_placeholder() {
            let rig = rig(seen_provider());
            rig.anonymous.store("Анонім".to_owned());

            drain(
                &rig,
                vec![Donation {
                    donor: Donor::Anonymous,
                    ..fresh("l1", DonationOrigin::Live)
                }],
            )
            .await;

            let names: Vec<String> = announced(&rig.recorder)
                .into_iter()
                .map(|received| received.donor_name)
                .collect();
            assert_eq!(names, ["Анонім"]);
        }
    }

    mod recovery {
        use super::*;

        #[tokio::test]
        async fn announces_unannounced_within_window() {
            let rig = rig(recovery_ledger());

            rig.ingest.recover_unannounced().await;

            let announced: Vec<(String, bool)> = announced(&rig.recorder)
                .into_iter()
                .map(|received| (received.donation_id, received.is_test))
                .collect();
            assert_eq!(announced, [("fresh".to_owned(), false)]);
        }

        #[tokio::test]
        async fn marks_all_rows_announced() {
            let rig = rig(recovery_ledger());

            rig.ingest.recover_unannounced().await;

            assert_eq!(
                ["fresh", "stale", "done"].map(|id| rig.ledger.announced(id)),
                [Some(true); 3]
            );
        }
    }

    mod release_task {
        use super::*;

        #[tokio::test]
        async fn ends_when_ingest_dropped() {
            let audience = Arc::new(DeafAudience);
            let task_holds = Arc::downgrade(&audience);
            let ingest = Arc::new(
                DonationIngest::new(
                    Arc::new(Ledger::default()) as Arc<dyn DonationRepo>,
                    Arc::new(CapturingPublisher::default()) as Arc<dyn EventPublisher>,
                    Shared::new(PLACEHOLDER.to_owned()),
                )
                .holding_catch_up(),
            );
            ingest.spawn_catch_up_release(audience, &TaskOwner::new());
            tokio::task::yield_now().await;

            drop(ingest);

            tokio::time::timeout(RELEASE_BOUND, async {
                while task_holds.strong_count() > 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("the release task outlived its ingest");
        }

        #[tokio::test(start_paused = true)]
        async fn ends_when_owner_stops() {
            let audience = Arc::new(DeafAudience);
            let task_holds = Arc::downgrade(&audience);
            let tasks = TaskOwner::new();
            let ingest = Arc::new(
                DonationIngest::new(
                    Arc::new(Ledger::default()) as Arc<dyn DonationRepo>,
                    Arc::new(CapturingPublisher::default()) as Arc<dyn EventPublisher>,
                    Shared::new(PLACEHOLDER.to_owned()),
                )
                .holding_catch_up(),
            );
            ingest.spawn_catch_up_release(audience, &tasks);
            tokio::task::yield_now().await;

            let stopped = tasks.shutdown(std::time::Duration::from_secs(1)).await;

            assert_eq!(stopped, forge_net::TaskShutdown::Drained);
            assert_eq!(task_holds.strong_count(), 0);
            drop(ingest);
        }
    }

    mod catch_up_hold {
        use super::*;

        #[tokio::test]
        async fn holds_publish_without_listener() {
            let rig = held_without_listener().await;

            assert_eq!(announced_ids(&rig.recorder), Vec::<String>::new());
        }

        #[tokio::test]
        async fn keeps_unmarked_without_listener() {
            let rig = held_without_listener().await;

            assert_eq!(rig.ledger.announced("missed"), Some(false));
        }

        #[tokio::test]
        async fn releases_oldest_first_when_listener_appears() {
            let audience = ScriptedAudience::new(false);
            let rig = held_rig(
                Ledger::holding(vec![
                    missed("newer", Duration::minutes(2)),
                    missed("older", Duration::minutes(10)),
                ]),
                Arc::clone(&audience),
            );
            rig.ingest.recover_unannounced().await;
            audience.asked_at_least(1).await;

            audience.start_listening();
            rig.waker.wake();
            until_marked(&rig.ledger, &["newer", "older"]).await;

            assert_eq!(announced_ids(&rig.recorder), ["older", "newer"]);
        }

        #[rstest::rstest]
        #[case::history(|| fresh("arrived", DonationOrigin::History), &[], Some(false))]
        #[case::live(
            || donation("arrived", DonationOrigin::Live, Duration::ZERO),
            &["arrived"],
            Some(true)
        )]
        #[case::test(|| fresh("arrived", DonationOrigin::Test), &["arrived"], None)]
        #[tokio::test]
        async fn holds_only_pre_startup(
            #[case] arriving: fn() -> Donation,
            #[case] published: &[&str],
            #[case] marked: Option<bool>,
        ) {
            let rig = held_rig(seen_provider(), ScriptedAudience::new(false));

            rig.ingest
                .drain(provider(), stream_of(vec![Ok(arriving())]))
                .await;

            assert_eq!(
                (
                    announced_ids(&rig.recorder),
                    rig.ledger.announced("arrived")
                ),
                (
                    published.iter().map(|id| (*id).to_owned()).collect(),
                    marked
                )
            );
        }

        #[tokio::test]
        async fn relisted_held_donation_announced_once() {
            let audience = ScriptedAudience::new(false);
            let rig = held_rig(
                Ledger::holding(vec![missed("missed", Duration::minutes(5))]),
                Arc::clone(&audience),
            );
            rig.ingest.recover_unannounced().await;
            rig.ingest
                .drain(
                    provider(),
                    stream_of(vec![Ok(donation(
                        "missed",
                        DonationOrigin::History,
                        Duration::minutes(5),
                    ))]),
                )
                .await;

            audience.start_listening();
            rig.waker.wake();
            until_marked(&rig.ledger, &["missed"]).await;

            assert_eq!(announced_ids(&rig.recorder), ["missed"]);
        }

        #[tokio::test]
        async fn wake_during_audience_query_not_lost() {
            let (audience, open_gate) = ScriptedAudience::gated(false);
            let rig = held_rig(
                Ledger::holding(vec![missed("missed", Duration::minutes(5))]),
                Arc::clone(&audience),
            );
            rig.ingest.recover_unannounced().await;
            audience.asked_at_least(1).await;

            audience.start_listening();
            rig.waker.wake();
            open_gate.send(()).unwrap();
            until_marked(&rig.ledger, &["missed"]).await;

            assert_eq!(announced_ids(&rig.recorder), ["missed"]);
        }
    }
}
