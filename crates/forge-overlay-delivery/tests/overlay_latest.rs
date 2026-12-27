#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use crate::support;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use forge_bus::{BusTunables, EventBus, NullEventLogRepo};
use forge_events::{Event, EventSource, LatestChanged, TypedEvent};
use forge_overlay::{SampleContext, effective_overlay_config};
use forge_overlay_delivery::{
    OverlayConnectListener, OverlayDeliveryError, OverlayFrameSink, OverlayPage, OverlayReceivers,
    OverlaySampleSource, OverlaySendOptions, OverlayServiceHandle, OverlayServiceParts,
    spawn_latest_overlay_feed,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo,
};
use forge_types::{
    ArgStack, LATEST_DONATION_SLOT, LatestScope, LatestValue, LatestValueReader, NOW_PLAYING_SLOT,
    Variant, latest_fields,
};
use serde_json::Value;
use time::OffsetDateTime;

const LATEST_KIND: &str = "overlay.latest";
const ALERT_KIND: &str = "overlay.alert";
const HEADLINE: &str = "headline";
const PLACEHOLDER: &str = "placeholder";
const LIVE_DONOR: &str = "Olena";
const LIVE_TRACK: &str = "Night Bus";
const STALE_RETAINED: &str = "stale retained";
const SAMPLE_DONOR: &str = "PixelPal";
const PREVIEW_HOLD: Duration =
    Duration::from_secs(forge_overlay::DEFAULT_DISPLAY_SECS.unsigned_abs());
const WAIT_BOUND: Duration = Duration::from_secs(30);

async fn bounded<F: std::future::Future>(work: F) -> F::Output {
    tokio::time::timeout(WAIT_BOUND, work)
        .await
        .expect("the overlay service finished within the bound")
}

#[derive(Default)]
struct RecordingSink {
    frames: Mutex<Vec<(OverlayId, Value)>>,
}

