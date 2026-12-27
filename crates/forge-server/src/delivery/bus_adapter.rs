use std::collections::HashSet;
use std::fmt;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};

use forge_events::{Delivery, Event, EventObserver, EventSource};
use forge_overlay_delivery::{OverlayConnectListener, OverlayPage, OverlayReceivers};
use forge_storage::OverlayId;
use forge_types::EventId;
use serde::Serialize;
use time::format_description::well_known::Rfc3339;
use tokio::sync::{RwLock, broadcast};

use crate::delivery::snapshot::ClientRow;
use crate::delivery::ws_client::WsClient;

pub(crate) const CLIENT_CHANNEL_CAP: usize = 1024;
pub(crate) const OVERLAY_CHANNEL_CAP: usize = 64;

const BUS_CONSUMER: &str = "ws_server";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientId(pub u64);

impl From<ClientId> for OverlayPage {
    fn from(id: ClientId) -> Self {
        OverlayPage::new(id.0)
    }
}

impl From<OverlayPage> for ClientId {
    fn from(page: OverlayPage) -> Self {
        Self(page.raw())
    }
}

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ws_{:04x}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct EventFilter {
    pub(crate) source: Option<EventSource>,
    pub(crate) kind: Option<String>,
}

impl EventFilter {
    pub(crate) fn new(source: Option<EventSource>, kind: Option<String>) -> Self {
        Self { source, kind }
    }

    fn matches(&self, event: &Event) -> bool {
        let source_ok = self.source.is_none_or(|s| s == event.source);
        let kind_ok = self
            .kind
            .as_deref()
            .is_none_or(|k| k == event.kind.as_str());
        source_ok && kind_ok
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientFilterSet {
    pub(crate) subscriptions: HashSet<EventFilter>,
}

impl ClientFilterSet {
    pub(crate) fn new(subscriptions: HashSet<EventFilter>) -> Self {
        Self { subscriptions }
    }

    pub(crate) fn matches(&self, event: &Event) -> bool {
        self.subscriptions.iter().any(|f| f.matches(event))
    }
}

#[derive(Debug, Clone)]
pub(crate) enum WsFrame {
    Text(String),
    Close,
}

pub(crate) struct ClientHandle {
    pub(crate) id: ClientId,
    pub(crate) drop_counter: Arc<AtomicU64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayClientClass {
    BrowserSource,
    PreviewTab,
}

impl OverlayClientClass {
    pub(crate) fn from_frame_flag(preview_connection: bool) -> Self {
        if preview_connection {
            Self::PreviewTab
        } else {
            Self::BrowserSource
        }
    }
}

struct OverlayConnection {
    identity: OverlayId,
    class: OverlayClientClass,
}

struct ConnectedClient {
    id: ClientId,
    session: Option<Arc<WsClient>>,
    sender: broadcast::Sender<WsFrame>,
    filters: ClientFilterSet,
    overlay: Option<OverlayConnection>,
}

pub(crate) struct BusAdapter {
    observer: Arc<dyn EventObserver>,
    registry: Arc<RwLock<Vec<ConnectedClient>>>,
    overlay_connect: OnceLock<Arc<dyn OverlayConnectListener>>,
    next_client_id: AtomicU64,
}

#[derive(Serialize)]
struct PushFrame<'a> {
    #[serde(rename = "timeStamp")]
    time_stamp: String,
    event: PushEventEnvelope<'a>,
    data: &'a serde_json::Value,
}

#[derive(Serialize)]
struct PushEventEnvelope<'a> {
    source: EventSource,
    #[serde(rename = "type")]
    kind: &'a str,
    id: EventId,
    #[serde(rename = "causedBy", skip_serializing_if = "Option::is_none")]
    caused_by: Option<EventId>,
    replay: bool,
}

fn serialize_push(event: &Event) -> Result<String, serde_json::Error> {
    let time_stamp = event
        .timestamp
        .format(&Rfc3339)
        .map_err(<serde_json::Error as serde::ser::Error>::custom)?;
    let frame = PushFrame {
        time_stamp,
        event: PushEventEnvelope {
            source: event.source,
            kind: &event.kind,
            id: event.id,
            caused_by: event.caused_by,
            replay: event.replay,
        },
        data: &event.payload,
    };
    serde_json::to_string(&frame)
}

#[derive(Serialize)]
struct ContentFrame<'a> {
    frame: &'static str,
    content: &'a serde_json::Value,
    #[serde(rename = "durationMs", skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

#[derive(Serialize)]
struct BareFrame {
    frame: &'static str,
}

fn bare_frame_json(frame: &'static str) -> String {
    serde_json::to_string(&BareFrame { frame }).unwrap_or_default()
}

fn serialize_content_frame(
    content: &serde_json::Value,
    duration_ms: Option<u64>,
) -> Option<String> {
    serde_json::to_string(&ContentFrame {
        frame: forge_overlay::CONTENT_FRAME,
        content,
        duration_ms,
    })
    .inspect_err(|error| tracing::warn!(%error, "overlay content frame not serialized"))
    .ok()
}

async fn fan_out(registry: &RwLock<Vec<ConnectedClient>>, event: &Event) {
    let mut disconnected = Vec::new();
    {
        let reg = registry.read().await;
        let mut frame = None;
        for client in reg.iter() {
            if client.overlay.is_some() || !client.filters.matches(event) {
                continue;
            }
            if frame.is_none() {
                let json = match serialize_push(event) {
                    Ok(json) => json,
                    Err(error) => {
                        tracing::warn!(%error, kind = %event.kind, "bus event not serialized for clients");
                        return;
                    }
                };
                frame = Some(WsFrame::Text(json));
            }
            if frame
                .clone()
                .is_some_and(|frame| client.sender.send(frame).is_err())
            {
                disconnected.push(client.id);
            }
        }
    }

    if !disconnected.is_empty() {
        registry
            .write()
            .await
            .retain(|c| !disconnected.contains(&c.id));
    }
}

async fn notify_skipped(registry: &RwLock<Vec<ConnectedClient>>, missed: u64) {
    let frame = WsFrame::Text(dropped_notification(missed));
    let reg = registry.read().await;
    for client in reg.iter() {
        if client.overlay.is_none() && !client.filters.subscriptions.is_empty() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the client session may already have ended"
            )]
            let _ = client.sender.send(frame.clone());
        }
    }
}

