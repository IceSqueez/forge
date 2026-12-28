use crate::api::poller::KickViewerSource;
use crate::vocabulary::labels;
use forge_types::{IntegrationId, MessageRef, RecoverRwLock, UserText, VerbatimText};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use forge_events::ConnectionState;
use forge_net::{RateLimiter, TaskOwner, TaskShutdown};
use forge_platform_core::{
    BannerLevel, BuiltinContent, BuiltinHealth, BuiltinStatus, CapabilityFlags, ChatPlatform,
    DetailSection, HeaderAction, HealthDelta, HealthMetric, HealthMetricId, HealthStream,
    HealthText, HealthValue, HeroBadge, HeroBadgeTone, ViewerReport,
};
use forge_registry::{RegistryError, TriggerRegistry};
use tokio::sync::{broadcast, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::api::poller::{CHANNEL_POLL_INTERVAL, PollerAuth, REDEMPTION_POLL_INTERVAL};
use crate::auth::credentials_manager::KickCredentialsManager;
use crate::platform::KickPlatform;
use crate::triggers::ban::BanDescriptor;
use crate::triggers::chat::ChatDescriptor;
use crate::triggers::chat_command::ChatCommandDescriptor;
use crate::triggers::host::HostDescriptor;
use crate::triggers::livestream_metadata::LivestreamMetadataDescriptor;
use crate::triggers::livestream_status::LivestreamStatusDescriptor;
use crate::triggers::message_deleted::MessageDeletedDescriptor;
use crate::triggers::reward_redeemed::RewardRedeemedDescriptor;
use crate::triggers::sub::SubDescriptor;
use crate::triggers::sub_gift::SubGiftDescriptor;
use crate::vocabulary::messages;
use crate::vocabulary::messages::KICK_COMMUNITY_NOTE;

const BRIDGE_DRAIN_GRACE: Duration = Duration::from_millis(5);
const LIVE_CHAT_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_LIVE_CHAT);
const EVENTS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_EVENTS);
const API_CALLS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_API_CALLS);

pub fn register_kick_triggers(registry: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut registry = registry.owned_by(crate::KICK_INTEGRATION.id);
    registry.register(Box::new(ChatDescriptor))?;
    registry.register(Box::new(ChatCommandDescriptor))?;
    registry.register(Box::new(SubDescriptor))?;
    registry.register(Box::new(SubGiftDescriptor))?;
    registry.register(Box::new(BanDescriptor))?;
    registry.register(Box::new(MessageDeletedDescriptor))?;
    registry.register(Box::new(HostDescriptor))?;
    registry.register(Box::new(LivestreamStatusDescriptor))?;
    registry.register(Box::new(LivestreamMetadataDescriptor))?;
    registry.register(Box::new(RewardRedeemedDescriptor))?;
    Ok(())
}

pub struct KickIntegrationBundle {
    id: IntegrationId,
    slug: String,
    user_id: u64,
    token_expires_at: RwLock<Option<SystemTime>>,
    health_tx: broadcast::Sender<HealthDelta>,
    platform: Arc<KickPlatform>,
    credentials_manager: Arc<KickCredentialsManager>,
    rate_limiter: Arc<dyn RateLimiter>,
    viewer_report_rx: watch::Receiver<ViewerReport>,
    poller_auth_rx: watch::Receiver<PollerAuth>,
    state_rx: watch::Receiver<ConnectionState>,
    tasks: TaskOwner,
}

