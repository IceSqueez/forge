use crate::vocabulary::labels;
use forge_types::{IntegrationId, MessageRef, RecoverRwLock, UserText, VerbatimText};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use time::OffsetDateTime;
use tokio::sync::broadcast;
use tokio::sync::watch;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{BroadcastStream, WatchStream};
use tokio_util::sync::CancellationToken;
use tracing::debug;

use forge_net::Gateway;
use forge_platform_core::Tone;
use forge_platform_core::{
    BuiltinContent, BuiltinHealth, BuiltinStatus, CapabilityFlags, ChatPlatform,
    CollectionRevisionSignal, CollectionRevisions, CredentialState, DetailSection, HeaderAction,
    HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthText, HealthValue, HeroBadge,
    HeroBadgeTone, LiveViewerSource, SectionIcon, SubscriptionRow, SubscriptionStatus,
    ViewerReport, ViewerReportStream,
};

use forge_events::{ConnectionState, EventPublisher};
use forge_storage::CredentialsRepo;

use crate::TWITCH_BROADCASTER_SCOPES;
use crate::account::identity::{BroadcasterTier, resolve_broadcaster_tier};
use crate::chat::ChatSessionState;
use crate::chat_platform::TwitchPlatform;
use crate::config::ChatSessionConfig;
use crate::creator_goals;
use crate::credentials;
use crate::credentials_manager::TwitchCredentialsManager;
use crate::helix::{
    HelixHttpTransport, HelixMethod, HelixRequest, HelixTokenRefresher, HelixTokenSource,
    HelixTransport,
};
use crate::lifecycle::TwitchLifecycle;
use crate::subscriptions::{SubStatus, SubscriptionRecord, SubscriptionTracker};
use crate::vocabulary::messages;

mod quick_actions;

const CHAT_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_CHAT);
const EVENTSUB_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_EVENTSUB);
const API_CALLS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_API_CALLS);
const VIEWER_POLL_INTERVAL: Duration = Duration::from_secs(60);

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone)]
pub struct BroadcasterTierWatch(watch::Receiver<BroadcasterTier>);

#[cfg(any(test, feature = "test-support"))]
impl BroadcasterTierWatch {
    pub async fn wait_for(&mut self, accepted: impl Fn(BroadcasterTier) -> bool) -> bool {
        self.0.wait_for(|tier| accepted(*tier)).await.is_ok()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone)]
pub struct ChatSessionWatch(watch::Receiver<ChatSessionState>);

#[cfg(any(test, feature = "test-support"))]
impl ChatSessionWatch {
    pub async fn wait_for(&mut self, accepted: impl Fn(ChatSessionState) -> bool) -> bool {
        self.0.wait_for(|state| accepted(*state)).await.is_ok()
    }
}

#[derive(Debug, Clone, Copy, Default)]
enum ViewerPollState {
    #[default]
    Unknown,
    Offline,
    Live(u64),
}

impl ViewerPollState {
    fn as_report(self) -> ViewerReport {
        match self {
            ViewerPollState::Live(count) => ViewerReport::Live { count },
            ViewerPollState::Unknown | ViewerPollState::Offline => ViewerReport::Absent,
        }
    }
}

struct TwitchViewerSource {
    reports: watch::Receiver<ViewerReport>,
}

impl LiveViewerSource for TwitchViewerSource {
    fn viewer_reports(&self) -> ViewerReportStream {
        Box::pin(WatchStream::new(self.reports.clone()))
    }
}

pub struct TwitchIntegrationBundle {
    id: IntegrationId,
    login: Option<String>,
    platform: Arc<TwitchPlatform>,
    state_rx: watch::Receiver<ChatSessionState>,
    health_tx: broadcast::Sender<HealthDelta>,
    tracker: SubscriptionTracker,
    config: ChatSessionConfig,
    bus: Arc<dyn EventPublisher>,
    creds: Arc<dyn CredentialsRepo>,
    credentials_manager: Arc<TwitchCredentialsManager>,
    viewer_state: std::sync::RwLock<ViewerPollState>,
    viewer_report_tx: watch::Sender<ViewerReport>,
    transport: Arc<dyn HelixTransport>,
    helix: Gateway,
    tier: watch::Sender<BroadcasterTier>,
    token_expires_at: std::sync::RwLock<Option<SystemTime>>,
    connected_at: std::sync::RwLock<Option<OffsetDateTime>>,
    reported_connection: std::sync::RwLock<ConnectionState>,
    status_changes: Arc<CollectionRevisionSignal>,
    lifecycle: TwitchLifecycle,
    retired: CancellationToken,
}

impl TwitchIntegrationBundle {
    pub fn new(login: Option<String>, platform: Arc<TwitchPlatform>) -> Option<Arc<Self>> {
        let config = platform.session_config().ok()?;
        let (health_tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
        let (viewer_report_tx, _) = watch::channel(ViewerReport::Absent);
        let reported_connection =
            std::sync::RwLock::new(platform.session_states().borrow().to_connection_state());
        let bus = platform.publisher();
        let credentials_manager = Arc::clone(platform.credentials_manager());
        let helix = platform.helix_gateway().clone();
        let transport = Self::build_helix_transport(&config, &credentials_manager, helix.clone());
        let status_changes = credentials_manager.credential_state().status_signal();
        let bundle = Arc::new(Self {
            id: crate::TWITCH_INTEGRATION.id,
            login,
            state_rx: platform.session_states(),
            health_tx,
            tracker: platform.tracker().clone(),
            config,
            bus,
            creds: Arc::clone(platform.credentials()),
            credentials_manager,
            viewer_state: std::sync::RwLock::new(ViewerPollState::default()),
            viewer_report_tx,
            transport: Arc::clone(&transport),
            helix,
            tier: watch::Sender::new(BroadcasterTier::default()),
            token_expires_at: std::sync::RwLock::new(None),
            connected_at: std::sync::RwLock::new(None),
            reported_connection,
            status_changes,
            lifecycle: platform.lifecycle().clone(),
            platform,
            retired: CancellationToken::new(),
        });
        Self::spawn_health_bridge(&bundle);
        Self::spawn_token_expiry_bridge(&bundle);
        Self::spawn_viewer_poll(&bundle, transport);
        Self::spawn_stored_expiry_read(&bundle);
        Some(bundle)
    }

    fn build_helix_transport(
        config: &ChatSessionConfig,
        manager: &Arc<TwitchCredentialsManager>,
        helix: Gateway,
    ) -> Arc<dyn HelixTransport> {
        Arc::new(
            HelixHttpTransport::new(
                helix,
                config.client_id.clone(),
                Arc::clone(manager) as Arc<dyn HelixTokenSource>,
            )
            .with_refresher(Arc::clone(manager) as Arc<dyn HelixTokenRefresher>),
        )
    }

    fn spawn_health_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut state_rx = bundle.state_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = state_rx.changed() => if changed.is_err() { break },
                }
                let state = *state_rx.borrow();
                bundle.on_chat_state_changed(state);