pub(crate) fn dropped_notification(n: u64) -> String {
    serde_json::json!({ "dropped": n }).to_string()
}

fn tally(reached: &mut OverlayReceivers, class: OverlayClientClass) {
    match class {
        OverlayClientClass::BrowserSource => reached.sources += 1,
        OverlayClientClass::PreviewTab => reached.preview_tabs += 1,
    }
}

fn overlay_clients<'a>(
    registry: &'a [ConnectedClient],
    identity: Option<&'a OverlayId>,
) -> impl Iterator<Item = (&'a ConnectedClient, OverlayClientClass)> {
    registry.iter().filter_map(move |client| {
        let overlay = client.overlay.as_ref()?;
        identity
            .is_none_or(|target| &overlay.identity == target)
            .then_some((client, overlay.class))
    })
}

async fn send_to_overlay(
    registry: &RwLock<Vec<ConnectedClient>>,
    identity: Option<&OverlayId>,
    frame: WsFrame,
) -> OverlayReceivers {
    let reg = registry.read().await;
    let mut reached = OverlayReceivers::default();
    for (client, class) in overlay_clients(&reg, identity) {
        if client.sender.send(frame.clone()).is_ok() {
            tally(&mut reached, class);
        }
    }
    reached
}

async fn send_to_overlay_page(
    registry: &RwLock<Vec<ConnectedClient>>,
    identity: &OverlayId,
    page: ClientId,
    frame: WsFrame,
) -> OverlayReceivers {
    let reg = registry.read().await;
    let mut reached = OverlayReceivers::default();
    if let Some((client, class)) =
        overlay_clients(&reg, Some(identity)).find(|(client, _)| client.id == page)
        && client.sender.send(frame).is_ok()
    {
        tally(&mut reached, class);
    }
    reached
}