impl KickIntegrationBundle {
    pub fn new(
        slug: String,
        user_id: u64,
        platform: Arc<KickPlatform>,
        credentials_manager: Arc<KickCredentialsManager>,
        rate_limiter: Arc<dyn RateLimiter>,
        viewers: &KickViewerSource,
    ) -> Arc<Self> {
        let (health_tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
        let state_rx = platform.state_receiver();
        let bundle = Arc::new(Self {
            id: crate::KICK_INTEGRATION.id,
            slug,
            user_id,
            token_expires_at: RwLock::new(None),
            health_tx,
            platform,
            credentials_manager,
            rate_limiter,
            viewer_report_rx: viewers.subscribe(),
            poller_auth_rx: viewers.subscribe_auth(),
            state_rx,
            tasks: TaskOwner::new(),
        });
        Self::spawn_health_bridge(&bundle);
        Self::spawn_viewer_health_bridge(&bundle);
        Self::spawn_events_health_bridge(&bundle);
        Self::spawn_identity_refresh(&bundle);
        Self::spawn_token_expiry_bridge(&bundle);
        bundle
    }

    fn current_state(&self) -> ConnectionState {
        self.platform.connection_state()
    }

    fn ws_health_value(&self) -> HealthValue {
        let state = self.current_state();
        HealthValue::Status {
            label: HealthText::Connection(state),
            active: state.is_connected(),
            detail: Some(HealthText::Text(
                VerbatimText::new(self.slug.as_str()).into(),
            )),
        }
    }

    fn api_calls_health_value(&self) -> HealthValue {
        let usage = self.rate_limiter.usage();
        match (usage.used, usage.capacity) {
            (Some(used), Some(capacity)) => HealthValue::Ratio {
                used: u64::from(used),
                total: u64::from(capacity),
                reset_hint: usage
                    .resets_in
                    .map(|d| message_text(messages::health_resets_in(d.as_secs()))),
            },
            _ => HealthValue::Text {
                primary: message_text(messages::health_no_usage()),
                secondary: None,
            },
        }
    }

    fn spawn_health_bridge(bundle: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("kick health bridge not started: no tokio runtime");
            return;
        };
        let tasks = bundle.tasks.clone();
        let bundle = Arc::clone(bundle);
        let mut state_rx = bundle.state_rx.clone();
        tasks.spawn_until_stopped_on(&handle, async move {
            let mut previous = *state_rx.borrow();
            loop {
                if state_rx.changed().await.is_err() {
                    break;
                }
                let current = *state_rx.borrow();

                let ws_delta = HealthDelta {
                    metric: LIVE_CHAT_METRIC,
                    new_value: bundle.ws_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(ws_delta);

                let api_calls_delta = HealthDelta {
                    metric: API_CALLS_METRIC,
                    new_value: bundle.api_calls_health_value(),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(api_calls_delta);

                if current.is_connected() && !previous.is_connected() {
                    Self::spawn_identity_refresh(&bundle);
                }
                previous = current;
            }
        });
    }

    fn spawn_viewer_health_bridge(bundle: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("kick health bridge not started: no tokio runtime");
            return;
        };
        let tasks = bundle.tasks.clone();
        let bundle = Arc::clone(bundle);
        let mut reports_rx = bundle.viewer_report_rx.clone();
        tasks.spawn_until_stopped_on(&handle, async move {
            loop {
                if reports_rx.changed().await.is_err() {
                    break;
                }
                let viewers_delta = HealthDelta {
                    metric: HealthMetricId::VIEWERS,
                    new_value: viewers_health_value(*reports_rx.borrow()),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(viewers_delta);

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

    fn spawn_events_health_bridge(bundle: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("kick health bridge not started: no tokio runtime");
            return;
        };
        let tasks = bundle.tasks.clone();
        let bundle = Arc::clone(bundle);
        let mut auth_rx = bundle.poller_auth_rx.clone();
        tasks.spawn_until_stopped_on(&handle, async move {
            loop {
                if auth_rx.changed().await.is_err() {
                    break;
                }
                let events_delta = HealthDelta {
                    metric: EVENTS_METRIC,
                    new_value: events_health_value(*auth_rx.borrow()),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(events_delta);
                bundle
                    .credentials_manager
                    .credential_state()
                    .status_signal()
                    .bump();
            }
        });
    }

    fn spawn_token_expiry_bridge(bundle: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("kick health bridge not started: no tokio runtime");
            return;
        };
        let tasks = bundle.tasks.clone();
        let bundle = Arc::clone(bundle);
        let mut expiry_rx = bundle.credentials_manager.subscribe_expiry();
        tasks.spawn_until_stopped_on(&handle, async move {
            loop {
                if expiry_rx.changed().await.is_err() {
                    break;
                }
                let expiry = *expiry_rx.borrow_and_update();
                {
                    let mut guard = bundle.token_expires_at.write_recover();
                    *guard = expiry;
                }
            }
        });
    }

    fn spawn_identity_refresh(bundle: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("kick health bridge not started: no tokio runtime");
            return;
        };
        let tasks = bundle.tasks.clone();
        let bundle = Arc::clone(bundle);
        tasks.spawn_until_stopped_on(&handle, async move {
            bundle.refresh_identity().await;
        });
    }

    pub(crate) async fn refresh_identity(&self) {
        let Ok(Some(stored)) = self.credentials_manager.load().await else {
            return;
        };
        let mut guard = self.token_expires_at.write_recover();
        if guard.is_none() {
            *guard = Some(SystemTime::from(stored.expires_at));
        }
    }

    pub async fn shutdown(&self) {
        self.tasks.request_stop();
        if let Err(error) = self.platform.disconnect().await {
            tracing::warn!(%error, "kick chat disconnect failed at shutdown");
        }
        if let TaskShutdown::Aborted { tasks } = self.tasks.shutdown(BRIDGE_DRAIN_GRACE).await {
            tracing::warn!(tasks, "kick health bridges did not stop in time");
        }
    }

    pub(crate) fn credentials_manager(&self) -> &Arc<KickCredentialsManager> {
        &self.credentials_manager
    }

    pub(crate) fn platform(&self) -> &Arc<KickPlatform> {
        &self.platform
    }
}

fn message_text(message: MessageRef) -> HealthText {
    HealthText::Text(message.into())
}

fn events_health_value(auth: PollerAuth) -> HealthValue {
    match auth {
        PollerAuth::Authorized => HealthValue::Status {
            label: message_text(messages::health_poller_active()),
            active: true,
            detail: Some(message_text(messages::health_poller_intervals(
                CHANNEL_POLL_INTERVAL.as_secs(),
                REDEMPTION_POLL_INTERVAL.as_secs(),
            ))),
        },
        PollerAuth::AuthRequired => HealthValue::Status {
            label: message_text(messages::health_poller_auth_required()),
            active: false,
            detail: Some(message_text(messages::health_poller_sign_in_again())),
        },
    }
}

fn viewers_health_value(report: ViewerReport) -> HealthValue {
    match report {
        ViewerReport::Live { count } => HealthValue::Text {
            primary: HealthText::Count(count),
            secondary: Some(message_text(messages::health_viewers_live())),
        },
        ViewerReport::Absent => HealthValue::Text {
            primary: HealthText::Count(0),
            secondary: None,
        },
    }
}

impl BuiltinStatus for KickIntegrationBundle {
    fn id(&self) -> &IntegrationId {
        &self.id
    }

    fn display_name(&self) -> &str {
        "Kick"
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        self.current_state()
    }

    fn connect_failure(&self) -> Option<MessageRef> {
        self.platform.connect_failure()
    }

    fn uptime(&self) -> Option<Duration> {
        None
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

    fn token_expiry(&self) -> Option<SystemTime> {
        *self.token_expires_at.read_recover()
    }

    fn hero_name(&self) -> Option<String> {
        Some(self.slug.clone())
    }

    fn name_badges(&self) -> Vec<HeroBadge> {
        vec![HeroBadge {
            label: messages::user_id_badge(&self.user_id.to_string()).into(),
            tone: HeroBadgeTone::Neutral,
            is_identifier: true,
        }]
    }

    fn credential_state(&self) -> forge_platform_core::CredentialState {
        match *self.poller_auth_rx.borrow() {
            PollerAuth::AuthRequired => forge_platform_core::CredentialState::ReauthRequired,
            PollerAuth::Authorized => self.credentials_manager.credential_state().current(),
        }
    }

    fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        Some(self.credentials_manager.credential_state().revisions())
    }
}

impl BuiltinHealth for KickIntegrationBundle {
    fn metrics(&self) -> [HealthMetric; 4] {
        [
            HealthMetric {
                id: LIVE_CHAT_METRIC,
                value: self.ws_health_value(),
            },
            HealthMetric {
                id: EVENTS_METRIC,
                value: events_health_value(*self.poller_auth_rx.borrow()),
            },
            HealthMetric {
                id: HealthMetricId::VIEWERS,
                value: viewers_health_value(*self.viewer_report_rx.borrow()),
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

impl BuiltinContent for KickIntegrationBundle {
    fn sections(&self) -> Vec<DetailSection> {
        vec![DetailSection::WarningBanner {
            level: BannerLevel::Warning,
            title: labels::HYBRID_CHAT_TRANSPORT.into(),
            body: KICK_COMMUNITY_NOTE.into(),
        }]
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

#[cfg(test)]
mod tests {
    use forge_registry::KindPlatformContract;
    use forge_types::PlatformId;

    use super::*;

    mod triggers {
        use super::*;

        #[test]
        fn registers_exactly_stored_kinds() {
            let mut reg = TriggerRegistry::new();
            register_kick_triggers(&mut reg).unwrap();
            let registered: std::collections::BTreeSet<&str> =
                reg.all().map(|descriptor| descriptor.id()).collect();

            assert_eq!(
                registered,
                std::collections::BTreeSet::from([
                    "kick.chat.message.sent",
                    "kick.chat.command",
                    "kick.channel.subscribed",
                    "kick.channel.subscription.gifts",
                    "kick.moderation.banned",
                    "kick.chat.message.deleted",
                    "kick.channel.hosted",
                    "kick.livestream.status.updated",
                    "kick.livestream.metadata.updated",
                    "kick.channel.reward.redemption.updated",
                ])
            );
        }

        #[test]
        fn are_platform_specific_to_kick() {
            let mut reg = TriggerRegistry::new();
            register_kick_triggers(&mut reg).unwrap();
            for descriptor in reg.all() {
                assert_eq!(
                    descriptor.platform_contract(),
                    KindPlatformContract::PlatformSpecific(PlatformId::Kick),
                    "descriptor '{}' must be platform-specific Kick",
                    descriptor.id()
                );
            }
        }
    }

    mod support {
        use forge_storage::test_support::MemoryCredentials;
        use std::time::Duration as StdDuration;

        use forge_platform_core::QuickActions;

        use super::super::*;
        use crate::KickPollerHandle;
        use crate::platform::KickPlatform;

        pub(super) const BRIDGE_BOUND: StdDuration = StdDuration::from_secs(30);

        pub(super) fn empty_manager() -> Arc<KickCredentialsManager> {
            Arc::new(crate::test_support::offline_manager(Arc::new(
                MemoryCredentials::default(),
            )))
        }

        pub(super) fn offline_platform(manager: Arc<KickCredentialsManager>) -> Arc<KickPlatform> {
            Arc::new(KickPlatform::new(
                &crate::test_support::unreachable_endpoints(),
                manager,
                Arc::new(crate::api::chat_messages::KickSendChat::new(
                    crate::test_support::unreachable_api(),
                )),
                crate::test_support::unreachable_channel_info(),
                crate::test_support::offline_realtime(),
                crate::test_support::MemoryBanLedger::shared(),
                crate::pusher::chat::PusherTiming::default(),
            ))
        }

        pub(super) fn bundle_on(
            platform: Arc<KickPlatform>,
            manager: Arc<KickCredentialsManager>,
            (viewers, poller): (KickViewerSource, KickPollerHandle),
        ) -> (Arc<KickIntegrationBundle>, KickPollerHandle) {
            let bundle = KickIntegrationBundle::new(
                "test_channel".to_owned(),
                777,
                platform,
                manager,
                crate::test_support::granting_limiter(),
                &viewers,
            );
            (bundle, poller)
        }

        pub(super) fn bundle_polled_by(
            poller: (KickViewerSource, KickPollerHandle),
        ) -> (Arc<KickIntegrationBundle>, KickPollerHandle) {
            let manager = empty_manager();
            bundle_on(offline_platform(manager.clone()), manager, poller)
        }

        pub(super) fn disconnected_bundle() -> Arc<KickIntegrationBundle> {
            bundle_polled_by(crate::test_support::idle_poller()).0
        }

        pub(super) async fn connected_bundle() -> (
            Arc<KickIntegrationBundle>,
            Arc<KickPlatform>,
            wiremock::MockServer,
        ) {
            let (platform, server) = crate::platform::tests::platform_on_chat(
                "{}".to_owned(),
                crate::test_support::MemoryBanLedger::shared(),
            )
            .await;
            let platform = Arc::new(platform);
            let mut state = platform.state_receiver();
            platform.connect().await.unwrap();
            tokio::time::timeout(BRIDGE_BOUND, state.wait_for(ConnectionState::is_connected))
                .await
                .expect("the chat session must report connected")
                .unwrap();
            let (bundle, _poller) = bundle_on(
                Arc::clone(&platform),
                empty_manager(),
                crate::test_support::idle_poller(),
            );
            (bundle, platform, server)
        }

        pub(super) fn labels_with_enabled(
            bundle: &KickIntegrationBundle,
            enabled: bool,
        ) -> Vec<String> {
            bundle
                .actions()
                .into_iter()
                .filter(|a| a.enabled == enabled)
                .map(|a| a.label.code_or_text())
                .collect()
        }
    }

    mod health {
        use super::super::*;
        use super::support::{BRIDGE_BOUND, bundle_polled_by, disconnected_bundle};
        use crate::KickPollerHandle;
        use crate::test_support::{
            api_at, poller_over, token_granted, token_rejected, unreachable_api,
        };
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        async fn live_channel_with_viewers(count: u64) -> MockServer {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/channels"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK.as_u16()).set_body_json(
                        serde_json::json!({
                            "data": [{
                                "broadcaster_user_id": 1,
                                "stream_title": "T",
                                "category": { "id": 1, "name": "C" },
                                "stream": { "is_live": true, "viewer_count": count }
                            }]
                        }),
                    ),
                )
                .mount(&server)
                .await;
            server
        }

        fn bundle_losing_poller_auth() -> (Arc<KickIntegrationBundle>, KickPollerHandle) {
            bundle_polled_by(poller_over(unreachable_api(), token_rejected()))
        }

        #[tokio::test]
        async fn live_chat_shows_disconnected_with_slug_when_offline() {
            let bundle = disconnected_bundle();
            let metrics = bundle.metrics();
            let ws = metrics.iter().find(|m| m.id == LIVE_CHAT_METRIC).unwrap();
            assert_eq!(
                ws.value,
                HealthValue::Status {
                    label: HealthText::Connection(ConnectionState::Disconnected),
                    active: false,
                    detail: Some(HealthText::Text(VerbatimText::new("test_channel").into())),
                }
            );
        }

        #[tokio::test]
        async fn metric_ids_are_unique() {
            let metrics = disconnected_bundle().metrics();
            let ids: std::collections::HashSet<_> =
                metrics.iter().map(|metric| &metric.id).collect();

            assert_eq!(ids.len(), metrics.len());
        }

        #[tokio::test]
        async fn metric_labels_are_catalogued() {
            for metric in disconnected_bundle().metrics() {
                let id = metric.id;
                assert!(
                    id == HealthMetricId::VIEWERS
                        || crate::vocabulary::messages::KICK_MESSAGES
                            .codes
                            .contains(id.label().code()),
                    "{id} is not catalogued"
                );
            }
        }

        #[tokio::test]
        async fn viewer_report_updates_viewers_metric() {
            let server = live_channel_with_viewers(5).await;
            let (bundle, _poller) =
                bundle_polled_by(poller_over(api_at(&server.uri()), token_granted()));
            let mut health = bundle.stream();

            let delta = tokio::time::timeout(BRIDGE_BOUND, health.next())
                .await
                .expect("the viewer bridge must publish a health delta")
                .expect("the health stream must stay open");

            assert_eq!(
                (delta.metric, delta.new_value),
                (
                    HealthMetricId::VIEWERS,
                    HealthValue::Text {
                        primary: HealthText::Count(5),
                        secondary: Some(message_text(messages::health_viewers_live())),
                    }
                )
            );
        }

        #[tokio::test]
        async fn poller_auth_loss_reports_reauth() {
            let (bundle, _poller) = bundle_losing_poller_auth();
            let mut health = bundle.stream();

            tokio::time::timeout(BRIDGE_BOUND, health.next())
                .await
                .expect("the events bridge must publish a health delta");

            assert_eq!(
                bundle.credential_state(),
                forge_platform_core::CredentialState::ReauthRequired
            );
        }

        #[tokio::test]
        async fn poller_auth_loss_moves_status_revision() {
            let (bundle, _poller) = bundle_losing_poller_auth();
            let mut revisions = bundle
                .status_revisions()
                .expect("kick declares a status signal");

            assert!(
                tokio::time::timeout(BRIDGE_BOUND, revisions.changed())
                    .await
                    .is_ok()
            );
        }

        #[tokio::test]
        async fn poller_auth_loss_updates_events_metric() {
            let (bundle, _poller) = bundle_losing_poller_auth();
            let mut health = bundle.stream();

            let delta = tokio::time::timeout(BRIDGE_BOUND, health.next())
                .await
                .expect("the events bridge must publish a health delta")
                .expect("the health stream must stay open");
            let metrics = bundle.metrics();
            let slot = metrics.iter().find(|m| m.id == EVENTS_METRIC).unwrap();
            assert_eq!(
                (delta.metric, &delta.new_value),
                (EVENTS_METRIC, &slot.value)
            );
            assert!(
                matches!(
                    &slot.value,
                    HealthValue::Status { label: shown, active: false, .. }
                        if *shown == message_text(messages::health_poller_auth_required())
                ),
                "{:?}",
                slot.value
            );
        }
    }

    mod quick_actions {
        use std::collections::{BTreeMap, BTreeSet};

        use forge_platform_core::{
            PlatformError, QuickAction, QuickActionFieldKind, QuickActionFieldValue, QuickActions,
        };
        use forge_registry::SubActionRegistry;
        use futures::future::BoxFuture;

        use super::super::*;
        use super::support::{connected_bundle, disconnected_bundle, labels_with_enabled};
        use crate::api::categories::KickCategories;
        use crate::api::channel::KickChannel;
        use crate::api::chat_messages::KickSendChat;
        use crate::api::moderation::KickModeration;
        use crate::api::rewards::KickRewards;
        use crate::sub_actions::{KickSubActionDeps, register_kick_sub_actions};
        use crate::test_support::granting_limiter;

        fn runner_registry() -> SubActionRegistry {
            let limiter: Arc<dyn RateLimiter> = granting_limiter();
            let mut registry = SubActionRegistry::new();
            register_kick_sub_actions(
                &mut registry,
                KickSubActionDeps {
                    client: Arc::new(KickSendChat::new(crate::test_support::api_limited_by(
                        "http://127.0.0.1:0",
                        Arc::clone(&limiter),
                    ))),
                    token_source: Arc::new(|| {
                        Box::pin(async { Ok("tok".to_owned()) })
                            as BoxFuture<'static, Result<String, PlatformError>>
                    }),
                    broadcaster_id_source: Arc::new(|| {
                        Box::pin(async { Ok(1_u64) })
                            as BoxFuture<'static, Result<u64, PlatformError>>
                    }),
                    moderation: Arc::new(KickModeration::new(
                        crate::test_support::api_limited_by(
                            "http://127.0.0.1:0",
                            Arc::clone(&limiter),
                        ),
                        crate::test_support::MemoryBanLedger::shared(),
                    )),
                    channel: Arc::new(KickChannel::new(crate::test_support::api_limited_by(
                        "http://127.0.0.1:0",
                        Arc::clone(&limiter),
                    ))),
                    rewards: Arc::new(KickRewards::new(crate::test_support::api_limited_by(
                        "http://127.0.0.1:0",
                        Arc::clone(&limiter),
                    ))),
                    categories: Arc::new(KickCategories::new(crate::test_support::api_limited_by(
                        "http://127.0.0.1:0",
                        limiter,
                    ))),
                },
            )
            .unwrap();
            registry
        }

        #[tokio::test]
        async fn are_disabled_while_disconnected() {
            let bundle = disconnected_bundle();
            assert_eq!(labels_with_enabled(&bundle, true), Vec::<String>::new());
        }

        #[tokio::test]
        async fn are_enabled_once_chat_connects() {
            let (bundle, _platform, _server) = connected_bundle().await;
            assert_eq!(labels_with_enabled(&bundle, false), Vec::<String>::new());
        }

        #[tokio::test]
        async fn disable_again_after_chat_disconnects() {
            let (bundle, platform, _server) = connected_bundle().await;
            platform.disconnect().await.unwrap();
            assert_eq!(labels_with_enabled(&bundle, true), Vec::<String>::new());
        }

        #[tokio::test]
        async fn target_registered_runner() {
            let registry = runner_registry();

            for action in disconnected_bundle().actions() {
                let kind_id = &action.subaction_template.kind_id;
                assert!(
                    registry.get(kind_id).is_some(),
                    "quick action '{}' targets unknown runner '{kind_id}'",
                    action.label.code_or_text()
                );
            }
        }

        #[tokio::test]
        async fn set_only_keys_their_runner_reads() {
            let registry = runner_registry();

            for action in disconnected_bundle().actions() {
                let kind_id = &action.subaction_template.kind_id;
                let Some(runner) = registry.get(kind_id) else {
                    continue;
                };
                let accepted: BTreeSet<String> = runner.default_config().into_keys().collect();

                let used = action
                    .subaction_template
                    .config
                    .keys()
                    .cloned()
                    .chain(action.fields.iter().map(|f| f.key.clone()));
                for key in used {
                    assert!(
                        accepted.contains(&key),
                        "quick action '{}' sets '{key}', which runner '{kind_id}' does not read",
                        action.label.code_or_text(),
                    );
                }
            }
        }

        #[tokio::test]
        async fn free_text_fields_open_blank() {
            for action in disconnected_bundle().actions() {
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
                    assert!(
                        !prefilled_default && !prefilled_config,
                        "quick action {:?}: free-text field {:?} is prefilled (default {:?}, config {:?})",
                        action.label,
                        field.key,
                        field.default,
                        action.subaction_template.config.get(&field.key)
                    );
                }
            }
        }

        fn sample_value(key: &str) -> &'static str {
            match key {
                "user_id" => "777",
                "cost" => "500",
                "category_id" => "15",
                "tags" => "chill, speedrun",
                "redemption_ids" => "rd-1, rd-2",
                _ => "supplied",
            }
        }

        fn filled_values(action: &QuickAction) -> BTreeMap<String, QuickActionFieldValue> {
            action
                .fields
                .iter()
                .filter(|field| field.default.is_none())
                .map(|field| {
                    (
                        field.key.clone(),
                        QuickActionFieldValue::Text(sample_value(&field.key).to_owned()),
                    )
                })
                .collect()
        }

        #[tokio::test]
        async fn merged_template_passes_runner_validation() {
            let registry = runner_registry();

            for action in disconnected_bundle().actions() {
                let step = action.merge_config(&filled_values(&action));
                let verdict = registry
                    .get(&step.kind_id)
                    .unwrap()
                    .validate_config(&step.config);

                assert!(
                    verdict.is_ok(),
                    "quick action '{}' merges a config its runner rejects: {verdict:?}",
                    action.label.code_or_text()
                );
            }
        }

        #[tokio::test]
        async fn destructive_flag_marks_irreversible_effects() {
            let destructive: BTreeSet<String> = disconnected_bundle()
                .actions()
                .into_iter()
                .filter(|a| a.destructive)
                .map(|a| a.label.code_or_text())
                .collect();

            assert_eq!(
                destructive,
                BTreeSet::from([
                    labels::BAN_USER.to_string(),
                    labels::DELETE_MESSAGE.to_string(),
                    labels::DELETE_REWARD.to_string(),
                ])
            );
        }
    }

    mod content {
        use super::super::*;
        use super::support::disconnected_bundle;

        #[tokio::test]
        async fn shows_disclaimer_banner() {
            let bundle = disconnected_bundle();
            assert!(
                bundle
                    .sections()
                    .iter()
                    .any(|s| matches!(s, DetailSection::WarningBanner { .. }))
            );
        }

        #[tokio::test]
        async fn emits_only_catalogued_codes() {
            use crate::vocabulary::messages::KICK_MESSAGES;
            use forge_platform_core::QuickActions;
            use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

            let bundle = disconnected_bundle();
            let emitted = emitted_codes(&serde_json::json!((bundle.actions(), bundle.sections())));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[KICK_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }

    mod control {
        use forge_platform_core::{BuiltinControl, ControlFailure, CredentialState};
        use reqwest::StatusCode;
        use rstest::rstest;
        use serde_json::json;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        use super::super::*;
        use super::support::{BRIDGE_BOUND, bundle_on, disconnected_bundle, offline_platform};
        use crate::auth::KickAuthBundle;

        #[derive(Clone, Copy)]
        enum Command {
            Reconnect,
            RefreshToken,
            Disconnect,
        }

        #[rstest]
        #[case::reconnect(Command::Reconnect)]
        #[case::refresh_token(Command::RefreshToken)]
        #[case::disconnect(Command::Disconnect)]
        #[tokio::test]
        async fn reports_not_connected_without_credentials(#[case] command: Command) {
            let control: Arc<dyn BuiltinControl> = disconnected_bundle();

            let outcome = match command {
                Command::Reconnect => control.reconnect().await,
                Command::RefreshToken => control.refresh_token().await,
                Command::Disconnect => control.disconnect().await,
            };

            assert_eq!(outcome, Err(ControlFailure::NotConnected));
        }

        #[tokio::test]
        async fn refused_refresh_reports_unauthorized_with_reauth_status() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/token"))
                .respond_with(
                    ResponseTemplate::new(StatusCode::BAD_REQUEST.as_u16())
                        .set_body_json(json!({ "error": "invalid_grant" })),
                )
                .mount(&server)
                .await;
            let manager = Arc::new(KickCredentialsManager::new(
                Arc::new(forge_storage::test_support::MemoryCredentials::default()),
                crate::test_support::oauth_client_at(&server.uri()),
                crate::test_support::unreachable_api(),
            ));
            manager
                .save_from_bundle(KickAuthBundle {
                    access_token: forge_types::OAuthToken::new("kick_access_existing"),
                    refresh_token: forge_types::OAuthToken::new("kick_refresh_existing"),
                    user_id: 42,
                    username: "streamer".to_owned(),
                    client_id: "test_cid".to_owned(),
                    expires_at: time::OffsetDateTime::now_utc() + time::Duration::seconds(60),
                })
                .await
                .unwrap();
            let (bundle, _poller) = bundle_on(
                offline_platform(Arc::clone(&manager)),
                manager,
                crate::test_support::idle_poller(),
            );
            let mut revisions = bundle.status_revisions().unwrap();

            let outcome = bundle.refresh_token().await;

            let moved = tokio::time::timeout(BRIDGE_BOUND, revisions.changed())
                .await
                .is_ok();
            assert_eq!(
                (outcome, bundle.credential_state(), moved),
                (
                    Err(ControlFailure::Unauthorized),
                    CredentialState::ReauthRequired,
                    true
                )
            );
        }
    }

    mod lifecycle {
        use super::super::*;
        use super::support::bundle_polled_by;

        #[tokio::test]
        async fn double_shutdown_releases_every_bridge() {
            let (bundle, _poller) = bundle_polled_by(crate::test_support::idle_poller());

            bundle.shutdown().await;
            bundle.shutdown().await;

            forge_test_support::settle_until("every bridge released the bundle", || {
                Arc::strong_count(&bundle) == 1
            })
            .await;
            assert!(!bundle.current_state().is_connected());
        }
    }
}
