use crate::error::OverlayDeliveryError;
use forge_types::{
    EventId, LatestScope, LatestValue, LatestValueReader, PlatformId, RecoverRwLock, Shared,
    Variant,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use forge_events::{Event, EventPublisher, EventSource, LatestChanged, TypedEvent};
use forge_storage::{LatestRecord, LatestValueRepo, StorageError};
use time::OffsetDateTime;
use tokio::sync::Mutex as AsyncMutex;

use crate::latest::feeds::{FeedContext, SlotReading};
use crate::latest::slots::{LATEST_SLOTS, LatestSlotDeclaration, SlotRetention, slot_declaration};

const STORAGE_OP_TIMEOUT: Duration = Duration::from_secs(5);
const PERSIST_ATTEMPTS: u32 = 3;
const PERSIST_RETRY_DELAY: Duration = Duration::from_millis(500);

type SlotValues = BTreeMap<String, LatestValue>;

#[derive(Clone)]
pub struct LatestValues {
    values: Arc<RwLock<HashMap<&'static str, SlotValues>>>,
    repo: Arc<dyn LatestValueRepo>,
    publisher: Arc<dyn EventPublisher>,
    anonymous_name: Shared<String>,
    store_writes: Arc<AsyncMutex<()>>,
}

impl LatestValues {
    pub async fn load(
        repo: Arc<dyn LatestValueRepo>,
        publisher: Arc<dyn EventPublisher>,
        anonymous_name: Shared<String>,
    ) -> Self {
        let mut values = HashMap::new();
        for declaration in LATEST_SLOTS {
            if declaration.retention == SlotRetention::SurvivesRestart {
                values.insert(
                    declaration.slot,
                    stored_values(repo.as_ref(), declaration).await,
                );
            }
        }
        Self {
            values: Arc::new(RwLock::new(values)),
            repo,
            publisher,
            anonymous_name,
            store_writes: Arc::default(),
        }
    }

    pub fn latest(&self, slot: &str, scope: LatestScope<'_>) -> Option<LatestValue> {
        let values = self.values.read_recover();
        let slot_values = values.get(slot)?;
        match scope {
            LatestScope::Platform(platform) => slot_values.get(platform).cloned(),
            LatestScope::MostRecentAcrossPlatforms => most_recent(slot_values).cloned(),
        }
    }

    pub async fn reset(&self, slot: &str) -> Result<(), OverlayDeliveryError> {
        let declaration = slot_declaration(slot)
            .ok_or_else(|| OverlayDeliveryError::UnknownLatestSlot(slot.to_owned()))?;
        let _store_write = self.store_writes.lock().await;
        if declaration.retention == SlotRetention::SurvivesRestart {
            with_timeout(self.repo.reset_slot(declaration.slot)).await?;
        }
        let removed = {
            let mut values = self.values.write_recover();
            values
                .remove(declaration.slot)
                .is_some_and(|slot_values| !slot_values.is_empty())
        };
        if removed {
            self.announce(
                LatestChanged {
                    slot: declaration.slot.to_owned(),
                    platform: None,
                    merged_changed: true,
                    cleared: true,
                },
                None,
            );
        }
        Ok(())
    }

    pub async fn forget_platform(&self, platform: PlatformId, occurred_before: OffsetDateTime) {
        let label = platform.as_str();
        let _store_write = self.store_writes.lock().await;
        let forgotten: Vec<(&'static str, bool)> = {
            let mut values = self.values.write_recover();
            values
                .iter_mut()
                .filter_map(|(slot, slot_values)| {
                    let before = merged_identity(slot_values);
                    slot_values
                        .get(label)
                        .filter(|value| value.occurred_at() < occurred_before)?;
                    slot_values.remove(label)?;
                    Some((*slot, before != merged_identity(slot_values)))
                })
                .collect()
        };
        for (slot, merged_changed) in forgotten {
            self.announce(
                LatestChanged {
                    slot: slot.to_owned(),
                    platform: Some(label.to_owned()),
                    merged_changed,
                    cleared: true,
                },
                None,
            );
        }
    }

    pub(crate) async fn project(&self, event: &Event) {
        if event.is_rehearsal() {
            return;
        }
        let anonymous_name = self.anonymous_name.load();
        let context = FeedContext {
            anonymous_name: anonymous_name.as_str(),
        };
        for declaration in LATEST_SLOTS {
            for feed in declaration
                .feeds
                .iter()
                .filter(|feed| feed.kind == event.kind)
            {
                if let Some(reading) = (feed.read)(event, &context) {
                    self.settle(declaration, reading, event.id).await;
                }
            }
        }
    }

    async fn settle(
        &self,
        declaration: &'static LatestSlotDeclaration,
        reading: SlotReading,
        cause: EventId,
    ) {
        match reading {
            SlotReading::Value(value) => self.accept(declaration, value, cause).await,
            SlotReading::Ended { platform } => {
                if declaration.retention == SlotRetention::LiveOnly {
                    self.end(declaration.slot, platform, cause);
                }
            }
        }
    }

    async fn accept(
        &self,
        declaration: &'static LatestSlotDeclaration,
        value: LatestValue,
        cause: EventId,
    ) {
        let _store_write = self.store_writes.lock().await;
        if !self.is_newer(declaration.slot, &value) {
            return;
        }
        if declaration.retention == SlotRetention::SurvivesRestart
            && !self.persist(declaration.slot, &value).await
        {
            return;
        }
        let platform = value.platform().to_owned();
        let merged_changed = {
            let mut values = self.values.write_recover();
            let slot_values = values.entry(declaration.slot).or_default();
            let before = merged_identity(slot_values);
            slot_values.insert(platform.clone(), value);
            before != merged_identity(slot_values)
        };
        self.announce(
            LatestChanged {
                slot: declaration.slot.to_owned(),
                platform: Some(platform),
                merged_changed,
                cleared: false,
            },
            Some(cause),
        );
    }

    fn end(&self, slot: &'static str, platform: String, cause: EventId) {
        let merged_changed = {
            let mut values = self.values.write_recover();
            let Some(slot_values) = values.get_mut(slot) else {
                return;
            };
            let before = merged_identity(slot_values);
            if slot_values.remove(&platform).is_none() {
                return;
            }
            before != merged_identity(slot_values)
        };
        self.announce(
            LatestChanged {
                slot: slot.to_owned(),
                platform: Some(platform),
                merged_changed,
                cleared: true,
            },
            Some(cause),
        );
    }

    fn is_newer(&self, slot: &str, value: &LatestValue) -> bool {
        let values = self.values.read_recover();
        values
            .get(slot)
            .and_then(|slot_values| slot_values.get(value.platform()))
            .is_none_or(|stored| value.occurred_at() > stored.occurred_at())
    }

    async fn persist(&self, slot: &str, value: &LatestValue) -> bool {
        let record = LatestRecord {
            slot: slot.to_owned(),
            platform: value.platform().to_owned(),
            payload: value.to_variant().to_json(),
            occurred_at: value.occurred_at(),
            updated_at: OffsetDateTime::now_utc(),
        };
        let mut attempt = 1;
        loop {
            match with_timeout(self.repo.upsert_if_newer(&record)).await {
                Ok(stored) => return stored,
                Err(error) if attempt >= PERSIST_ATTEMPTS => {
                    tracing::error!(
                        slot,
                        platform = %value.platform(),
                        error = %error,
                        "latest value could not be saved; it shows until restart"
                    );
                    return true;
                }
                Err(error) => {
                    tracing::warn!(slot, attempt, error = %error, "saving a latest value failed; retrying");
                    attempt += 1;
                    tokio::time::sleep(PERSIST_RETRY_DELAY).await;
                }
            }
        }
    }

    fn announce(&self, change: LatestChanged, cause: Option<EventId>) {
        change.publish(self.publisher.as_ref(), EventSource::Core, cause);
    }
}

impl LatestValueReader for LatestValues {
    fn latest(&self, slot: &str, scope: LatestScope<'_>) -> Option<LatestValue> {
        LatestValues::latest(self, slot, scope)
    }
}

fn most_recent(slot_values: &SlotValues) -> Option<&LatestValue> {
    slot_values.values().max_by_key(|value| value.occurred_at())
}

fn merged_identity(slot_values: &SlotValues) -> Option<(String, OffsetDateTime)> {
    most_recent(slot_values).map(|value| (value.platform().to_owned(), value.occurred_at()))
}

async fn with_timeout<T>(
    operation: impl Future<Output = Result<T, StorageError>>,
) -> Result<T, StorageError> {
    tokio::time::timeout(STORAGE_OP_TIMEOUT, operation)
        .await
        .unwrap_or_else(|_| {
            Err(StorageError::Connection {
                reason: "latest value storage timed out".to_owned(),
            })
        })
}

async fn stored_values(
    repo: &dyn LatestValueRepo,
    declaration: &LatestSlotDeclaration,
) -> SlotValues {
    let records = match with_timeout(repo.list_slot(declaration.slot)).await {
        Ok(records) => records,
        Err(error) => {
            tracing::warn!(slot = declaration.slot, error = %error, "stored latest values unreadable; slot starts empty");
            return SlotValues::new();
        }
    };
    records
        .into_iter()
        .filter_map(|record| match Variant::from_json(record.payload) {
            Ok(Variant::Object(fields)) => Some((
                record.platform.clone(),
                LatestValue::new(record.platform, record.occurred_at, fields),
            )),
            _ => {
                tracing::warn!(
                    slot = declaration.slot,
                    platform = %record.platform,
                    "stored latest value is malformed; skipped"
                );
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use forge_events::{DonationReceived, EventSource, NowPlaying, PlaybackState};
    use forge_types::{
        CurrencyCode, DonorVisibility, IntegrationId, LATEST_DONATION_SLOT, NOW_PLAYING_SLOT,
        latest_fields,
    };
    use rstest::rstest;
    use serde_json::json;
    use tokio::sync::Notify;
    use tracing::Level;

    use super::*;

    use crate::latest::feeds::CHEER_KIND;
    use forge_events::test_support::CapturingPublisher;
    use forge_test_support::log_capture::capture;

    const ANONYMOUS: &str = "Anonymous donor";
    const BASE_UNIX: i64 = 1_790_000_000;

    #[derive(Default)]
    struct Store {
        rows: Mutex<Vec<LatestRecord>>,
        upserts: Mutex<Vec<LatestRecord>>,
        upsert_replies: Mutex<VecDeque<Result<bool, StorageError>>>,
        resets: Mutex<Vec<String>>,
        list_fails: bool,
        reset_fails: bool,
        held_save: Option<Arc<HeldCall>>,
        held_reset: Option<Arc<HeldCall>>,
    }

    #[derive(Default)]
    struct HeldCall {
        entered: Notify,
        release: Notify,
    }

    impl HeldCall {
        async fn hold(&self) {
            self.entered.notify_one();
            self.release.notified().await;
        }
    }

    fn storage_failure() -> StorageError {
        StorageError::Connection {
            reason: "disk unplugged".to_owned(),
        }
    }

    impl Store {
        fn holding(rows: Vec<LatestRecord>) -> Self {
            Self {
                rows: Mutex::new(rows),
                ..Self::default()
            }
        }

        fn replying(replies: Vec<Result<bool, StorageError>>) -> Self {
            Self {
                upsert_replies: Mutex::new(replies.into()),
                ..Self::default()
            }
        }

        fn upsert_count(&self) -> usize {
            self.upserts.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl LatestValueRepo for Store {
        async fn upsert_if_newer(&self, record: &LatestRecord) -> Result<bool, StorageError> {
            if let Some(held) = &self.held_save {
                held.hold().await;
            }
            self.upserts.lock().unwrap().push(record.clone());
            self.upsert_replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(true))
        }

        async fn list_slot(&self, slot: &str) -> Result<Vec<LatestRecord>, StorageError> {
            if self.list_fails {
                return Err(storage_failure());
            }
            Ok(self
                .rows
                .lock()
                .unwrap()
                .iter()
                .filter(|row| row.slot == slot)
                .cloned()
                .collect())
        }

        async fn reset_slot(&self, slot: &str) -> Result<u64, StorageError> {
            if self.reset_fails {
                return Err(storage_failure());
            }
            if let Some(held) = &self.held_reset {
                held.hold().await;
            }
            self.resets.lock().unwrap().push(slot.to_owned());
            Ok(1)
        }
    }

    async fn rig(store: Store) -> (LatestValues, Arc<Store>, Arc<CapturingPublisher>) {
        let store = Arc::new(store);
        let recorder = Arc::new(CapturingPublisher::default());
        let values = LatestValues::load(
            Arc::clone(&store) as Arc<dyn LatestValueRepo>,
            Arc::clone(&recorder) as Arc<dyn EventPublisher>,
            Shared::new(ANONYMOUS.to_owned()),
        )
        .await;
        (values, store, recorder)
    }

    fn at(offset_secs: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(BASE_UNIX + offset_secs).unwrap()
    }

    fn donation(provider: &str, donor: &str, offset_secs: i64, test: bool) -> Event {
        donation_at(provider, donor, at(offset_secs), test)
    }

    fn donation_at(provider: &str, donor: &str, occurred_at: OffsetDateTime, test: bool) -> Event {
        DonationReceived {
            provider: IntegrationId::new(provider),
            donation_id: format!("{provider}-{donor}"),
            donor_name: donor.to_owned(),
            donor_visibility: DonorVisibility::Named,
            message: Some("a private message".to_owned()),
            amount_micros: 12_500_000,
            currency: CurrencyCode::parse("UAH").unwrap(),
            occurred_at,
            is_test: test,
        }
        .into_event(EventSource::Donation, None)
    }

    fn cheer(login: &str, offset_secs: i64) -> Event {
        let mut event = Event::new(
            EventSource::Twitch,
            CHEER_KIND,
            json!({
                "bits": 500,
                "is_anonymous": false,
                "message": "cheer500",
                "user": { "id": "1", "login": login, "display_name": login },
            }),
        );
        event.timestamp = at(offset_secs);
        event
    }

    fn now_playing(producer: &str, state: PlaybackState, title: &str) -> Event {
        NowPlaying {
            producer: IntegrationId::new(producer),
            state,
            title: title.to_owned(),
            artist: "Artist".to_owned(),
            album: None,
            art: None,
            occurred_at: OffsetDateTime::now_utc(),
        }
        .into_event(EventSource::Server, None)
    }

    fn user_name(value: Option<LatestValue>) -> Option<String> {
        value.and_then(|value| match value.fields().get(latest_fields::USER_NAME) {
            Some(Variant::String(name)) => Some(name.clone()),
            _ => None,
        })
    }

    fn merged_donor(values: &LatestValues) -> Option<String> {
        user_name(values.latest(LATEST_DONATION_SLOT, LatestScope::MostRecentAcrossPlatforms))
    }

    fn stored_row(slot: &str, platform: &str, payload: serde_json::Value) -> LatestRecord {
        LatestRecord {
            slot: slot.to_owned(),
            platform: platform.to_owned(),
            payload,
            occurred_at: at(0),
            updated_at: at(0),
        }
    }

    fn changes(recorder: &CapturingPublisher) -> Vec<LatestChanged> {
        recorder
            .events()
            .iter()
            .map(|event| LatestChanged::from_event(event).expect("only latest.changed"))
            .collect()
    }

    fn donatello_change(merged_changed: bool) -> LatestChanged {
        LatestChanged {
            slot: LATEST_DONATION_SLOT.to_owned(),
            platform: Some("donatello".to_owned()),
            merged_changed,
            cleared: false,
        }
    }

    fn rehearsal(replay: bool) -> Event {
        let mut event = cheer("rehearsal", 30);
        if replay {
            event.replay = true;
        } else {
            event.payload["test"] = json!(true);
        }
        event
    }

    fn now_playing_title(values: &LatestValues, scope: LatestScope<'_>) -> Option<String> {
        values.latest(NOW_PLAYING_SLOT, scope).and_then(|value| {
            match value.fields().get(latest_fields::TITLE) {
                Some(Variant::String(title)) => Some(title.clone()),
                _ => None,
            }
        })
    }

    mod project {
        use super::*;

        #[tokio::test]
        async fn stores_accepted_donation() {
            let (values, store, _recorder) = rig(Store::default()).await;

            values
                .project(&donation("donatello", "Olena", 10, false))
                .await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(store.upsert_count(), 1);
        }

        #[tokio::test]
        async fn announces_change_caused_by_donation_event() {
            let (values, _store, recorder) = rig(Store::default()).await;
            let event = donation("donatello", "Olena", 10, false);

            values.project(&event).await;

            let announced = recorder.events();
            assert_eq!(announced.len(), 1);
            assert_eq!(announced[0].caused_by, Some(event.id));
            assert_eq!(
                LatestChanged::from_event(&announced[0]),
                Some(donatello_change(true))
            );
        }

        #[rstest]
        #[case::replayed(rehearsal(true))]
        #[case::test_marked(rehearsal(false))]
        #[tokio::test]
        async fn ignores_rehearsal_event(#[case] event: Event) {
            let (values, store, recorder) = rig(Store::default()).await;
            values
                .project(&donation("donatello", "Olena", 10, false))
                .await;

            values.project(&event).await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(store.upsert_count(), 1);
            assert_eq!(recorder.events().len(), 1);
        }

        #[rstest]
        #[case::older(at(9))]
        #[case::equal(at(10))]
        #[case::same_millisecond(at(10) + time::Duration::nanoseconds(400_000))]
        #[tokio::test]
        async fn rejects_value_not_strictly_newer(#[case] occurred_at: OffsetDateTime) {
            let (values, store, recorder) = rig(Store::default()).await;
            values
                .project(&donation_at("donatello", "Olena", at(10), false))
                .await;

            values
                .project(&donation_at("donatello", "Taras", occurred_at, false))
                .await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(store.upsert_count(), 1);
            assert_eq!(recorder.events().len(), 1);
        }

        #[tokio::test]
        async fn one_millisecond_newer_value_replaces_record() {
            let (values, _store, recorder) = rig(Store::default()).await;
            let first = at(10);
            values
                .project(&donation_at("donatello", "Olena", first, false))
                .await;

            values
                .project(&donation_at(
                    "donatello",
                    "Taras",
                    first + time::Duration::milliseconds(1),
                    false,
                ))
                .await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Taras"));
            assert_eq!(recorder.events().len(), 2);
        }

        #[tokio::test]
        async fn changes_nothing_when_storage_holds_newer_value() {
            let (values, store, recorder) = rig(Store::replying(vec![Ok(false)])).await;

            values
                .project(&donation("donatello", "Olena", 10, false))
                .await;

            assert_eq!(store.upsert_count(), 1);
            assert_eq!(merged_donor(&values), None);
            assert!(recorder.events().is_empty());
        }

        #[tokio::test]
        async fn merged_flag_tracks_most_recent_platform() {
            let (values, _store, recorder) = rig(Store::default()).await;

            values
                .project(&donation("donatello", "Olena", 20, false))
                .await;
            values
                .project(&donation("monobank", "Taras", 10, false))
                .await;
            values.project(&cheer("generous_one", 30)).await;
            values
                .project(&donation("monobank", "Ivan", 25, false))
                .await;

            let flags: Vec<(Option<String>, bool)> = changes(&recorder)
                .into_iter()
                .map(|change| (change.platform, change.merged_changed))
                .collect();
            assert_eq!(
                flags,
                [
                    (Some("donatello".to_owned()), true),
                    (Some("monobank".to_owned()), false),
                    (Some("twitch".to_owned()), true),
                    (Some("monobank".to_owned()), false),
                ]
            );
        }
    }

    mod latest {
        use super::*;

        async fn two_platforms() -> LatestValues {
            let (values, _store, _recorder) = rig(Store::default()).await;
            values
                .project(&donation("donatello", "Olena", 20, false))
                .await;
            values
                .project(&donation("monobank", "Taras", 10, false))
                .await;
            values
        }

        #[tokio::test]
        async fn platform_scope_reads_that_platform() {
            let values = two_platforms().await;

            assert_eq!(
                user_name(values.latest(LATEST_DONATION_SLOT, LatestScope::Platform("monobank")))
                    .as_deref(),
                Some("Taras")
            );
        }

        #[tokio::test]
        async fn merged_scope_reads_newest_platform() {
            let values = two_platforms().await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
        }
    }

    mod now_playing {
        use super::*;

        async fn two_producers_then_spotify_stops() -> (LatestValues, Arc<CapturingPublisher>) {
            let (values, _store, recorder) = rig(Store::default()).await;
            values
                .project(&now_playing("spotify", PlaybackState::Playing, "Song A"))
                .await;
            values
                .project(&now_playing("companion", PlaybackState::Playing, "Song B"))
                .await;

            values
                .project(&now_playing("spotify", PlaybackState::Stopped, ""))
                .await;
            (values, recorder)
        }

        #[tokio::test]
        async fn stopped_playback_clears_its_producer() {
            let (values, _recorder) = two_producers_then_spotify_stops().await;

            assert_eq!(
                now_playing_title(&values, LatestScope::Platform("spotify")),
                None
            );
        }

        #[tokio::test]
        async fn stopped_playback_keeps_other_producer() {
            let (values, _recorder) = two_producers_then_spotify_stops().await;

            assert_eq!(
                now_playing_title(&values, LatestScope::MostRecentAcrossPlatforms).as_deref(),
                Some("Song B")
            );
        }

        #[tokio::test]
        async fn stopped_playback_announces_cleared_producer() {
            let (_values, recorder) = two_producers_then_spotify_stops().await;

            let last = changes(&recorder).pop().unwrap();
            assert_eq!(last.platform.as_deref(), Some("spotify"));
            assert!(last.cleared);
        }

        #[tokio::test]
        async fn stopped_playback_without_record_publishes_nothing() {
            let (values, _store, recorder) = rig(Store::default()).await;
            values
                .project(&now_playing("companion", PlaybackState::Playing, "Song B"))
                .await;

            values
                .project(&now_playing("spotify", PlaybackState::Stopped, ""))
                .await;

            assert_eq!(recorder.events().len(), 1);
        }

        #[tokio::test]
        async fn is_never_written_to_storage() {
            let (values, store, recorder) = rig(Store::default()).await;

            values
                .project(&now_playing("spotify", PlaybackState::Playing, "Song A"))
                .await;

            assert_eq!(store.upsert_count(), 0);
            assert_eq!(recorder.events().len(), 1);
        }
    }

    fn paused_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
    }

    fn project_on_paused_clock(values: &LatestValues, event: &Event) {
        paused_runtime().block_on(values.project(event));
    }

    fn rig_blocking(store: Store) -> (LatestValues, Arc<Store>, Arc<CapturingPublisher>) {
        paused_runtime().block_on(rig(store))
    }

    fn failing(times: usize) -> Store {
        Store::replying((0..times).map(|_| Err(storage_failure())).collect())
    }

    mod persist {
        use super::*;

        #[test]
        fn exhausted_saves_try_every_attempt() {
            let (values, store, _recorder) = rig_blocking(failing(PERSIST_ATTEMPTS as usize));

            project_on_paused_clock(&values, &donation("donatello", "Olena", 10, false));

            assert_eq!(store.upsert_count(), PERSIST_ATTEMPTS as usize);
        }

        #[test]
        fn exhausted_saves_still_show_value() {
            let (values, _store, _recorder) = rig_blocking(failing(PERSIST_ATTEMPTS as usize));

            project_on_paused_clock(&values, &donation("donatello", "Olena", 10, false));

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
        }

        #[test]
        fn exhausted_saves_still_announce_change() {
            let (values, _store, recorder) = rig_blocking(failing(PERSIST_ATTEMPTS as usize));

            project_on_paused_clock(&values, &donation("donatello", "Olena", 10, false));

            assert_eq!(changes(&recorder), [donatello_change(true)]);
        }

        #[test]
        fn exhausted_saves_log_one_error_without_donor_name() {
            let (values, _store, _recorder) = rig_blocking(failing(PERSIST_ATTEMPTS as usize));

            let (_, lines) = capture(Level::WARN, || {
                project_on_paused_clock(&values, &donation("donatello", "Olena", 10, false));
            });

            let errors: Vec<_> = lines
                .iter()
                .filter(|line| line.level == Level::ERROR)
                .collect();
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].field("platform"), Some("donatello"));
            assert!(!lines.iter().any(|line| line.mentions("Olena")));
        }

        #[test]
        fn save_succeeding_on_last_attempt_logs_no_error() {
            let (values, store, _recorder) = rig_blocking(Store::replying(vec![
                Err(storage_failure()),
                Err(storage_failure()),
                Ok(true),
            ]));

            let (_, lines) = capture(Level::WARN, || {
                project_on_paused_clock(&values, &donation("donatello", "Olena", 10, false));
            });

            assert_eq!(store.upsert_count(), PERSIST_ATTEMPTS as usize);
            assert!(!lines.iter().any(|line| line.level == Level::ERROR));
        }
    }

    mod reset {
        use super::*;

        async fn two_platforms_reset() -> (LatestValues, Arc<CapturingPublisher>) {
            let (values, _store, recorder) = rig(Store::default()).await;
            values
                .project(&donation("donatello", "Olena", 20, false))
                .await;
            values
                .project(&donation("monobank", "Taras", 10, false))
                .await;

            values.reset(LATEST_DONATION_SLOT).await.unwrap();
            (values, recorder)
        }

        #[tokio::test]
        async fn rejects_unknown_slot() {
            let (values, _store, _recorder) = rig(Store::default()).await;

            let result = values.reset("no_such_slot").await;

            assert!(
                matches!(result, Err(OverlayDeliveryError::UnknownLatestSlot(slot)) if slot == "no_such_slot")
            );
        }

        #[tokio::test]
        async fn unknown_slot_leaves_storage_untouched() {
            let (values, store, _recorder) = rig(Store::default()).await;

            values.reset("no_such_slot").await.unwrap_err();

            assert!(store.resets.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn empty_slot_resets_storage_and_publishes_nothing() {
            let (values, store, recorder) = rig(Store::default()).await;

            values.reset(LATEST_DONATION_SLOT).await.unwrap();

            assert_eq!(*store.resets.lock().unwrap(), [LATEST_DONATION_SLOT]);
            assert!(recorder.events().is_empty());
        }

        #[tokio::test]
        async fn clears_every_platform() {
            let (values, _recorder) = two_platforms_reset().await;

            assert_eq!(merged_donor(&values), None);
        }

        #[tokio::test]
        async fn announces_uncaused_whole_slot_change() {
            let (_values, recorder) = two_platforms_reset().await;

            let announced = recorder.events().pop().unwrap();
            assert_eq!(announced.caused_by, None);
            assert_eq!(
                LatestChanged::from_event(&announced),
                Some(LatestChanged {
                    slot: LATEST_DONATION_SLOT.to_owned(),
                    platform: None,
                    merged_changed: true,
                    cleared: true,
                })
            );
        }

        #[tokio::test]
        async fn arriving_during_save_clears_value_being_saved() {
            let held = Arc::new(HeldCall::default());
            let (values, _store, _recorder) = rig(Store {
                held_save: Some(Arc::clone(&held)),
                ..Store::default()
            })
            .await;
            let event = donation("donatello", "Olena", 10, false);

            tokio::join!(values.project(&event), async {
                held.entered.notified().await;
                let reset = values.reset(LATEST_DONATION_SLOT);
                tokio::pin!(reset);
                tokio::select! {
                    biased;
                    _ = &mut reset => panic!("a reset must wait for the save in flight"),
                    () = std::future::ready(()) => {}
                }
                held.release.notify_one();
                reset.await.unwrap();
            });

            assert_eq!(merged_donor(&values), None);
        }

        #[tokio::test]
        async fn value_arriving_mid_reset_survives() {
            let held = Arc::new(HeldCall::default());
            let (values, store, _recorder) = rig(Store {
                held_reset: Some(Arc::clone(&held)),
                ..Store::default()
            })
            .await;
            let event = donation("donatello", "Olena", 10, false);

            tokio::join!(
                async { values.reset(LATEST_DONATION_SLOT).await.unwrap() },
                async {
                    held.entered.notified().await;
                    let project = values.project(&event);
                    tokio::pin!(project);
                    tokio::select! {
                        biased;
                        () = &mut project => panic!("a save must wait for the reset in flight"),
                        () = std::future::ready(()) => {}
                    }
                    held.release.notify_one();
                    project.await;
                }
            );

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(store.upsert_count(), 1);
        }

        #[tokio::test]
        async fn storage_refusal_keeps_value() {
            let (values, _store, recorder) = rig(Store {
                reset_fails: true,
                ..Store::default()
            })
            .await;
            values
                .project(&donation("donatello", "Olena", 20, false))
                .await;

            let result = values.reset(LATEST_DONATION_SLOT).await;

            assert!(matches!(result, Err(OverlayDeliveryError::Storage(_))));
            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(recorder.events().len(), 1);
        }
    }

    mod load {
        use super::*;

        #[rstest]
        #[case::valid_row(json!({ "user_name": "Olena" }), Some("Olena"))]
        #[case::malformed_row(json!("not an object"), None)]
        #[tokio::test]
        async fn restores_only_well_formed_rows(
            #[case] payload: serde_json::Value,
            #[case] expected: Option<&str>,
        ) {
            let (values, _store, _recorder) = rig(Store::holding(vec![stored_row(
                LATEST_DONATION_SLOT,
                "donatello",
                payload,
            )]))
            .await;

            assert_eq!(
                user_name(values.latest(LATEST_DONATION_SLOT, LatestScope::Platform("donatello")))
                    .as_deref(),
                expected
            );
        }

        #[tokio::test]
        async fn restored_value_rejects_older_late_arrival() {
            let (values, store, recorder) = rig(Store::holding(vec![stored_row(
                LATEST_DONATION_SLOT,
                "donatello",
                json!({ "user_name": "Olena" }),
            )]))
            .await;

            values
                .project(&donation("donatello", "Taras", -60, false))
                .await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
            assert_eq!(store.upsert_count(), 0);
            assert!(recorder.events().is_empty());
        }

        #[tokio::test]
        async fn unreadable_storage_starts_slot_empty() {
            let (values, _store, _recorder) = rig(Store {
                list_fails: true,
                ..Store::default()
            })
            .await;

            assert_eq!(merged_donor(&values), None);
        }

        #[tokio::test]
        async fn skips_stored_rows_of_live_only_slot() {
            let (values, _store, _recorder) = rig(Store::holding(vec![stored_row(
                NOW_PLAYING_SLOT,
                "spotify",
                json!({ "title": "Song A" }),
            )]))
            .await;

            assert_eq!(
                now_playing_title(&values, LatestScope::MostRecentAcrossPlatforms),
                None
            );
        }
    }

    mod forget_platform {
        use super::*;

        async fn forget_twitch(
            twitch_offset: i64,
            donatello_offset: i64,
        ) -> (LatestValues, Vec<LatestChanged>) {
            let (values, _store, recorder) = rig(Store::default()).await;
            values.project(&cheer("generous_one", twitch_offset)).await;
            values
                .project(&donation("donatello", "Olena", donatello_offset, false))
                .await;
            let announced_before = recorder.events().len();

            values.forget_platform(PlatformId::Twitch, at(60)).await;

            (values, changes(&recorder).split_off(announced_before))
        }

        #[tokio::test]
        async fn clears_value_of_forgotten_platform() {
            let (values, _announced) = forget_twitch(30, 20).await;

            assert_eq!(
                values.latest(LATEST_DONATION_SLOT, LatestScope::Platform("twitch")),
                None
            );
        }

        #[tokio::test]
        async fn keeps_other_platform_value() {
            let (values, _announced) = forget_twitch(30, 20).await;

            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
        }

        #[rstest]
        #[case::forgotten_was_merged_newest(30, 20, true)]
        #[case::other_stays_merged_newest(20, 30, false)]
        #[tokio::test]
        async fn announces_cleared_platform(
            #[case] twitch_offset: i64,
            #[case] donatello_offset: i64,
            #[case] merged_changed: bool,
        ) {
            let (_values, announced) = forget_twitch(twitch_offset, donatello_offset).await;

            assert_eq!(
                announced,
                [LatestChanged {
                    slot: LATEST_DONATION_SLOT.to_owned(),
                    platform: Some("twitch".to_owned()),
                    merged_changed,
                    cleared: true,
                }]
            );
        }

        #[tokio::test]
        async fn announces_nothing_without_values() {
            let (values, _store, recorder) = rig(Store::default()).await;
            values
                .project(&donation("donatello", "Olena", 20, false))
                .await;
            let announced_before = recorder.events().len();

            values.forget_platform(PlatformId::Kick, at(60)).await;

            assert_eq!(recorder.events().len(), announced_before);
            assert_eq!(merged_donor(&values).as_deref(), Some("Olena"));
        }

        #[rstest]
        #[case::bound_before_value(29, true)]
        #[case::bound_at_value(30, true)]
        #[case::bound_after_value(31, false)]
        #[tokio::test]
        async fn keeps_value_occurred_at_or_after_bound(
            #[case] bound_offset: i64,
            #[case] kept: bool,
        ) {
            let (values, _store, recorder) = rig(Store::default()).await;
            values.project(&cheer("generous_one", 30)).await;
            let announced_before = recorder.events().len();

            values
                .forget_platform(PlatformId::Twitch, at(bound_offset))
                .await;

            assert_eq!(
                (
                    values
                        .latest(LATEST_DONATION_SLOT, LatestScope::Platform("twitch"))
                        .is_some(),
                    recorder.events().len() == announced_before
                ),
                (kept, kept),
                "a kept value must also stay unannounced"
            );
        }
    }
}