impl RecordingSink {
    fn headlines_for(&self, id: &str) -> Vec<String> {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .filter(|(identity, _)| identity.as_str() == id)
            .map(|(_, content)| content[HEADLINE].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    fn identities(&self) -> Vec<String> {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .map(|(identity, _)| identity.as_str().to_owned())
            .collect()
    }

    fn count(&self) -> usize {
        self.frames.lock().unwrap().len()
    }
}

#[async_trait]
impl OverlayFrameSink for RecordingSink {
    async fn deliver_content(
        &self,
        identity: &OverlayId,
        content: Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        self.frames
            .lock()
            .unwrap()
            .push((identity.clone(), content));
        OverlayReceivers {
            sources: 1,
            preview_tabs: 0,
        }
    }

    async fn deliver_content_to_page(
        &self,
        identity: &OverlayId,
        _: OverlayPage,
        content: Value,
    ) -> OverlayReceivers {
        self.deliver_content(identity, content, None).await
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}
}

#[derive(Default)]
struct SlotStore(Mutex<HashMap<String, LatestValue>>);

impl SlotStore {
    fn fill(&self, slot: &str, field: &str, text: &str) {
        let value = LatestValue::new(
            "donatello",
            OffsetDateTime::UNIX_EPOCH,
            BTreeMap::from([(field.to_owned(), Variant::String(text.to_owned()))]),
        );
        self.0.lock().unwrap().insert(slot.to_owned(), value);
    }
}

impl LatestValueReader for SlotStore {
    fn latest(&self, slot: &str, scope: LatestScope<'_>) -> Option<LatestValue> {
        let held = self.0.lock().unwrap().get(slot).cloned()?;
        match scope {
            LatestScope::Platform(platform) if platform != held.platform() => None,
            _ => Some(held),
        }
    }
}

struct Overlay {
    id: &'static str,
    kind_id: &'static str,
    slot: Option<&'static str>,
    platform: &'static str,
    enabled: bool,
}

const fn latest(id: &'static str, slot: &'static str) -> Overlay {
    Overlay {
        id,
        kind_id: LATEST_KIND,
        slot: Some(slot),
        platform: "",
        enabled: true,
    }
}

struct NeutralSamples;

#[async_trait]
impl OverlaySampleSource for NeutralSamples {
    async fn sample(&self, _: &OverlayId) -> SampleContext {
        SampleContext::neutral()
    }
}

fn donation_sample() -> OverlayConfig {
    let stored = definition(&latest("last-donation", LATEST_DONATION_SLOT));
    let kinds = support::builtin_kinds();
    let descriptor = kinds.get(&stored.kind_id).expect("the latest kind ships");
    effective_overlay_config(descriptor, &stored.config)
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn definition(overlay: &Overlay) -> OverlayDefinition {
    let mut config = OverlayConfig::new();
    if let Some(slot) = overlay.slot {
        config.insert("slot".to_owned(), text(slot));
        let headline = if slot == NOW_PLAYING_SLOT {
            "%title%"
        } else {
            "%user_name%"
        };
        config.insert(HEADLINE.to_owned(), text(headline));
        config.insert("platform".to_owned(), text(overlay.platform));
    }
    OverlayDefinition {
        enabled: overlay.enabled,
        ..support::overlay_definition(overlay.id, overlay.kind_id, config)
    }
}

type RetainedStore = Arc<Mutex<HashMap<OverlayId, OverlayConfig>>>;

struct Harness {
    sink: Arc<RecordingSink>,
    slots: Arc<SlotStore>,
    retained: RetainedStore,
    service: OverlayServiceHandle,
    tasks: forge_net::TaskOwner,
}

impl Harness {
    fn new(overlays: &[Overlay], bus: Arc<EventBus>) -> Self {
        let definitions: Vec<OverlayDefinition> = overlays.iter().map(definition).collect();
        let retained: RetainedStore = Arc::default();

        let mut repo = MockOverlayRepo::new();
        let listed = definitions.clone();
        repo.expect_list().returning(move || Ok(listed.clone()));
        repo.expect_get()
            .returning(move |id| Ok(definitions.iter().find(|d| &d.id == id).cloned()));
        let writes = Arc::clone(&retained);
        repo.expect_set_retained_content()
            .returning(move |id, content| {
                writes.lock().unwrap().insert(id.clone(), content.clone());
                Ok(())
            });
        let reads = Arc::clone(&retained);
        repo.expect_get_retained_content()
            .returning(move |id| Ok(reads.lock().unwrap().get(id).cloned()));

        let sink = Arc::new(RecordingSink::default());
        let slots = Arc::new(SlotStore::default());
        let tasks = forge_net::TaskOwner::new();
        let service = OverlayServiceHandle::new(OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: tasks.clone(),
            repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
            settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
            kinds: support::builtin_kinds(),
            bus,
            frames: Arc::clone(&sink) as Arc<dyn OverlayFrameSink>,
            media: None,
            speaker: None,
            latest: Some(Arc::clone(&slots) as Arc<dyn LatestValueReader>),
        });

        Self {
            sink,
            slots,
            retained,
            service,
            tasks,
        }
    }

    fn standalone(overlays: &[Overlay]) -> Self {
        Self::new(
            overlays,
            EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
        )
    }

    fn retain(&self, id: &str, headline: &str) {
        self.retained.lock().unwrap().insert(
            OverlayId::new(id),
            OverlayConfig::from([(HEADLINE.to_owned(), text(headline))]),
        );
    }

    async fn wait_for_frames(&self, at_least: usize) {
        tokio::time::timeout(WAIT_BOUND, async {
            while self.sink.count() < at_least {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("the expected frames reached the page");
    }
}

impl Harness {
    async fn connect(&self) {
        bounded(
            self.service
                .overlay_connected(&OverlayId::new("last-donation"), OverlayPage::new(1)),
        )
        .await;
    }

    async fn test_fire(&self) {
        bounded(self.service.test_fire_sample(
            &OverlayId::new("last-donation"),
            &donation_sample(),
            &NeutralSamples,
        ))
        .await
        .expect("a latest overlay can be test fired");
    }

    fn fill_donor(&self) {
        self.slots
            .fill(LATEST_DONATION_SLOT, latest_fields::USER_NAME, LIVE_DONOR);
    }
}

mod connecting_page {
    use super::*;

    #[tokio::test]
    async fn receives_live_slot_value_over_retained_content() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);
        harness.retain("last-donation", STALE_RETAINED);
        harness.fill_donor();

        harness.connect().await;

        assert_eq!(harness.sink.headlines_for("last-donation"), [LIVE_DONOR]);
    }

    #[tokio::test]
    async fn receives_placeholder_when_slot_is_empty() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);
        harness.retain("last-donation", STALE_RETAINED);

        harness.connect().await;

        let frames = harness.sink.frames.lock().unwrap();
        assert!(
            frames.len() == 1
                && frames[0].1[PLACEHOLDER].is_string()
                && frames[0].1.get(HEADLINE).is_none(),
            "an empty slot reached the page as {frames:?}"
        );
    }

    #[tokio::test]
    async fn ignores_value_from_platform_outside_its_scope() {
        let harness = Harness::standalone(&[Overlay {
            platform: "monobank",
            ..latest("last-donation", LATEST_DONATION_SLOT)
        }]);
        harness.fill_donor();

        harness.connect().await;

        let frames = harness.sink.frames.lock().unwrap();
        assert!(
            frames.len() == 1 && frames[0].1[PLACEHOLDER].is_string(),
            "a donatello value reached a monobank-scoped page: {frames:?}"
        );
    }
}

mod action_send {
    use super::*;