                let chat_delta = HealthDelta {
                    metric: CHAT_METRIC,
                    new_value: bundle.chat_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(chat_delta);

                let eventsub_delta = HealthDelta {
                    metric: EVENTSUB_METRIC,
                    new_value: bundle.eventsub_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(eventsub_delta);

                let api_calls_delta = HealthDelta {
                    metric: API_CALLS_METRIC,
                    new_value: bundle.api_calls_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(api_calls_delta);
            }
        });
    }

    fn spawn_token_expiry_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut expiry_rx = bundle.credentials_manager.subscribe_expiry();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = expiry_rx.changed() => if changed.is_err() { break },
                }
                let expiry = *expiry_rx.borrow_and_update();
                bundle.record_token_expiry(expiry);
                let delta = HealthDelta {
                    metric: API_CALLS_METRIC,
                    new_value: bundle.api_calls_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(delta);
            }
        });
    }

    fn record_token_expiry(&self, expiry: Option<SystemTime>) {
        let previous = std::mem::replace(&mut *self.token_expires_at.write_recover(), expiry);
        if previous != expiry {
            self.status_changes.bump();
        }
    }

    fn record_tier(&self, tier: BroadcasterTier) {
        let changed = self.tier.send_if_modified(|current| {
            let changed = *current != tier;
            *current = tier;
            changed
        });
        if changed {
            self.status_changes.bump();
        }
    }

    fn record_reported_connection(&self, connection: ConnectionState) {
        let previous =
            std::mem::replace(&mut *self.reported_connection.write_recover(), connection);
        if previous != connection {
            self.status_changes.bump();
        }
    }

    fn on_chat_state_changed(self: &Arc<Self>, state: ChatSessionState) {
        if state == ChatSessionState::Connected {
            let already_connected = self.connected_at.read_recover().is_some();
            self.connected_at
                .write_recover()
                .get_or_insert_with(OffsetDateTime::now_utc);
            if !already_connected {
                Self::spawn_identity_refresh(self);
                Self::spawn_lifecycle_seed(self);
                Self::spawn_goal_sync(self);
                self.lifecycle.rewards_changed();
            }
        } else {
            self.lifecycle.forget_phases();
            *self.connected_at.write_recover() = None;
        }
        self.record_reported_connection(state.to_connection_state());
    }

    fn spawn_until_retired<F, Fut>(bundle: &Arc<Self>, work: F)
    where
        F: FnOnce(Arc<Self>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let retired = bundle.retired.clone();
        let work = work(Arc::clone(bundle));
        tokio::spawn(async move {
            tokio::select! {
                () = retired.cancelled() => {}
                () = work => {}
            }
        });
    }

    fn spawn_stored_expiry_read(bundle: &Arc<Self>) {
        Self::spawn_until_retired(bundle, |bundle| async move {
            bundle.read_stored_expiry().await;
        });
    }

    fn spawn_identity_refresh(bundle: &Arc<Self>) {
        Self::spawn_until_retired(bundle, |bundle| async move {
            bundle.refresh_identity().await;
        });
    }

    fn spawn_lifecycle_seed(bundle: &Arc<Self>) {
        Self::spawn_until_retired(bundle, |bundle| async move {
            bundle
                .lifecycle
                .seed_from_helix(
                    bundle.transport.as_ref(),
                    bundle.config.broadcaster.user_id(),
                )
                .await;
            bundle
                .lifecycle
                .seed_shield_from_helix(
                    bundle.transport.as_ref(),
                    bundle.config.broadcaster.user_id(),
                )
                .await;
        });
    }

    fn spawn_goal_sync(bundle: &Arc<Self>) {
        Self::spawn_until_retired(bundle, |bundle| async move {
            match creator_goals::publish_current_goals(
                bundle.transport.as_ref(),
                bundle.bus.as_ref(),
                bundle.config.broadcaster.user_id(),
            )
            .await
            {
                Ok(synced) => debug!(synced, "creator goals synced"),
                Err(e) => debug!(error = %e, "creator goal sync failed"),
            }
        });
    }

    async fn read_stored_expiry(&self) -> Option<credentials::StoredCredential> {
        let stored = match credentials::load(self.creds.as_ref()).await {
            Ok(stored) => stored?,
            Err(error) => {
                tracing::warn!(%error, "broadcaster credentials unreadable; identity not refreshed");
                return None;
            }
        };
        self.record_token_expiry(stored.expires_at);
        Some(stored)
    }

    pub(crate) async fn refresh_identity(&self) {
        if self.read_stored_expiry().await.is_none() {
            return;
        }
        match resolve_broadcaster_tier(self.transport.as_ref(), self.config.broadcaster.user_id())
            .await
        {
            Ok(tier) => self.record_tier(tier),
            Err(error) => tracing::debug!(%error, "broadcaster tier unavailable"),
        }
    }

    pub fn tier(&self) -> BroadcasterTier {
        *self.tier.borrow()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tier_changes(&self) -> BroadcasterTierWatch {
        BroadcasterTierWatch(self.tier.subscribe())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chat_session_changes(&self) -> ChatSessionWatch {
        ChatSessionWatch(self.state_rx.clone())
    }

    fn spawn_viewer_poll(bundle: &Arc<Self>, transport: Arc<dyn HelixTransport>) {
        let bundle = Arc::clone(bundle);
        let broadcaster_id = bundle.config.broadcaster.user_id().to_owned();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(VIEWER_POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    _ = ticker.tick() => {}
                }

                let api_calls_delta = HealthDelta {
                    metric: API_CALLS_METRIC,
                    new_value: bundle.api_calls_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(api_calls_delta);

                let request = HelixRequest::new(HelixMethod::Get, "/helix/streams")
                    .query("user_id", broadcaster_id.clone());
                let Ok(body) = transport.execute(request).await else {
                    continue;
                };
                let new_state = match extract_viewer_count(&body) {
                    Some(count) => ViewerPollState::Live(count),
                    None => ViewerPollState::Offline,
                };
                *bundle.viewer_state.write_recover() = new_state;
                bundle.viewer_report_tx.send_replace(new_state.as_report());
                let delta = HealthDelta {
                    metric: HealthMetricId::VIEWERS,
                    new_value: bundle.viewers_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(delta);
            }
        });
    }

    pub(crate) fn credentials(&self) -> &Arc<dyn CredentialsRepo> {
        &self.creds
    }

    pub(crate) fn credentials_manager(&self) -> &TwitchCredentialsManager {
        &self.credentials_manager
    }

    pub(crate) fn helix(&self) -> &dyn HelixTransport {
        self.transport.as_ref()
    }

    pub(crate) fn broadcaster_id(&self) -> &str {
        self.config.broadcaster.user_id()
    }

    pub(crate) fn lifecycle(&self) -> &TwitchLifecycle {
        &self.lifecycle
    }

    pub(crate) fn platform(&self) -> &TwitchPlatform {
        &self.platform
    }

    pub async fn shutdown(&self) {
        self.retired.cancel();
        if let Err(error) = self.platform.disconnect().await {
            tracing::warn!(%error, "twitch chat disconnect failed at shutdown");
        }
    }

    pub fn viewer_source(&self) -> Box<dyn LiveViewerSource> {
        Box::new(TwitchViewerSource {
            reports: self.viewer_report_tx.subscribe(),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(setup: crate::test_support::TestBundle) -> Arc<Self> {
        let crate::test_support::TestBundle {
            state,
            tracker,
            creds,
            tier,
            transport,
            broadcaster_id,
            credentials_manager,
        } = setup;
        let credentials_manager = credentials_manager.unwrap_or_else(|| {
            Arc::new(TwitchCredentialsManager::new(
                crate::test_support::unreachable_oauth_client("test-client"),
                Arc::clone(&creds),
            ))
        });
        let (_state_tx, state_rx) = watch::channel(state);
        let (health_tx, _) = broadcast::channel(16);
        let (viewer_report_tx, _) = watch::channel(ViewerReport::Absent);
        let client = crate::config::ClientSettings {
            client_id: "test-client".to_owned(),
            endpoints: crate::test_support::unreachable_twitch_endpoints(),
        };
        let broadcaster =
            crate::account::broadcaster::BroadcasterIdentity::new(broadcaster_id, "streamer")
                .unwrap();
        let config = client.session_for(broadcaster.clone());
        let helix = crate::test_support::unreachable_helix_gateway();
        let lifecycle = TwitchLifecycle::new();
        let platform = Arc::new(TwitchPlatform::new(
            client,
            crate::test_support::identity_holding(Some(broadcaster)).1,
            Arc::clone(&creds),
            Arc::clone(&credentials_manager),
            tracker.clone(),
            helix.clone(),
            lifecycle.clone(),
        ));
        let reported_connection = std::sync::RwLock::new(state_rx.borrow().to_connection_state());
        let status_changes = credentials_manager.credential_state().status_signal();
        Arc::new(Self {
            id: IntegrationId::new("twitch"),
            login: Some("streamer".to_owned()),
            platform,
            state_rx,
            health_tx,
            tracker,
            config,
            bus: Arc::new(forge_events::EventChannel::new(
                crate::chat_platform::EVENT_CHANNEL_CAPACITY,
            )),
            creds,
            credentials_manager,
            viewer_state: std::sync::RwLock::new(ViewerPollState::default()),
            viewer_report_tx,
            transport,
            helix,
            tier: watch::Sender::new(tier),
            token_expires_at: std::sync::RwLock::new(None),
            connected_at: std::sync::RwLock::new(None),
            reported_connection,
            status_changes,
            lifecycle,
            retired: CancellationToken::new(),
        })
    }

    fn chat_connection_state(&self) -> ChatSessionState {
        *self.state_rx.borrow()
    }

    fn is_chat_connected(&self) -> bool {
        self.chat_connection_state() == ChatSessionState::Connected
    }

    fn chat_status(&self) -> HealthText {
        let state = self.chat_connection_state();
        if state == ChatSessionState::Connected {
            return message_text(messages::health_chat_joined());
        }
        HealthText::Connection(state.to_connection_state())
    }

    fn active_sub_count(&self) -> usize {
        self.tracker.active_count()
    }

    fn chat_health_value(&self) -> HealthValue {
        HealthValue::Status {
            label: self.chat_status(),
            active: self.is_chat_connected(),
            detail: self
                .login
                .as_ref()
                .map(|l| HealthText::Text(VerbatimText::new(format!("#{l}")).into())),
        }
    }

    fn eventsub_health_value(&self) -> HealthValue {
        let count = self.active_sub_count();
        HealthValue::Status {
            label: message_text(messages::health_eventsub_subs(count)),
            active: count > 0,
            detail: Some(HealthText::Text(
                VerbatimText::new(EVENTSUB_TRANSPORT).into(),
            )),
        }
    }

    fn viewers_health_value(&self) -> HealthValue {
        let state = *self.viewer_state.read_recover();
        match state {
            ViewerPollState::Unknown => HealthValue::Text {
                primary: HealthText::Count(0),
                secondary: None,
            },
            ViewerPollState::Offline => HealthValue::Text {
                primary: HealthText::Count(0),
                secondary: Some(message_text(messages::health_viewers_offline())),
            },
            ViewerPollState::Live(count) => HealthValue::Text {
                primary: HealthText::Count(count),
                secondary: Some(message_text(messages::health_viewers_live())),
            },
        }
    }

    fn api_calls_health_value(&self) -> HealthValue {
        HealthValue::Count {
            value: self.helix.dispatched_calls(),
        }
    }
}

const EVENTSUB_TRANSPORT: &str = "WebSocket";

fn message_text(message: MessageRef) -> HealthText {
    HealthText::Text(message.into())
}

fn extract_viewer_count(body: &serde_json::Value) -> Option<u64> {
    body.get("data")?
        .as_array()?
        .first()?
        .get("viewer_count")?
        .as_u64()
}

impl BuiltinStatus for TwitchIntegrationBundle {
    fn id(&self) -> &IntegrationId {
        &self.id
    }

    fn display_name(&self) -> &str {
        "Twitch"
    }

    fn hero_name(&self) -> Option<String> {
        self.login.clone()
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        self.chat_connection_state().to_connection_state()
    }

    fn uptime(&self) -> Option<Duration> {
        let at = (*self.connected_at.read_recover())?;
        let elapsed = OffsetDateTime::now_utc() - at;
        if elapsed.is_positive() {
            Some(elapsed.unsigned_abs())
        } else {
            None
        }
    }

    fn endpoint(&self) -> Option<UserText> {
        Some(messages::ENDPOINT_SUMMARY.into())
    }

    fn capability_flags(&self) -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn header_actions(&self) -> Vec<HeaderAction> {
        vec![HeaderAction::RefreshToken, HeaderAction::Disconnect]
    }

    fn credential_state(&self) -> CredentialState {
        match self.credentials_manager.credential_state().current() {
            CredentialState::Valid if self.tracker.lacks_a_scope() => {
                CredentialState::ReauthRequired
            }
            state => state,
        }
    }

    fn status_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.status_changes.subscribe())
    }

    fn token_expiry(&self) -> Option<SystemTime> {
        *self.token_expires_at.read_recover()
    }

    fn name_badges(&self) -> Vec<HeroBadge> {
        let mut badges = vec![HeroBadge {
            label: messages::user_id_badge(self.config.broadcaster.user_id()).into(),
            tone: HeroBadgeTone::Neutral,
            is_identifier: true,
        }];
        let tier = self.tier();
        badges.push(HeroBadge {
            label: tier.label().into(),
            tone: if tier == BroadcasterTier::Standard {
                HeroBadgeTone::Neutral
            } else {
                HeroBadgeTone::Positive
            },
            is_identifier: false,
        });
        badges
    }
}

impl BuiltinHealth for TwitchIntegrationBundle {
    fn metrics(&self) -> [HealthMetric; 4] {
        [
            HealthMetric {
                id: CHAT_METRIC,
                value: self.chat_health_value(),
            },
            HealthMetric {
                id: EVENTSUB_METRIC,
                value: self.eventsub_health_value(),
            },
            HealthMetric {
                id: HealthMetricId::VIEWERS,
                value: self.viewers_health_value(),
            },
            HealthMetric {
                id: API_CALLS_METRIC,
                value: self.api_calls_health_value(),
            },
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health_tx.subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

impl BuiltinContent for TwitchIntegrationBundle {
    fn sections(&self) -> Vec<DetailSection> {
        let scopes_list = DetailSection::ScopesList {
            title: labels::OAUTH_SCOPES.into(),
            icon: SectionIcon::new("key"),
            icon_tint: Some(Tone::Caution),
            scopes: TWITCH_BROADCASTER_SCOPES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        };

        let records = self.tracker.snapshot();
        let event_counts = self.tracker.event_counts();
        let dropped_kind = records
            .iter()
            .find(|r| matches!(r.status, SubStatus::Failed(_) | SubStatus::Retrying(_)))
            .map(SubscriptionRecord::label);

        let sub_items: Vec<SubscriptionRow> = records
            .iter()
            .map(|r| {
                let (status, error_label) = match &r.status {
                    SubStatus::Active => (SubscriptionStatus::Active, None),
                    SubStatus::Pending => (SubscriptionStatus::Degraded, None),
                    SubStatus::Retrying(_) => (
                        SubscriptionStatus::Error,
                        Some(labels::RETRY_PENDING.into()),
                    ),
                    SubStatus::Failed(failure) => (
                        SubscriptionStatus::Error,
                        Some(messages::subscription_failure(failure).into()),
                    ),
                };
                let event_count = error_label
                    .is_none()
                    .then(|| event_counts.get(&r.kind).copied().unwrap_or(0));
                SubscriptionRow {
                    kind: r.kind.clone(),
                    name: r.label(),
                    status,
                    version: Some(format!("v{}", r.version)),
                    event_count,
                    error_label,
                }
            })
            .collect();

        let eventsub_list = DetailSection::SubscriptionList {
            title: labels::EVENTSUB_SUBSCRIPTIONS.into(),
            icon: SectionIcon::new("rss"),
            icon_tint: Some(Tone::ThemeBrand),
            items: sub_items.into(),
            banner: dropped_kind.map(|kind| {
                MessageRef::new(labels::SUBSCRIPTION_DROPPED)
                    .with_arg("kind", kind)
                    .into()
            }),
        };

        vec![DetailSection::TwoColumn {
            left: Box::new(scopes_list),
            right: Box::new(eventsub_list),
        }]
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.tracker.revisions())
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::test_support::MemoryCredentials;

    use forge_platform_core::{
        BuiltinContent, BuiltinHealth, BuiltinStatus, CollectionId, QuickActionChoiceSource,
        QuickActionFieldKind, QuickActionFieldValue, QuickActionLiveness, QuickActions,
    };

    use std::collections::BTreeMap;

    use super::*;
    use crate::subscriptions::{
        SubStatus, SubscriptionFailure, SubscriptionRecord, SubscriptionTracker,
    };

    fn make_bundle(state: ChatSessionState) -> Arc<TwitchIntegrationBundle> {
        make_bundle_with_tracker(state, SubscriptionTracker::default())
    }

    fn make_bundle_with_tracker(
        state: ChatSessionState,
        tracker: SubscriptionTracker,
    ) -> Arc<TwitchIntegrationBundle> {
        make_bundle_full(state, tracker, BroadcasterTier::Standard)
    }

    pub(super) fn make_bundle_with_tier(
        state: ChatSessionState,
        tier: BroadcasterTier,
    ) -> Arc<TwitchIntegrationBundle> {
        make_bundle_full(state, SubscriptionTracker::default(), tier)
    }

    fn make_bundle_full(
        state: ChatSessionState,
        tracker: SubscriptionTracker,
        tier: BroadcasterTier,
    ) -> Arc<TwitchIntegrationBundle> {
        TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
            state,
            tracker,
            tier,
            ..crate::test_support::TestBundle::default()
        })
    }

    fn moved(revisions: &mut CollectionRevisions) -> bool {
        futures_util::FutureExt::now_or_never(revisions.changed()).is_some()
    }

    fn record(kind: &str, status: SubStatus) -> SubscriptionRecord {
        SubscriptionRecord {
            kind: kind.to_owned(),
            direction: None,
            version: "1".to_owned(),
            status,
            subscription_id: None,
        }
    }

    fn bundle_tracking(records: Vec<SubscriptionRecord>) -> Arc<TwitchIntegrationBundle> {
        let tracker = SubscriptionTracker::default();
        tracker.reset(records);
        make_bundle_with_tracker(ChatSessionState::Connected, tracker)
    }

    fn status_revisions(bundle: &TwitchIntegrationBundle) -> CollectionRevisions {
        bundle
            .status_revisions()
            .expect("twitch declares a status signal")
    }

    fn affiliate() -> Arc<TwitchIntegrationBundle> {
        make_bundle_with_tier(ChatSessionState::Connected, BroadcasterTier::Affiliate)
    }

    fn revision_moved(revisions: &mut forge_platform_core::CollectionRevisions) -> bool {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(revisions.changed());
        matches!(
            changed.poll(&mut context),
            std::task::Poll::Ready(forge_platform_core::RevisionWait::Changed)
        )
    }

    fn metric_value<'a>(metrics: &'a [HealthMetric], id: &HealthMetricId) -> &'a HealthValue {
        &metrics
            .iter()
            .find(|metric| &metric.id == id)
            .unwrap_or_else(|| panic!("no metric {id}"))
            .value
    }

    fn status_metric(
        bundle: &TwitchIntegrationBundle,
        id: &HealthMetricId,
    ) -> (bool, HealthText, Option<HealthText>) {
        let metrics = BuiltinHealth::metrics(bundle);
        let HealthValue::Status {
            active,
            label,
            detail,
        } = metric_value(&metrics, id).clone()
        else {
            panic!("expected Status variant for {id}");
        };
        (active, label, detail)
    }

    fn bundle_recording_helix(
        broadcaster_id: &str,
    ) -> (
        Arc<TwitchIntegrationBundle>,
        Arc<crate::test_support::MockTransport>,
    ) {
        let transport = Arc::new(crate::test_support::MockTransport::returning_sequence(
            Vec::new(),
        ));
        let bundle = TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
            transport: Arc::clone(&transport) as Arc<dyn HelixTransport>,
            broadcaster_id: broadcaster_id.to_owned(),
            ..crate::test_support::TestBundle::default()
        });
        (bundle, transport)
    }

    async fn requests_reached(
        transport: &crate::test_support::MockTransport,
        path: &str,
        expected: usize,
    ) -> usize {
        let count = || {
            (0..transport.call_count())
                .filter(|index| transport.request(*index).path == path)
                .count()
        };
        tokio::time::timeout(HANG_GUARD, async {
            while count() < expected {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the spawned sync never reached the transport");
        count()
    }

    async fn every_task_released(bundle: &Arc<TwitchIntegrationBundle>) {
        forge_test_support::settle_until("every bridge released the bundle", || {
            Arc::strong_count(bundle) == 1
        })
        .await;
    }

    const GOALS_PATH: &str = "/helix/goals";
    const SHIELD_PATH: &str = "/helix/moderation/shield_mode";
    const HANG_GUARD: Duration = Duration::from_secs(30);

    fn dropped_banner(kind: impl Into<UserText>) -> UserText {
        MessageRef::new(labels::SUBSCRIPTION_DROPPED)
            .with_arg("kind", kind.into())
            .into()
    }

    fn subscription_list(
        bundle: &TwitchIntegrationBundle,
    ) -> (Vec<SubscriptionRow>, Option<UserText>) {
        let content: &dyn BuiltinContent = bundle;
        let sections = content.sections();
        let DetailSection::TwoColumn { right, .. } = sections.into_iter().next().unwrap() else {
            panic!("expected TwoColumn as the first section");
        };
        let DetailSection::SubscriptionList { items, banner, .. } = *right else {
            panic!("expected SubscriptionList on the right");
        };
        (items.to_vec(), banner)
    }

    fn sent_raid_dropped() -> SubscriptionRecord {
        SubscriptionRecord {
            direction: Some(crate::vocabulary::RaidDirection::Sent),
            ..record(
                "channel.raid",
                SubStatus::Failed(SubscriptionFailure::Revoked("user_removed".to_owned())),
            )
        }
    }

    fn twitch_sub_action_registry() -> forge_registry::SubActionRegistry {
        use crate::sub_actions::register_twitch_sub_actions;
        use crate::test_support::MockTransport;

        let mut reg = forge_registry::SubActionRegistry::new();
        register_twitch_sub_actions(
            &mut reg,
            Arc::new(MockTransport::returning(Ok(serde_json::Value::Null))),
            Arc::new(crate::account::broadcaster::BroadcasterSlot::default()),
            TwitchLifecycle::new(),
            None,
        )
        .unwrap();
        reg
    }

    fn form_field_keys(
        field: &forge_registry::FormField,
        out: &mut std::collections::BTreeSet<String>,
    ) {
        out.insert(field.key().to_owned());
        if let forge_registry::FormField::Optional { inner, .. } = field {
            form_field_keys(inner, out);
        }
    }

    fn poison<T: Send + Sync>(lock: &std::sync::RwLock<T>) {
        std::thread::scope(|scope| {
            let holder = scope.spawn(|| {
                let _guard = lock.write().unwrap();
                panic!("poisoning the lock on purpose");
            });
            assert!(holder.join().is_err());
        });
    }

    fn shield_labels(b: &TwitchIntegrationBundle) -> Vec<String> {
        b.actions()
            .into_iter()
            .filter(|a| {
                a.subaction_template
                    .kind_id
                    .starts_with("twitch.moderation.shield_mode")
            })
            .map(|a| a.label.code_or_text())
            .collect()
    }

    fn shield_begun(bundle: &TwitchIntegrationBundle) {
        bundle.lifecycle.apply_notification(
            "channel.shield_mode.begin",
            &serde_json::Value::Null,
            "1",
        );
    }

    mod status_revision {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::same_state(ChatSessionState::Connecting, ChatSessionState::Connecting, false)]
        #[case::lost_connection(
            ChatSessionState::Connecting,
            ChatSessionState::Reconnecting { attempt: 1 },
            true
        )]
        #[case::only_attempt_changes(
            ChatSessionState::Reconnecting { attempt: 1 },
            ChatSessionState::Reconnecting { attempt: 2 },
            false
        )]
        #[tokio::test]
        async fn moves_only_on_shown_connection_change(
            #[case] from: ChatSessionState,
            #[case] to: ChatSessionState,
            #[case] moves: bool,
        ) {
            let bundle = make_bundle(from);
            bundle.on_chat_state_changed(from);
            let mut revisions = status_revisions(&bundle);

            bundle.on_chat_state_changed(to);

            assert_eq!(moved(&mut revisions), moves);
        }

        #[rstest]
        #[case::none_replaced_by_none(None, None, false)]
        #[case::refreshed_token(None, Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)), true)]
        #[case::same_expiry(
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
            false
        )]
        #[tokio::test]
        async fn moves_only_on_token_expiry_change(
            #[case] from: Option<SystemTime>,
            #[case] to: Option<SystemTime>,
            #[case] moves: bool,
        ) {
            let bundle = make_bundle(ChatSessionState::Connected);
            bundle.record_token_expiry(from);
            let mut revisions = status_revisions(&bundle);

            bundle.record_token_expiry(to);

            assert_eq!(moved(&mut revisions), moves);
        }

        #[rstest]
        #[case::same_tier(BroadcasterTier::Standard, false)]
        #[case::promoted(BroadcasterTier::Partner, true)]
        #[tokio::test]
        async fn moves_only_on_tier_change(#[case] to: BroadcasterTier, #[case] moves: bool) {
            let bundle = make_bundle(ChatSessionState::Connected);
            let mut revisions = status_revisions(&bundle);

            bundle.record_tier(to);

            assert_eq!(moved(&mut revisions), moves);
        }

        #[tokio::test]
        async fn recorded_tier_is_reported() {
            let bundle = make_bundle(ChatSessionState::Connected);

            bundle.record_tier(BroadcasterTier::Partner);

            assert_eq!(bundle.tier(), BroadcasterTier::Partner);
        }
    }

    mod credential_state {
        use super::*;

        fn follow_topic(status: SubStatus) -> SubscriptionRecord {
            SubscriptionRecord {
                version: "2".to_owned(),
                ..record("channel.follow", status)
            }
        }

        fn missing_scope() -> SubStatus {
            SubStatus::Failed(SubscriptionFailure::MissingScope)
        }

        #[tokio::test]
        async fn requires_reauth_while_topic_lacks_scope() {
            let bundle = bundle_tracking(vec![follow_topic(missing_scope())]);

            assert_eq!(bundle.credential_state(), CredentialState::ReauthRequired);
        }

        #[tokio::test]
        async fn stays_reauth_after_refresh_while_scope_is_missing() {
            let bundle = bundle_tracking(vec![follow_topic(missing_scope())]);

            bundle
                .credentials_manager
                .credential_state()
                .report(CredentialState::Valid);

            assert_eq!(bundle.credential_state(), CredentialState::ReauthRequired);
        }

        #[tokio::test]
        async fn returns_valid_once_subscriptions_reset_active() {
            let bundle = bundle_tracking(vec![follow_topic(missing_scope())]);

            bundle.tracker.reset(vec![follow_topic(SubStatus::Active)]);

            assert_eq!(bundle.credential_state(), CredentialState::Valid);
        }

        #[tokio::test]
        async fn follows_manager_report() {
            let bundle = make_bundle(ChatSessionState::Connected);

            bundle
                .credentials_manager
                .credential_state()
                .report(CredentialState::ReauthRequired);

            assert_eq!(bundle.credential_state(), CredentialState::ReauthRequired);
        }

        #[tokio::test]
        async fn manager_report_moves_status_revision() {
            let bundle = make_bundle(ChatSessionState::Connected);
            let mut revisions = status_revisions(&bundle);

            bundle
                .credentials_manager
                .credential_state()
                .report(CredentialState::ReauthRequired);

            assert!(moved(&mut revisions));
        }
    }

    mod status {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::connected(ChatSessionState::Connected, ConnectionState::Connected)]
        #[case::connecting(ChatSessionState::Connecting, ConnectionState::Connecting)]
        #[case::reconnecting(
            ChatSessionState::Reconnecting { attempt: 1 },
            ConnectionState::Reconnecting
        )]
        #[case::disconnected(ChatSessionState::Disconnected, ConnectionState::Disconnected)]
        fn connection_maps_chat_state(
            #[case] chat_state: ChatSessionState,
            #[case] expected: ConnectionState,
        ) {
            let bundle = make_bundle(chat_state);

            assert_eq!(BuiltinStatus::connection(bundle.as_ref()), expected);
        }

        #[test]
        fn hero_name_is_login() {
            let bundle = make_bundle(ChatSessionState::Connected);

            assert_eq!(
                BuiltinStatus::hero_name(bundle.as_ref()).as_deref(),
                Some("streamer")
            );
        }
    }

    mod name_badges {
        use rstest::rstest;

        use super::*;

        #[test]
        fn first_badge_is_user_id_identifier() {
            let bundle = make_bundle(ChatSessionState::Connected);

            let badges = BuiltinStatus::name_badges(bundle.as_ref());

            assert_eq!(
                (badges[0].label.clone(), badges[0].is_identifier),
                (messages::user_id_badge("1").into(), true)
            );
        }

        #[rstest]
        #[case::standard_neutral(BroadcasterTier::Standard, HeroBadgeTone::Neutral)]
        #[case::affiliate_positive(BroadcasterTier::Affiliate, HeroBadgeTone::Positive)]
        #[case::partner_positive(BroadcasterTier::Partner, HeroBadgeTone::Positive)]
        fn tier_badge_tone_follows_level(
            #[case] tier: BroadcasterTier,
            #[case] tone: HeroBadgeTone,
        ) {
            let bundle = make_bundle_with_tier(ChatSessionState::Connected, tier);

            let badges = BuiltinStatus::name_badges(bundle.as_ref());

            let tier_badge = badges
                .iter()
                .find(|badge| badge.label == UserText::from(tier.label()))
                .unwrap_or_else(|| panic!("tier {tier:?} badge missing"));
            assert_eq!(tier_badge.tone, tone);
        }
    }

    mod health_metrics {
        use rstest::rstest;

        use super::*;

        fn chat_message_active() -> SubscriptionRecord {
            SubscriptionRecord {
                subscription_id: Some("sub-1".to_owned()),
                ..record("channel.chat.message", SubStatus::Active)
            }
        }

        #[test]
        fn ids_are_unique() {
            let bundle = make_bundle(ChatSessionState::Connected);

            let ids: Vec<_> = BuiltinHealth::metrics(bundle.as_ref())
                .into_iter()
                .map(|metric| metric.id)
                .collect();

            let unique: std::collections::HashSet<_> = ids.iter().collect();
            assert_eq!(unique.len(), ids.len());
        }

        #[test]
        fn ids_are_catalogued() {
            let bundle = make_bundle(ChatSessionState::Connected);

            let uncatalogued: Vec<String> = BuiltinHealth::metrics(bundle.as_ref())
                .into_iter()
                .map(|metric| metric.id)
                .filter(|id| {
                    *id != HealthMetricId::VIEWERS
                        && !crate::vocabulary::messages::TWITCH_MESSAGES
                            .codes
                            .contains(id.label().code())
                })
                .map(|id| id.to_string())
                .collect();
            assert_eq!(uncatalogued, Vec::<String>::new());
        }

        #[rstest]
        #[case::connected(
            ChatSessionState::Connected,
            true,
            message_text(messages::health_chat_joined())
        )]
        #[case::disconnected(
            ChatSessionState::Disconnected,
            false,
            HealthText::Connection(ConnectionState::Disconnected)
        )]
        fn chat_metric_follows_connection(
            #[case] state: ChatSessionState,
            #[case] active: bool,
            #[case] label: HealthText,
        ) {
            let bundle = make_bundle(state);

            let (got_active, got_label, _) = status_metric(&bundle, &CHAT_METRIC);

            assert_eq!((got_active, got_label), (active, label));
        }

        #[test]
        fn chat_metric_names_joined_channel() {
            let bundle = make_bundle(ChatSessionState::Connected);

            let (_, _, detail) = status_metric(&bundle, &CHAT_METRIC);

            assert_eq!(
                detail,
                Some(HealthText::Text(VerbatimText::new("#streamer").into()))
            );
        }

        #[rstest]
        #[case::one_active(
            vec![chat_message_active(), record("channel.subscribe", SubStatus::Pending)],
            1,
            true
        )]
        #[case::none_active(vec![record("channel.subscribe", SubStatus::Pending)], 0, false)]
        fn eventsub_metric_counts_active_subscriptions(
            #[case] records: Vec<SubscriptionRecord>,
            #[case] active_count: usize,
            #[case] active: bool,
        ) {
            let bundle = bundle_tracking(records);

            let (got_active, label, _) = status_metric(&bundle, &EVENTSUB_METRIC);

            assert_eq!(
                (label, got_active),
                (
                    message_text(messages::health_eventsub_subs(active_count)),
                    active
                )
            );
        }

        #[test]
        fn eventsub_metric_names_transport() {
            let bundle = bundle_tracking(vec![chat_message_active()]);

            let (_, _, detail) = status_metric(&bundle, &EVENTSUB_METRIC);

            assert_eq!(
                detail,
                Some(HealthText::Text(
                    VerbatimText::new(EVENTSUB_TRANSPORT).into()
                ))
            );
        }

        #[tokio::test]
        async fn api_calls_metric_counts_helix_calls_dispatched_this_session() {
            let bundle = make_bundle(ChatSessionState::Connected);
            let health: &dyn BuiltinHealth = bundle.as_ref();
            let before = metric_value(&health.metrics(), &API_CALLS_METRIC).clone();

            let sent = bundle
                .helix
                .send(forge_net::GatewayRequest::get("users"))
                .await;

            assert_eq!(
                (
                    before,
                    sent.is_err(),
                    metric_value(&health.metrics(), &API_CALLS_METRIC).clone()
                ),
                (
                    HealthValue::Count { value: 0 },
                    true,
                    HealthValue::Count { value: 1 }
                )
            );
        }
    }

    mod subscription_rows {
        use rstest::rstest;

        use super::*;

        fn mixed_tracker_rows() -> Vec<SubscriptionRow> {
            let bundle = bundle_tracking(vec![
                SubscriptionRecord {
                    subscription_id: Some("sub-abc".to_owned()),
                    ..record("channel.chat.message", SubStatus::Active)
                },
                record("channel.subscribe", SubStatus::Pending),
                record(
                    "channel.cheer",
                    SubStatus::Retrying(SubscriptionFailure::Refused(503)),
                ),
                SubscriptionRecord {
                    version: "2".to_owned(),
                    ..record(
                        "channel.follow",
                        SubStatus::Failed(SubscriptionFailure::MissingScope),
                    )
                },
            ]);
            subscription_list(&bundle).0
        }

        #[rstest]
        #[case::active(0, "channel.chat.message", SubscriptionStatus::Active, None)]
        #[case::pending_degraded(1, "channel.subscribe", SubscriptionStatus::Degraded, None)]
        #[case::retrying_error(
            2,
            "channel.cheer",
            SubscriptionStatus::Error,
            Some(UserText::from(labels::RETRY_PENDING))
        )]
        #[case::failed_error(
            3,
            "channel.follow",
            SubscriptionStatus::Error,
            Some(UserText::from(messages::subscription_failure(&SubscriptionFailure::MissingScope)))
        )]
        fn map_tracker_status(
            #[case] index: usize,
            #[case] name: &str,
            #[case] status: SubscriptionStatus,
            #[case] error: Option<UserText>,
        ) {
            let row = mixed_tracker_rows()[index].clone();

            assert_eq!(
                (row.name, row.status, row.error_label),
                (UserText::from(VerbatimText::new(name)), status, error)
            );
        }

        #[test]
        fn count_events_by_topic_with_none_on_failed_row() {
            let tracker = SubscriptionTracker::default();
            tracker.reset(vec![
                record("channel.raid", SubStatus::Active),
                record("channel.follow", SubStatus::Active),
                record(
                    "channel.ban",
                    SubStatus::Failed(SubscriptionFailure::Transport),
                ),
            ]);
            let bundle = make_bundle_with_tracker(ChatSessionState::Connected, tracker.clone());

            for kind in ["channel.raid", "channel.raid", "channel.ban"] {
                tracker.record_event(kind);
            }

            let counts: Vec<Option<u64>> = subscription_list(&bundle)
                .0
                .iter()
                .map(|row| row.event_count)
                .collect();
            assert_eq!(counts, vec![Some(2), Some(0), None]);
        }

        #[test]
        fn recorded_event_moves_content_revision() {
            let tracker = SubscriptionTracker::default();
            tracker.reset(vec![record("channel.raid", SubStatus::Active)]);
            let bundle = make_bundle_with_tracker(ChatSessionState::Connected, tracker.clone());
            let mut revisions = bundle
                .content_revisions()
                .expect("twitch declares a content signal");

            tracker.record_event("channel.raid");

            assert!(moved(&mut revisions));
        }

        #[test]
        fn raid_row_names_its_direction() {
            let bundle = bundle_tracking(vec![sent_raid_dropped()]);

            let (items, _) = subscription_list(&bundle);

            assert_eq!(
                items[0].name,
                messages::subscription_label(
                    "channel.raid",
                    Some(crate::vocabulary::RaidDirection::Sent)
                )
            );
        }

        #[test]
        fn empty_without_records() {
            let (items, _) = subscription_list(&make_bundle(ChatSessionState::Connected));

            assert!(items.is_empty());
        }
    }

    mod dropped_banner {
        use super::*;

        #[test]
        fn names_retrying_topic() {
            let bundle = bundle_tracking(vec![
                record("channel.chat.message", SubStatus::Active),
                record(
                    "channel.cheer",
                    SubStatus::Retrying(SubscriptionFailure::Refused(503)),
                ),
                record(
                    "channel.follow",
                    SubStatus::Failed(SubscriptionFailure::MissingScope),
                ),
            ]);

            let (_, banner) = subscription_list(&bundle);

            assert_eq!(
                banner,
                Some(dropped_banner(VerbatimText::new("channel.cheer")))
            );
        }

        #[test]
        fn names_given_up_topic_when_none_retrying() {
            let bundle = bundle_tracking(vec![
                record("channel.chat.message", SubStatus::Active),
                record(
                    "channel.ban",
                    SubStatus::Failed(SubscriptionFailure::Revoked("user_removed".to_owned())),
                ),
            ]);

            let (_, banner) = subscription_list(&bundle);

            assert_eq!(
                banner,
                Some(dropped_banner(VerbatimText::new("channel.ban")))
            );
        }

        #[test]
        fn names_raid_direction() {
            let bundle = bundle_tracking(vec![sent_raid_dropped()]);

            let (_, banner) = subscription_list(&bundle);

            assert_eq!(
                banner,
                Some(dropped_banner(messages::subscription_label(
                    "channel.raid",
                    Some(crate::vocabulary::RaidDirection::Sent)
                )))
            );
        }

        #[test]
        fn absent_without_records() {
            let (_, banner) = subscription_list(&make_bundle(ChatSessionState::Connected));

            assert_eq!(banner, None);
        }
    }

    mod sections {
        use super::*;

        #[test]
        fn never_include_broadcaster_info_card() {
            let bundle =
                make_bundle_with_tier(ChatSessionState::Connected, BroadcasterTier::Partner);

            let sections = BuiltinContent::sections(bundle.as_ref());

            assert!(
                !sections
                    .iter()
                    .any(|s| matches!(s, DetailSection::InfoCard { .. }))
            );
        }

        #[test]
        fn pair_scopes_with_subscriptions_side_by_side() {
            let bundle = make_bundle(ChatSessionState::Connected);
            let sections = BuiltinContent::sections(bundle.as_ref());

            let DetailSection::TwoColumn { left, right } = &sections[0] else {
                panic!("expected TwoColumn as the first section");
            };
            let DetailSection::ScopesList {
                title: left_title,
                scopes,
                ..
            } = left.as_ref()
            else {
                panic!("expected ScopesList on the left");
            };
            let DetailSection::SubscriptionList {
                title: right_title, ..
            } = right.as_ref()
            else {
                panic!("expected SubscriptionList on the right");
            };
            assert_eq!(
                (
                    left_title.clone(),
                    scopes
                        .iter()
                        .map(String::as_str)
                        .eq(TWITCH_BROADCASTER_SCOPES.iter().copied()),
                    right_title.clone()
                ),
                (
                    UserText::from(labels::OAUTH_SCOPES),
                    true,
                    UserText::from(labels::EVENTSUB_SUBSCRIPTIONS)
                )
            );
        }
    }

    mod reward_revision {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::first_connection(&[], ChatSessionState::Connected, true)]
        #[case::reconnecting(
            &[ChatSessionState::Connected],
            ChatSessionState::Reconnecting { attempt: 1 },
            false
        )]
        #[case::reconnected(
            &[ChatSessionState::Connected, ChatSessionState::Reconnecting { attempt: 1 }],
            ChatSessionState::Connected,
            true
        )]
        #[case::repeated_connected(&[ChatSessionState::Connected], ChatSessionState::Connected, false)]
        #[tokio::test]
        async fn bumps_only_on_fresh_connection(
            #[case] before: &[ChatSessionState],
            #[case] next: ChatSessionState,
            #[case] bumps: bool,
        ) {
            let bundle = make_bundle(ChatSessionState::Disconnected);
            for state in before {
                bundle.on_chat_state_changed(*state);
            }
            let mut revisions = bundle.lifecycle().reward_revisions();

            bundle.on_chat_state_changed(next);

            assert_eq!(revision_moved(&mut revisions), bumps);
        }
    }

    mod creator_goals {
        use super::*;

        #[tokio::test]
        async fn sync_once_per_fresh_connection() {
            let (bundle, transport) = bundle_recording_helix("1");
            let steps = [
                (ChatSessionState::Connected, 1),
                (ChatSessionState::Connected, 1),
                (ChatSessionState::Reconnecting { attempt: 1 }, 1),
                (ChatSessionState::Connected, 2),
                (ChatSessionState::Disconnected, 2),
                (ChatSessionState::Connecting, 2),
                (ChatSessionState::Connected, 3),
            ];

            for (state, expected_syncs) in steps {
                bundle.on_chat_state_changed(state);
                assert_eq!(
                    requests_reached(&transport, GOALS_PATH, expected_syncs).await,
                    expected_syncs,
                    "after {state:?}"
                );
            }
        }

        #[tokio::test]
        async fn sync_asks_for_configured_broadcaster() {
            let (bundle, transport) = bundle_recording_helix("4242");

            bundle.on_chat_state_changed(ChatSessionState::Connected);
            requests_reached(&transport, GOALS_PATH, 1).await;

            let queries: Vec<Vec<(String, String)>> = (0..transport.call_count())
                .map(|index| transport.request(index))
                .filter(|request| request.path == GOALS_PATH)
                .map(|request| request.query)
                .collect();
            assert_eq!(
                queries,
                vec![vec![("broadcaster_id".to_owned(), "4242".to_owned())]]
            );
        }
    }

    mod shield_seed {
        use super::*;

        #[tokio::test]
        async fn asks_helix_nothing_before_first_connection() {
            const SCHEDULER_TURNS: usize = 64;
            let (_bundle, transport) = bundle_recording_helix("4242");

            for _ in 0..SCHEDULER_TURNS {
                tokio::task::yield_now().await;
            }

            assert_eq!(transport.call_count(), 0);
        }

        #[tokio::test]
        async fn runs_on_first_connection() {
            let (bundle, transport) = bundle_recording_helix("4242");

            bundle.on_chat_state_changed(ChatSessionState::Connected);

            assert_eq!(requests_reached(&transport, SHIELD_PATH, 1).await, 1);
        }

        #[tokio::test]
        async fn runs_once_per_fresh_connection() {
            let (bundle, transport) = bundle_recording_helix("4242");

            for state in [
                ChatSessionState::Connected,
                ChatSessionState::Connected,
                ChatSessionState::Reconnecting { attempt: 1 },
                ChatSessionState::Connected,
            ] {
                bundle.on_chat_state_changed(state);
            }

            assert_eq!(requests_reached(&transport, SHIELD_PATH, 2).await, 2);
        }
    }

    mod quick_actions {
        use rstest::rstest;

        use super::*;

        #[test]
        fn rewards_manager_targets_declared_collection() {
            let bundle = affiliate();
            let declared: Vec<CollectionId> =
                forge_platform_core::BuiltinCollections::collections(bundle.as_ref())
                    .into_iter()
                    .map(|metadata| metadata.id)
                    .collect();

            let targets: Vec<CollectionId> = bundle
                .actions()
                .into_iter()
                .filter_map(|action| action.collection)
                .collect();

            assert_eq!(targets, declared);
        }

        #[rstest]
        #[case::start_poll(labels::START_POLL, QuickActionLiveness::Absent)]
        #[case::end_poll(labels::END_POLL_NOW, QuickActionLiveness::Live)]
        #[case::cancel_poll(labels::CANCEL_POLL, QuickActionLiveness::Live)]
        #[case::start_prediction(labels::START_PREDICTION, QuickActionLiveness::Absent)]
        #[case::lock_prediction(labels::LOCK_PREDICTION, QuickActionLiveness::Absent)]
        #[case::resolve_prediction(labels::RESOLVE_PAY_OUT, QuickActionLiveness::Live)]
        #[case::cancel_prediction(labels::CANCEL_REFUND, QuickActionLiveness::Live)]
        #[case::start_raid(labels::START_RAID, QuickActionLiveness::Absent)]
        #[case::cancel_raid(labels::CANCEL_RAID, QuickActionLiveness::Live)]
        fn gated_action_carries_target_liveness(
            #[case] code: forge_types::MessageCode,
            #[case] expected: QuickActionLiveness,
        ) {
            let bundle = affiliate();
            bundle.lifecycle.apply_notification(
                "channel.poll.begin",
                &serde_json::Value::Null,
                "1",
            );
            bundle.lifecycle.apply_notification(
                "channel.prediction.lock",
                &serde_json::Value::Null,
                "1",
            );
            bundle.lifecycle.raid_started();

            let by_label: BTreeMap<String, QuickActionLiveness> = bundle
                .actions()
                .into_iter()
                .map(|a| (a.label.code_or_text(), a.liveness))
                .collect();

            assert_eq!(by_label.get(&code.to_string()), Some(&expected));
        }

        #[test]
        fn only_removing_actions_are_destructive() {
            let mut destructive: Vec<String> = affiliate()
                .actions()
                .into_iter()
                .filter(|a| a.destructive)
                .map(|a| a.label.code_or_text())
                .collect();
            destructive.sort();

            let mut expected = vec![
                labels::BAN_USER.to_string(),
                labels::CANCEL_REFUND.to_string(),
                labels::CANCEL_POLL.to_string(),
                labels::CANCEL_RAID.to_string(),
                labels::CLEAR_CHAT.to_string(),
                labels::REJECT_REFUND.to_string(),
                labels::REMOVE_MOD.to_string(),
                labels::REMOVE_VIP.to_string(),
            ];
            expected.sort();
            assert_eq!(destructive, expected);
        }

        #[rstest]
        #[case::add_vip(labels::ADD_VIP, crate::vocabulary::sub_action_ids::MODERATION_ADD_VIP)]
        #[case::remove_vip(
            labels::REMOVE_VIP,
            crate::vocabulary::sub_action_ids::MODERATION_REMOVE_VIP
        )]
        #[case::add_mod(
            labels::ADD_MOD,
            crate::vocabulary::sub_action_ids::MODERATION_ADD_MODERATOR
        )]
        #[case::remove_mod(
            labels::REMOVE_MOD,
            crate::vocabulary::sub_action_ids::MODERATION_REMOVE_MODERATOR
        )]
        fn role_action_runs_own_sub_action(
            #[case] label: forge_types::MessageCode,
            #[case] kind_id: &str,
        ) {
            let actions = make_bundle(ChatSessionState::Connected).actions();

            let action = actions
                .iter()
                .find(|a| a.label == UserText::from(label.clone()));

            assert_eq!(
                action.map(|a| a.subaction_template.kind_id.as_str()),
                Some(kind_id)
            );
        }

        #[test]
        fn groups_follow_declared_order() {
            let mut groups: Vec<UserText> = Vec::new();
            for a in affiliate().actions() {
                if let Some(group) = a.group
                    && !groups.contains(&group.label)
                {
                    groups.push(group.label);
                }
            }

            assert_eq!(
                groups,
                [
                    labels::STREAM_INFO,
                    labels::POLLS,
                    labels::PREDICTIONS,
                    labels::CHAT,
                    labels::MODERATION,
                    labels::RAIDS_ADS,
                    labels::CHANNEL_POINTS,
                ]
                .map(UserText::from)
            );
        }

        #[rstest]
        #[case::connected(ChatSessionState::Connected, true)]
        #[case::disconnected(ChatSessionState::Disconnected, false)]
        fn enabled_follows_chat_connection(#[case] state: ChatSessionState, #[case] enabled: bool) {
            let bundle = make_bundle_with_tier(state, BroadcasterTier::Affiliate);

            assert!(bundle.actions().iter().all(|a| a.enabled == enabled));
        }

        #[test]
        fn every_field_key_is_consumed_by_its_runner() {
            let reg = twitch_sub_action_registry();

            let mut unknown = Vec::new();
            for action in affiliate().actions() {
                let kind = &action.subaction_template.kind_id;
                let mut known: std::collections::BTreeSet<String> =
                    action.subaction_template.config.keys().cloned().collect();
                if let Some(runner) = reg.get(kind) {
                    known.extend(runner.default_config().into_keys());
                    for f in runner.config_fields() {
                        form_field_keys(&f, &mut known);
                    }
                }
                unknown.extend(
                    action
                        .fields
                        .iter()
                        .filter(|field| !known.contains(&field.key))
                        .map(|field| format!("{kind}: {}", field.key)),
                );
            }

            assert_eq!(unknown, Vec::<String>::new());
        }

        #[test]
        fn filled_template_passes_runner_validation() {
            let reg = twitch_sub_action_registry();

            let problems: BTreeMap<String, String> = affiliate()
                .actions()
                .into_iter()
                .filter(|action| !action.fields.is_empty())
                .filter_map(|action| {
                    let typed: BTreeMap<String, QuickActionFieldValue> = action
                        .fields
                        .iter()
                        .filter_map(|field| match field.kind {
                            QuickActionFieldKind::Text => Some((
                                field.key.clone(),
                                QuickActionFieldValue::Text("Nova".to_owned()),
                            )),
                            QuickActionFieldKind::Multiline => Some((
                                field.key.clone(),
                                QuickActionFieldValue::Text("Yes\nNo".to_owned()),
                            )),
                            QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(
                                _,
                            )) => Some((
                                field.key.clone(),
                                QuickActionFieldValue::Text("live-item-1".to_owned()),
                            )),
                            _ => None,
                        })
                        .collect();
                    let step = action.merge_config(&typed);
                    let runner = reg.get(&step.kind_id)?;
                    let error = runner.validate_config(&step.config).err()?;
                    Some((action.label.code_or_text(), error.to_string()))
                })
                .collect();

            assert!(problems.is_empty(), "{problems:?}");
        }

        #[test]
        fn free_text_fields_open_blank() {
            let mut prefilled = Vec::new();
            for action in affiliate().actions() {
                for field in &action.fields {
                    if !matches!(
                        field.kind,
                        QuickActionFieldKind::Text | QuickActionFieldKind::Multiline
                    ) {
                        continue;
                    }
                    let prefilled_default = match &field.default {
                        None => false,
                        Some(QuickActionFieldValue::Text(text)) => !text.is_empty(),
                        Some(_) => true,
                    };
                    let prefilled_config = matches!(
                        action.subaction_template.config.get(&field.key),
                        Some(value) if *value != forge_types::Variant::String(String::new())
                    );
                    if prefilled_default || prefilled_config {
                        prefilled.push(field.key.clone());
                    }
                }
            }

            assert_eq!(prefilled, Vec::<String>::new());
        }

        #[test]
        fn static_choice_default_is_listed_option() {
            let mut checked = std::collections::BTreeSet::new();
            let mut unlisted = Vec::new();
            for action in affiliate().actions() {
                for field in &action.fields {
                    let QuickActionFieldKind::Choice(QuickActionChoiceSource::Static(options)) =
                        &field.kind
                    else {
                        continue;
                    };
                    let Some(QuickActionFieldValue::Text(default)) = &field.default else {
                        continue;
                    };
                    if !options.iter().any(|opt| &opt.value == default) {
                        unlisted.push(field.key.clone());
                    }
                    checked.insert(field.key.clone());
                }
            }

            assert_eq!(
                (
                    unlisted,
                    [
                        crate::vocabulary::config_keys::COLOR,
                        crate::vocabulary::config_keys::DURATION_SECONDS
                    ]
                    .iter()
                    .all(|key| checked.contains(*key))
                ),
                (Vec::<String>::new(), true),
                "checked {checked:?}"
            );
        }

        #[test]
        fn shield_toggle_follows_live_shield_state() {
            let bundle = make_bundle(ChatSessionState::Connected);
            let before = shield_labels(&bundle);

            shield_begun(&bundle);

            assert_eq!(
                (before, shield_labels(&bundle)),
                (
                    vec![labels::START_SHIELD_MODE.to_string()],
                    vec![labels::END_SHIELD_MODE.to_string()]
                )
            );
        }

        #[test]
        fn shield_change_moves_published_revision() {
            let bundle = make_bundle(ChatSessionState::Connected);
            let Some(mut revisions) = QuickActions::revisions(bundle.as_ref()) else {
                panic!("twitch publishes quick action revisions");
            };

            shield_begun(&bundle);

            assert!(revision_moved(&mut revisions));
        }
    }

    mod poisoned_lock {
        use super::*;

        #[tokio::test]
        async fn connected_at_still_records_both_transitions() {
            let bundle = make_bundle(ChatSessionState::Disconnected);
            poison(&bundle.connected_at);
            let read = || bundle.connected_at.read_recover().is_some();

            bundle.on_chat_state_changed(ChatSessionState::Connected);
            let after_connect = read();
            bundle.on_chat_state_changed(ChatSessionState::Disconnected);

            assert_eq!((after_connect, read()), (true, false));
        }

        #[tokio::test]
        async fn token_expiry_still_takes_stored_expiry() {
            let expiry = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
            let bundle = TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
                state: ChatSessionState::Connected,
                creds: crate::credentials_manager::tests::seeded_repo(
                    &crate::credentials_manager::tests::stub_cred(expiry),
                ),
                ..crate::test_support::TestBundle::default()
            });
            poison(&bundle.token_expires_at);

            bundle.refresh_identity().await;

            assert!(bundle.token_expires_at.read_recover().is_some());
        }
    }

    mod control {
        use super::*;

        #[tokio::test]
        async fn disconnect_succeeds_without_live_session() {
            let bundle = make_bundle(ChatSessionState::Disconnected);

            let outcome = forge_platform_core::BuiltinControl::disconnect(bundle.as_ref()).await;

            assert_eq!(outcome, Ok(()));
        }
    }

    mod shutdown {
        use super::*;

        #[tokio::test]
        async fn repeated_shutdown_leaves_nothing_running() {
            let creds: Arc<dyn CredentialsRepo> = Arc::new(MemoryCredentials::default());
            let platform = Arc::new(TwitchPlatform::new(
                crate::config::ClientSettings {
                    client_id: "test-client".to_owned(),
                    endpoints: crate::test_support::unreachable_twitch_endpoints(),
                },
                crate::test_support::identity_holding(
                    crate::account::broadcaster::BroadcasterIdentity::new("1", "streamer"),
                )
                .1,
                Arc::clone(&creds),
                Arc::new(TwitchCredentialsManager::new(
                    crate::test_support::unreachable_oauth_client("test-client"),
                    creds,
                )),
                SubscriptionTracker::default(),
                crate::test_support::unreachable_helix_gateway(),
                TwitchLifecycle::new(),
            ));
            let bundle =
                TwitchIntegrationBundle::new(Some("streamer".to_owned()), platform).unwrap();

            bundle.shutdown().await;
            bundle.shutdown().await;

            every_task_released(&bundle).await;
            assert_eq!(
                bundle.platform().connection_state(),
                ConnectionState::Disconnected
            );
        }
    }

    mod expiry_bridge {
        use super::*;

        struct ExpiryBridgeFixture {
            _server: wiremock::MockServer,
            bundle: Arc<TwitchIntegrationBundle>,
            health: HealthStream,
        }

        const ISSUED_TTL_SECS: u64 = 14400;

        async fn expiry_bridge_fixture() -> ExpiryBridgeFixture {
            use wiremock::matchers::{method, path};
            use wiremock::{Mock, MockServer, ResponseTemplate};

            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(
                        serde_json::json!({
                            "access_token": "new_access",
                            "refresh_token": "rotated_refresh",
                            "expires_in": ISSUED_TTL_SECS,
                        }),
                    ),
                )
                .mount(&server)
                .await;
            let stale_expiry = SystemTime::now() + Duration::from_secs(10);
            let repo: Arc<dyn CredentialsRepo> = crate::credentials_manager::tests::seeded_repo(
                &crate::credentials_manager::tests::stub_cred(stale_expiry),
            );
            let credentials_manager = Arc::new(TwitchCredentialsManager::new(
                crate::test_support::oauth_client_at(&server.uri(), "test-client"),
                Arc::clone(&repo),
            ));
            let bundle = TwitchIntegrationBundle::for_test(crate::test_support::TestBundle {
                creds: repo,
                credentials_manager: Some(credentials_manager),
                ..crate::test_support::TestBundle::default()
            });
            TwitchIntegrationBundle::spawn_token_expiry_bridge(&bundle);
            let health = BuiltinHealth::stream(bundle.as_ref());
            ExpiryBridgeFixture {
                _server: server,
                bundle,
                health,
            }
        }

        async fn refresh_stale_token(
            bundle: &TwitchIntegrationBundle,
            failed_access: &str,
        ) -> Option<SystemTime> {
            bundle
                .credentials_manager()
                .refresh(&forge_types::OAuthToken::new(failed_access))
                .await
                .unwrap()
                .expires_at
        }

        async fn next_delta(health: &mut HealthStream) -> Option<HealthDelta> {
            tokio::time::timeout(HANG_GUARD, health.next())
                .await
                .ok()
                .flatten()
        }

        async fn deltas_left_after_retiring(fx: ExpiryBridgeFixture) -> usize {
            let ExpiryBridgeFixture {
                _server,
                bundle,
                mut health,
            } = fx;
            bundle.shutdown().await;
            drop(bundle);
            let count_until_closed = async {
                let mut left = 0;
                while health.next().await.is_some() {
                    left += 1;
                }
                left
            };
            tokio::time::timeout(HANG_GUARD, count_until_closed)
                .await
                .expect("a task kept the health channel open after shutdown")
        }

        #[tokio::test]
        async fn refresh_updates_reported_expiry() {
            let mut fx = expiry_bridge_fixture().await;
            let mut reported = Vec::new();
            let mut renewed = Vec::new();

            for failed_access in ["existing_access", "new_access"] {
                renewed.push(refresh_stale_token(&fx.bundle, failed_access).await);
                next_delta(&mut fx.health).await;
                reported.push(BuiltinStatus::token_expiry(fx.bundle.as_ref()));
            }

            assert_eq!(reported, renewed);
        }

        #[tokio::test]
        async fn refresh_emits_one_api_calls_delta() {
            let mut fx = expiry_bridge_fixture().await;
            let mut deltas = Vec::new();

            for failed_access in ["existing_access", "new_access"] {
                refresh_stale_token(&fx.bundle, failed_access).await;
                deltas.push(next_delta(&mut fx.health).await.map(|delta| delta.metric));
            }

            assert_eq!(
                (deltas, deltas_left_after_retiring(fx).await),
                (vec![Some(API_CALLS_METRIC); 2], 0)
            );
        }

        #[tokio::test]
        async fn expiry_stays_unreported_until_refresh_publishes_one() {
            let fx = expiry_bridge_fixture().await;

            assert_eq!(
                (
                    BuiltinStatus::token_expiry(fx.bundle.as_ref()),
                    deltas_left_after_retiring(fx).await
                ),
                (None, 0)
            );
        }

        #[tokio::test]
        async fn ignores_refreshes_after_bundle_is_retired() {
            let fx = expiry_bridge_fixture().await;
            let before = BuiltinStatus::token_expiry(fx.bundle.as_ref());
            fx.bundle.shutdown().await;

            refresh_stale_token(&fx.bundle, "existing_access").await;
            every_task_released(&fx.bundle).await;

            assert_eq!(
                (
                    BuiltinStatus::token_expiry(fx.bundle.as_ref()),
                    deltas_left_after_retiring(fx).await
                ),
                (before, 0)
            );
        }
    }

    mod catalog {
        use rstest::rstest;

        use super::*;

        fn standard() -> Arc<TwitchIntegrationBundle> {
            make_bundle_with_tier(ChatSessionState::Connected, BroadcasterTier::Standard)
        }

        fn partner() -> Arc<TwitchIntegrationBundle> {
            make_bundle_with_tier(ChatSessionState::Connected, BroadcasterTier::Partner)
        }

        fn disconnected() -> Arc<TwitchIntegrationBundle> {
            make_bundle(ChatSessionState::Disconnected)
        }

        fn dropped_subscriptions() -> Arc<TwitchIntegrationBundle> {
            bundle_tracking(vec![
                record(
                    "channel.cheer",
                    SubStatus::Retrying(SubscriptionFailure::Refused(503)),
                ),
                record(
                    "channel.ban",
                    SubStatus::Failed(SubscriptionFailure::Revoked("user_removed".to_owned())),
                ),
            ])
        }

        fn shield_active() -> Arc<TwitchIntegrationBundle> {
            let bundle = make_bundle(ChatSessionState::Connected);
            shield_begun(&bundle);
            bundle
        }

        #[rstest]
        #[case::standard(standard)]
        #[case::affiliate(affiliate)]
        #[case::partner(partner)]
        #[case::disconnected(disconnected)]
        #[case::dropped_subscriptions(dropped_subscriptions)]
        #[case::shield_active(shield_active)]
        fn every_shown_code_is_catalogued(#[case] bundle: fn() -> Arc<TwitchIntegrationBundle>) {
            use crate::vocabulary::messages::TWITCH_MESSAGES;
            use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

            let bundle = bundle();

            let emitted = emitted_codes(&serde_json::json!((
                bundle.actions(),
                bundle.sections(),
                bundle.name_badges()
            )));

            assert_eq!(
                (
                    emitted.is_empty(),
                    uncatalogued(&emitted, &[TWITCH_MESSAGES, forge_types::COMMON_MESSAGES])
                ),
                (false, Vec::<String>::new())
            );
        }
    }
}