async fn count_overlay(
    registry: &RwLock<Vec<ConnectedClient>>,
    identity: &OverlayId,
) -> OverlayReceivers {
    let reg = registry.read().await;
    let mut reached = OverlayReceivers::default();
    for (_, class) in overlay_clients(&reg, Some(identity)) {
        tally(&mut reached, class);
    }
    reached
}

impl BusAdapter {
    pub(crate) fn new(observer: Arc<dyn EventObserver>) -> Arc<Self> {
        Arc::new(Self {
            observer,
            registry: Arc::new(RwLock::new(Vec::new())),
            overlay_connect: OnceLock::new(),
            next_client_id: AtomicU64::new(0),
        })
    }

    pub(crate) fn set_overlay_connect_listener(&self, listener: Arc<dyn OverlayConnectListener>) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the first attached listener wins"
        )]
        let _ = self.overlay_connect.set(listener);
    }

    pub(crate) fn overlay_connect_listener(&self) -> Option<Arc<dyn OverlayConnectListener>> {
        self.overlay_connect.get().cloned()
    }

    pub(crate) fn spawn(self: &Arc<Self>) {
        let registry = Arc::clone(&self.registry);
        let subscription = self.observer.observe(BUS_CONSUMER);
        tokio::spawn(async move {
            let mut subscription = subscription;
            loop {
                match subscription.next().await {
                    Delivery::Event(event) => fan_out(&registry, &event).await,
                    Delivery::Skipped(missed) => {
                        tracing::warn!(missed, "server fan-out fell behind the bus");
                        notify_skipped(&registry, missed).await;
                    }
                    Delivery::Closed => break,
                }
            }
        });
    }

    pub(crate) async fn deliver_overlay_content(
        &self,
        identity: &OverlayId,
        content: &serde_json::Value,
        duration_ms: Option<u64>,
    ) -> OverlayReceivers {
        let Some(json) = serialize_content_frame(content, duration_ms) else {
            return OverlayReceivers::default();
        };
        send_to_overlay(&self.registry, Some(identity), WsFrame::Text(json)).await
    }

    pub(crate) async fn deliver_overlay_content_to_page(
        &self,
        identity: &OverlayId,
        page: ClientId,
        content: &serde_json::Value,
    ) -> OverlayReceivers {
        let Some(json) = serialize_content_frame(content, None) else {
            return OverlayReceivers::default();
        };
        send_to_overlay_page(&self.registry, identity, page, WsFrame::Text(json)).await
    }

    pub(crate) async fn overlay_receivers(&self, identity: &OverlayId) -> OverlayReceivers {
        count_overlay(&self.registry, identity).await
    }

    pub(crate) async fn deliver_overlay_reload(&self, identity: Option<&OverlayId>) {
        send_to_overlay(
            &self.registry,
            identity,
            WsFrame::Text(bare_frame_json(forge_overlay::RELOAD_FRAME)),
        )
        .await;
    }

    pub(crate) async fn deliver_overlay_removal(
        &self,
        identity: &OverlayId,
        removal: &forge_overlay::RowRemoval,
    ) {
        let Ok(json) = serde_json::to_string(&removal.frame()) else {
            return;
        };
        send_to_overlay(&self.registry, Some(identity), WsFrame::Text(json)).await;
    }

    pub(crate) async fn deliver_overlay_avatar(
        &self,
        identity: &OverlayId,
        avatar: &forge_overlay::RowAvatar,
    ) {
        let Ok(json) = serde_json::to_string(&avatar.frame()) else {
            return;
        };
        send_to_overlay(&self.registry, Some(identity), WsFrame::Text(json)).await;
    }

    pub(crate) async fn revoke_overlay(&self, identity: &OverlayId) -> usize {
        let reached = send_to_overlay(
            &self.registry,
            Some(identity),
            WsFrame::Text(bare_frame_json(forge_overlay::CLEAR_FRAME)),
        )
        .await;
        send_to_overlay(&self.registry, Some(identity), WsFrame::Close).await;
        reached.sources + reached.preview_tabs
    }

    pub(crate) fn allocate_client_id(&self) -> ClientId {
        ClientId(self.next_client_id.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) async fn register_client(
        &self,
        filters: ClientFilterSet,
    ) -> (ClientHandle, broadcast::Receiver<WsFrame>) {
        let id = self.allocate_client_id();
        let drop_counter = Arc::new(AtomicU64::new(0));
        let (sender, receiver) = broadcast::channel(CLIENT_CHANNEL_CAP);
        self.registry.write().await.push(ConnectedClient {
            id,
            session: None,
            sender,
            filters,
            overlay: None,
        });
        let handle = ClientHandle { id, drop_counter };
        (handle, receiver)
    }

    pub(crate) async fn promote_to_overlay(
        &self,
        id: ClientId,
        identity: OverlayId,
        class: OverlayClientClass,
    ) -> Option<broadcast::Receiver<WsFrame>> {
        let mut reg = self.registry.write().await;
        let client = reg.iter_mut().find(|c| c.id == id)?;
        let (sender, receiver) = broadcast::channel(OVERLAY_CHANNEL_CAP);
        client.sender = sender;
        client.overlay = Some(OverlayConnection { identity, class });
        client.filters = ClientFilterSet::new(HashSet::new());
        Some(receiver)
    }

    pub(crate) async fn attach_session(&self, id: ClientId, session: Arc<WsClient>) {
        if let Some(client) = self.registry.write().await.iter_mut().find(|c| c.id == id) {
            client.session = Some(session);
        }
    }

    pub(crate) async fn client_rows(&self) -> Vec<ClientRow> {
        self.registry
            .read()
            .await
            .iter()
            .filter(|c| {
                !c.overlay
                    .as_ref()
                    .is_some_and(|o| o.class == OverlayClientClass::PreviewTab)
            })
            .filter_map(|c| {
                let session = c.session.as_ref()?;
                Some(ClientRow::new(c.id, session, &c.filters.subscriptions))
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) async fn preview_tabs(&self) -> HashSet<ClientId> {
        self.registry
            .read()
            .await
            .iter()
            .filter(|c| {
                c.overlay
                    .as_ref()
                    .is_some_and(|o| o.class == OverlayClientClass::PreviewTab)
            })
            .map(|c| c.id)
            .collect()
    }

    pub(crate) async fn unregister_client(&self, id: ClientId) {
        self.registry.write().await.retain(|c| c.id != id);
    }

    pub(crate) async fn kick_client(&self, id: ClientId) -> bool {
        let mut reg = self.registry.write().await;
        let Some(pos) = reg.iter().position(|c| c.id == id) else {
            return false;
        };
        let client = reg.remove(pos);
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the client session may already have ended"
        )]
        let _ = client.sender.send(WsFrame::Close);
        true
    }

    pub(crate) async fn update_subscriptions(&self, id: ClientId, filters: ClientFilterSet) {
        let mut reg = self.registry.write().await;
        if let Some(client) = reg.iter_mut().find(|c| c.id == id) {
            client.filters = filters;
        }
    }

    pub(crate) async fn current_subscriptions(&self, id: ClientId) -> HashSet<EventFilter> {
        self.registry
            .read()
            .await
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.filters.subscriptions.clone())
            .unwrap_or_default()
    }

    pub(crate) async fn broadcast_close(&self) {
        let reg = self.registry.read().await;
        for client in reg.iter() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the client session may already have ended"
            )]
            let _ = client.sender.send(WsFrame::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_events::{EventChannel, EventSubscription};
    use rstest::rstest;
    use std::sync::atomic::AtomicU64;

    use crate::delivery::ws_client::WsClient;

    fn make_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    struct ChannelObserver(EventChannel);

    impl EventObserver for ChannelObserver {
        fn observe(&self, _consumer: &'static str) -> EventSubscription {
            self.0.subscribe()
        }
    }

    fn twitch_filter() -> ClientFilterSet {
        ClientFilterSet::new(HashSet::from([EventFilter::new(
            Some(EventSource::Twitch),
            None,
        )]))
    }

    fn wildcard_filter() -> ClientFilterSet {
        ClientFilterSet::new(HashSet::from([EventFilter::new(None, None)]))
    }

    fn no_filters() -> ClientFilterSet {
        ClientFilterSet::new(HashSet::new())
    }

    fn sample_content() -> serde_json::Value {
        serde_json::json!({ "value": "42" })
    }

    fn twitch_chat() -> Event {
        Event::new(EventSource::Twitch, "chat.message", serde_json::Value::Null)
    }

    async fn first_frame(rx: &mut broadcast::Receiver<WsFrame>) -> WsFrame {
        tokio::time::timeout(forge_test_support::HANG_GUARD, rx.recv())
            .await
            .expect("timeout waiting for a frame")
            .expect("receiver error")
    }

    async fn promoted_overlay(
        adapter: &Arc<BusAdapter>,
        identity: &OverlayId,
        class: OverlayClientClass,
    ) -> broadcast::Receiver<WsFrame> {
        let (handle, _initial_rx) = adapter.register_client(no_filters()).await;
        adapter
            .promote_to_overlay(handle.id, identity.clone(), class)
            .await
            .expect("a just-registered client is still on the registry")
    }

    async fn promoted_source(
        adapter: &Arc<BusAdapter>,
        identity: &OverlayId,
    ) -> broadcast::Receiver<WsFrame> {
        promoted_overlay(adapter, identity, OverlayClientClass::BrowserSource).await
    }

    fn text_of(frame: Result<WsFrame, broadcast::error::TryRecvError>) -> serde_json::Value {
        let Ok(WsFrame::Text(json)) = frame else {
            panic!("expected a text frame, got {frame:?}");
        };
        serde_json::from_str(&json).expect("valid JSON frame")
    }

    mod push_frame {
        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::many(42)]
        fn dropped_notice_carries_count(#[case] dropped: u64) {
            let frame: serde_json::Value =
                serde_json::from_str(&dropped_notification(dropped)).expect("valid json");

            assert_eq!(frame["dropped"], dropped);
        }

        #[test]
        fn omits_severity_of_failure_event() {
            let mut event = Event::new(EventSource::Core, "script.failed", serde_json::json!({}));
            event.severity = forge_events::EventSeverity::Failure;

            let frame: serde_json::Value =
                serde_json::from_str(&serialize_push(&event).expect("push frame")).expect("json");

            assert_eq!(
                (frame.get("severity"), frame["event"].get("severity")),
                (None, None),
                "{frame}"
            );
        }

        #[rstest]
        #[case::live_chat_message(
            include_str!("../../tests/fixtures/ws_push/live_chat_message.event.json"),
            include_str!("../../tests/fixtures/ws_push/live_chat_message.frame.json")
        )]
        #[case::caused_action_done(
            include_str!("../../tests/fixtures/ws_push/caused_action_done.event.json"),
            include_str!("../../tests/fixtures/ws_push/caused_action_done.frame.json")
        )]
        #[case::replayed_scene_change(
            include_str!("../../tests/fixtures/ws_push/replayed_scene_change.event.json"),
            include_str!("../../tests/fixtures/ws_push/replayed_scene_change.frame.json")
        )]
        #[tokio::test]
        async fn fanned_out_bytes_match_golden(#[case] event_json: &str, #[case] golden: &str) {
            let observer = Arc::new(ChannelObserver(EventChannel::new(16)));
            let adapter = BusAdapter::new(observer.clone());
            adapter.spawn();
            let (_, mut rx) = adapter.register_client(wildcard_filter()).await;
            let event: Event = serde_json::from_str(event_json).expect("a bus event");

            observer.0.send(Arc::new(event));

            let WsFrame::Text(text) = first_frame(&mut rx).await else {
                panic!("expected a text frame");
            };
            assert_eq!(text, golden.trim_end_matches('\n'));
        }

        #[rstest]
        #[case::set(Some(2_000_u64))]
        #[case::unset(None)]
        #[tokio::test]
        async fn content_frame_carries_only_given_duration(#[case] duration_ms: Option<u64>) {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            let mut receiver = promoted_source(&adapter, &target).await;

            adapter
                .deliver_overlay_content(&target, &sample_content(), duration_ms)
                .await;

            let mut expected =
                serde_json::json!({ "frame": "content", "content": sample_content() });
            if let Some(ms) = duration_ms {
                expected["durationMs"] = ms.into();
            }
            assert_eq!(text_of(receiver.try_recv()), expected);
        }
    }

    mod fan_out {
        use super::*;

        #[tokio::test]
        async fn forwards_events_of_bare_observer() {
            let observer = Arc::new(ChannelObserver(EventChannel::new(16)));
            let adapter = BusAdapter::new(observer.clone());
            adapter.spawn();
            let (_, mut rx) = adapter.register_client(wildcard_filter()).await;

            observer.0.send(Arc::new(twitch_chat()));

            assert!(matches!(
                first_frame(&mut rx).await,
                WsFrame::Text(text) if text.contains("chat.message")
            ));
        }

        #[tokio::test]
        async fn delivers_matching_event() {
            let bus = make_bus();
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (_, mut rx) = adapter.register_client(twitch_filter()).await;

            bus.publish(twitch_chat());

            assert!(matches!(first_frame(&mut rx).await, WsFrame::Text(_)));
        }

        #[tokio::test]
        async fn withholds_non_matching_event() {
            let bus = make_bus();
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (_, mut filtered_rx) = adapter.register_client(twitch_filter()).await;
            let (_, mut probe_rx) = adapter.register_client(wildcard_filter()).await;

            bus.publish(Event::new(
                EventSource::Obs,
                "scene.changed",
                serde_json::Value::Null,
            ));
            first_frame(&mut probe_rx).await;

            assert!(filtered_rx.try_recv().is_err());
        }

        #[tokio::test]
        async fn skips_unregistered_client() {
            let bus = make_bus();
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (handle, mut rx) = adapter.register_client(twitch_filter()).await;
            adapter.unregister_client(handle.id).await;
            let (_, mut probe_rx) = adapter.register_client(wildcard_filter()).await;

            bus.publish(twitch_chat());
            first_frame(&mut probe_rx).await;

            assert!(rx.try_recv().is_err());
        }
    }

    mod kick {
        use super::*;

        #[tokio::test]
        async fn sends_close_frame_to_kicked_client() {
            let adapter = BusAdapter::new(make_bus());
            let (kicked, mut kicked_rx) = adapter.register_client(wildcard_filter()).await;

            adapter.kick_client(kicked.id).await;

            assert!(matches!(kicked_rx.try_recv(), Ok(WsFrame::Close)));
        }

        #[tokio::test]
        async fn stops_events_to_kicked_client_only() {
            let bus = make_bus();
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (kicked, mut kicked_rx) = adapter.register_client(wildcard_filter()).await;
            let (_survivor, mut survivor_rx) = adapter.register_client(wildcard_filter()).await;
            adapter.kick_client(kicked.id).await;
            kicked_rx.try_recv().expect("close frame");

            bus.publish(twitch_chat());
            first_frame(&mut survivor_rx).await;

            assert!(kicked_rx.try_recv().is_err());
        }

        #[tokio::test]
        async fn unknown_id_reports_miss() {
            let adapter = BusAdapter::new(make_bus());
            let (_client, _rx) = adapter.register_client(wildcard_filter()).await;

            assert!(!adapter.kick_client(ClientId(u64::MAX)).await);
        }

        #[tokio::test]
        async fn unknown_id_leaves_registered_client_open() {
            let adapter = BusAdapter::new(make_bus());
            let (client, mut rx) = adapter.register_client(wildcard_filter()).await;

            adapter.kick_client(ClientId(u64::MAX)).await;

            assert_eq!(
                (
                    rx.try_recv().is_err(),
                    adapter.current_subscriptions(client.id).await
                ),
                (true, wildcard_filter().subscriptions)
            );
        }
    }

    mod client_rows {
        use super::*;

        #[tokio::test]
        async fn omit_preview_tab() {
            let adapter = BusAdapter::new(make_bus());
            let identity = OverlayId::new("goal-box");
            let addr: std::net::SocketAddr = "203.0.113.7:5555".parse().unwrap();
            for (label, class) in [
                ("browser-source", OverlayClientClass::BrowserSource),
                ("preview-tab", OverlayClientClass::PreviewTab),
            ] {
                let (handle, _rx) = adapter.register_client(no_filters()).await;
                adapter
                    .promote_to_overlay(handle.id, identity.clone(), class)
                    .await
                    .expect("a just-registered client is still on the registry");
                let client = Arc::new(WsClient::new(handle.id, addr, Arc::new(AtomicU64::new(0))));
                client.identification.store(Arc::new(label.to_owned()));
                adapter.attach_session(handle.id, client).await;
            }

            let listed: Vec<String> = adapter
                .client_rows()
                .await
                .into_iter()
                .map(|row| row.identification)
                .collect();

            assert_eq!(listed, ["browser-source"]);
        }
    }

    mod overlay {
        use super::*;

        #[tokio::test]
        async fn delivery_reaches_preview_tab() {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            let mut preview_rx =
                promoted_overlay(&adapter, &target, OverlayClientClass::PreviewTab).await;

            adapter
                .deliver_overlay_content(&target, &sample_content(), None)
                .await;

            assert!(matches!(preview_rx.try_recv(), Ok(WsFrame::Text(_))));
        }

        #[tokio::test]
        async fn delivery_tallies_classes_apart() {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            let _source_rx = promoted_source(&adapter, &target).await;
            let _preview_rx =
                promoted_overlay(&adapter, &target, OverlayClientClass::PreviewTab).await;

            let reached = adapter
                .deliver_overlay_content(&target, &sample_content(), None)
                .await;

            assert_eq!(
                reached,
                OverlayReceivers {
                    sources: 1,
                    preview_tabs: 1
                }
            );
        }

        #[rstest]
        #[case::addressed_identity("goal-box", OverlayReceivers { sources: 1, preview_tabs: 0 })]
        #[case::unopened_identity("nobody", OverlayReceivers::default())]
        #[tokio::test]
        async fn delivery_counts_live_pages_of_addressed_identity(
            #[case] addressed: &str,
            #[case] expected: OverlayReceivers,
        ) {
            let adapter = BusAdapter::new(make_bus());
            let (_plain, _plain_rx) = adapter.register_client(wildcard_filter()).await;
            let _target_rx = promoted_source(&adapter, &OverlayId::new("goal-box")).await;
            let _other_rx = promoted_source(&adapter, &OverlayId::new("alert-box")).await;

            let reached = adapter
                .deliver_overlay_content(&OverlayId::new(addressed), &sample_content(), None)
                .await;

            assert_eq!(reached, expected);
        }

        #[rstest]
        #[case::asked_identity_by_class("goal-box", OverlayReceivers { sources: 2, preview_tabs: 1 })]
        #[case::unopened_identity("nobody", OverlayReceivers::default())]
        #[tokio::test]
        async fn receivers_count_pages_of_asked_identity(
            #[case] asked: &str,
            #[case] expected: OverlayReceivers,
        ) {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            let (_plain, _plain_rx) = adapter.register_client(wildcard_filter()).await;
            let _first_source = promoted_source(&adapter, &target).await;
            let _second_source = promoted_source(&adapter, &target).await;
            let _preview =
                promoted_overlay(&adapter, &target, OverlayClientClass::PreviewTab).await;
            let _elsewhere = promoted_source(&adapter, &OverlayId::new("alert-box")).await;

            assert_eq!(
                adapter.overlay_receivers(&OverlayId::new(asked)).await,
                expected
            );
        }

        #[tokio::test]
        async fn delivery_counts_nothing_once_page_dropped_receiver() {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            drop(promoted_source(&adapter, &target).await);

            let reached = adapter
                .deliver_overlay_content(&target, &sample_content(), None)
                .await;

            assert_eq!(reached, OverlayReceivers::default());
        }

        #[tokio::test]
        async fn receivers_count_registered_page_whose_receiver_dropped() {
            let adapter = BusAdapter::new(make_bus());
            let target = OverlayId::new("goal-box");
            drop(promoted_source(&adapter, &target).await);

            assert_eq!(
                adapter.overlay_receivers(&target).await,
                OverlayReceivers {
                    sources: 1,
                    preview_tabs: 0
                }
            );
        }

        #[tokio::test]
        async fn connection_receives_no_bus_events_despite_wildcard_subscription() {
            let bus = make_bus();
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (handle, _initial_rx) = adapter.register_client(no_filters()).await;
            let mut overlay_rx = adapter
                .promote_to_overlay(
                    handle.id,
                    OverlayId::new("goal-box"),
                    OverlayClientClass::BrowserSource,
                )
                .await
                .expect("a just-registered client is still on the registry");
            adapter
                .update_subscriptions(handle.id, wildcard_filter())
                .await;
            assert_eq!(
                adapter.current_subscriptions(handle.id).await,
                wildcard_filter().subscriptions,
                "the subscription never landed, so this proves nothing about the fan-out"
            );
            let (_probe, mut probe_rx) = adapter.register_client(wildcard_filter()).await;

            bus.publish(twitch_chat());
            first_frame(&mut probe_rx).await;

            assert!(overlay_rx.try_recv().is_err());
        }
    }

    mod lag {
        use super::*;

        const OBSERVER_CAPACITY: usize = 8;
        const SKIPPED: u64 = 5;

        struct LaggedFanOut {
            _bus: Arc<EventBus>,
            subscribed: broadcast::Receiver<WsFrame>,
            unsubscribed: broadcast::Receiver<WsFrame>,
        }

        async fn lagged_fan_out() -> LaggedFanOut {
            let config = forge_bus::BusTunables {
                bus_observer_capacity: OBSERVER_CAPACITY,
                ..forge_bus::BusTunables::default()
            };
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig {
                    config,
                    ..forge_bus::EventBusConfig::default()
                },
            );
            let adapter = BusAdapter::new(bus.clone());
            adapter.spawn();
            let (_, subscribed) = adapter.register_client(wildcard_filter()).await;
            let (_, unsubscribed) = adapter.register_client(no_filters()).await;
            for _ in 0..OBSERVER_CAPACITY as u64 + SKIPPED {
                bus.publish(twitch_chat());
            }
            LaggedFanOut {
                _bus: bus,
                subscribed,
                unsubscribed,
            }
        }

        #[tokio::test]
        async fn tells_subscribed_client_how_many_events_it_skipped() {
            let mut fan_out = lagged_fan_out().await;

            let WsFrame::Text(text) = first_frame(&mut fan_out.subscribed).await else {
                panic!("expected a text frame");
            };

            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap(),
                serde_json::json!({ "dropped": SKIPPED })
            );
        }

        #[tokio::test]
        async fn sends_nothing_to_client_without_subscriptions() {
            let mut fan_out = lagged_fan_out().await;

            first_frame(&mut fan_out.subscribed).await;

            assert!(matches!(
                fan_out.unsubscribed.try_recv(),
                Err(broadcast::error::TryRecvError::Empty)
            ));
        }
    }
}