    async fn send_from_action(harness: &Harness) -> Result<(), OverlayDeliveryError> {
        let supplied = OverlayConfig::from([(HEADLINE.to_owned(), text("from an action"))]);
        bounded(harness.service.send_to(
            &OverlayId::new("last-donation"),
            &supplied,
            &ArgStack::new(),
            OverlaySendOptions::default(),
        ))
        .await
        .map(|_| ())
    }

    #[tokio::test]
    async fn is_refused_as_slot_bound() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);

        let refused = send_from_action(&harness).await;

        assert!(
            matches!(&refused, Err(OverlayDeliveryError::SlotBound(id)) if id.as_str() == "last-donation"),
            "got {refused:?}"
        );
    }

    #[tokio::test]
    async fn reaches_no_page() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);

        let _refused = send_from_action(&harness).await;

        assert_eq!(harness.sink.count(), 0);
    }
}

mod test_fire {
    use super::*;

    #[tokio::test]
    async fn shows_sample() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);
        harness.fill_donor();

        harness.test_fire().await;

        assert_eq!(harness.sink.headlines_for("last-donation"), [SAMPLE_DONOR]);
    }

    #[tokio::test]
    async fn never_retains_sample() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);
        harness.fill_donor();

        harness.test_fire().await;

        assert!(
            harness.retained.lock().unwrap().is_empty(),
            "the sample was kept as the overlay's retained content"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn holds_sample_for_whole_preview_hold() {
        let harness = Harness::standalone(&[latest("last-donation", LATEST_DONATION_SLOT)]);
        harness.fill_donor();

        harness.test_fire().await;
        tokio::time::sleep(PREVIEW_HOLD - Duration::from_millis(1)).await;

        assert_eq!(
            harness.sink.headlines_for("last-donation"),
            [SAMPLE_DONOR],
            "the preview was cut short"
        );
    }
}

mod refresh_latest {
    use super::*;

    #[tokio::test]
    async fn pushes_only_enabled_latest_overlays_bound_to_slot() {
        let harness = Harness::standalone(&[
            latest("now-playing", NOW_PLAYING_SLOT),
            Overlay {
                enabled: false,
                ..latest("disabled-donation", LATEST_DONATION_SLOT)
            },
            Overlay {
                id: "alert-box",
                kind_id: ALERT_KIND,
                slot: None,
                platform: "",
                enabled: true,
            },
            latest("last-donation", LATEST_DONATION_SLOT),
        ]);
        harness.fill_donor();

        bounded(harness.service.refresh_latest(Some(LATEST_DONATION_SLOT))).await;

        assert_eq!(harness.sink.identities(), ["last-donation"]);
    }
}

mod latest_feed {
    use super::*;

    fn two_slots(bus: &Arc<EventBus>) -> Harness {
        Harness::new(
            &[
                latest("now-playing", NOW_PLAYING_SLOT),
                latest("last-donation", LATEST_DONATION_SLOT),
            ],
            Arc::clone(bus),
        )
    }

    #[tokio::test]
    async fn latest_changed_event_refreshes_overlays_bound_to_that_slot() {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let harness = two_slots(&bus);
        harness.fill_donor();
        spawn_latest_overlay_feed(&bus, harness.service.clone(), &forge_net::TaskOwner::new());

        bus.publish(
            LatestChanged {
                slot: LATEST_DONATION_SLOT.to_owned(),
                platform: Some("donatello".to_owned()),
                merged_changed: true,
                cleared: false,
            }
            .into_event(EventSource::Core, None),
        );
        harness.wait_for_frames(1).await;

        assert_eq!(
            (
                harness.sink.identities(),
                harness.sink.headlines_for("last-donation")
            ),
            (
                vec!["last-donation".to_owned()],
                vec![LIVE_DONOR.to_owned()]
            )
        );
    }

    #[tokio::test]
    async fn refreshes_every_slot_after_falling_behind_bus() {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig {
                config: BusTunables {
                    bus_observer_capacity: 1,
                    ..BusTunables::default()
                },
                ..forge_bus::EventBusConfig::default()
            },
        );
        let harness = two_slots(&bus);
        harness.fill_donor();
        harness
            .slots
            .fill(NOW_PLAYING_SLOT, latest_fields::TITLE, LIVE_TRACK);
        spawn_latest_overlay_feed(&bus, harness.service.clone(), &forge_net::TaskOwner::new());

        for _ in 0..3 {
            bus.publish(Event::new(
                EventSource::Core,
                "timer.tick",
                serde_json::Value::Null,
            ));
        }
        harness.wait_for_frames(2).await;

        assert_eq!(
            (
                harness.sink.headlines_for("now-playing"),
                harness.sink.headlines_for("last-donation")
            ),
            (vec![LIVE_TRACK.to_owned()], vec![LIVE_DONOR.to_owned()])
        );
    }
}

mod owner_shutdown {
    use super::*;

    async fn stopped_during_preview() -> (Harness, forge_net::TaskShutdown, usize) {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let harness = Harness::new(
            &[latest("last-donation", LATEST_DONATION_SLOT)],
            Arc::clone(&bus),
        );
        spawn_latest_overlay_feed(&bus, harness.service.clone(), &harness.tasks);
        harness.test_fire().await;
        let frames_before = harness.sink.count();
        let stopped = harness.tasks.shutdown(PREVIEW_HOLD / 2).await;
        (harness, stopped, frames_before)
    }

    #[tokio::test(start_paused = true)]
    async fn drains_latest_feed() {
        let (_harness, stopped, _) = stopped_during_preview().await;

        assert_eq!(stopped, forge_net::TaskShutdown::Drained);
    }

    #[tokio::test(start_paused = true)]
    async fn cancels_pending_preview_restore() {
        let (harness, _, frames_before) = stopped_during_preview().await;

        tokio::time::sleep(PREVIEW_HOLD * 2).await;

        assert_eq!(harness.sink.count(), frames_before);
    }
}
