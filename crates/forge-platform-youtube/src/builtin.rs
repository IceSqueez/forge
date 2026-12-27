use forge_types::{IntegrationId, MessageRef, RecoverRwLock, UserText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, Weak};
use std::time::{Duration, SystemTime};

use forge_events::ConnectionState;
use forge_platform_core::{
    BuiltinContent, BuiltinControl, BuiltinCurrentValues, BuiltinHealth, BuiltinStatus,
    CapabilityFlags, ChatPlatform, DetailSection, HeaderAction, HealthDelta, HealthMetric,
    HealthMetricId, HealthStream, HealthText, HealthValue, HeroBadge, HeroBadgeTone,
    LiveViewerSource, ViewerReport,
};
use forge_platform_core::{PlatformError, TokenSource};
use tokio::sync::{broadcast, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::sync::CancellationToken;

use crate::account::credentials_manager::YouTubeCredentialsManager;
use crate::api::quota_state::SharedQuota;
use crate::broadcast::follow_lookup::YouTubeFollowLookup;
use crate::broadcast::viewer_source::YouTubeViewerSource;
use crate::chat::chat_platform::YouTubePlatform;
use crate::chat::transport_mode::ChatTransportMode;
use crate::vocabulary::messages;

const LIVE_CHAT_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_LIVE_CHAT);
const EVENTS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_EVENTS);
const API_CALLS_METRIC: HealthMetricId = HealthMetricId::new(messages::HEALTH_API_CALLS);

pub struct YouTubeIntegrationBundle {
    id: IntegrationId,
    hero_name: RwLock<Option<String>>,
    quota_wake_scheduled: AtomicBool,
    this: Weak<Self>,
    token_expires_at: RwLock<Option<SystemTime>>,
    health_tx: broadcast::Sender<HealthDelta>,
    platform: Arc<YouTubePlatform>,
    credentials_manager: Arc<YouTubeCredentialsManager>,
    quota: SharedQuota,
    follow_lookup: YouTubeFollowLookup,
    viewer_report_rx: watch::Receiver<ViewerReport>,
    state_rx: watch::Receiver<ConnectionState>,
    transport_mode_rx: watch::Receiver<ChatTransportMode>,
    retired: CancellationToken,
}

impl YouTubeIntegrationBundle {
    pub fn new(
        platform: Arc<YouTubePlatform>,
        credentials_manager: Arc<YouTubeCredentialsManager>,
    ) -> Arc<Self> {
        let (health_tx, _) = broadcast::channel(forge_platform_core::HEALTH_CHANNEL_CAPACITY);
        let viewer_report_rx = platform.viewer_report_receiver();
        let state_rx = platform.state_receiver();
        let transport_mode_rx = platform.transport_mode_receiver();

        let token_source = Self::token_source(&credentials_manager);
        let quota = platform.api().quota().clone();
        let follow_lookup = YouTubeFollowLookup::new(
            platform.api().clone(),
            token_source.clone(),
            platform.channel_handle().clone(),
        );
        let retired = CancellationToken::new();

        Arc::new_cyclic(|this| Self {
            id: crate::YOUTUBE_INTEGRATION.id,
            hero_name: RwLock::new(None),
            quota_wake_scheduled: AtomicBool::new(false),
            this: this.clone(),
            token_expires_at: RwLock::new(None),
            health_tx,
            platform,
            credentials_manager,
            quota,
            follow_lookup,
            viewer_report_rx,
            state_rx,
            transport_mode_rx,
            retired,
        })
    }

    fn token_source(manager: &Arc<YouTubeCredentialsManager>) -> TokenSource {
        let manager = Arc::clone(manager);
        Arc::new(move || {
            let manager = Arc::clone(&manager);
            Box::pin(async move { manager.get_valid_access_token().await })
        })
    }

    pub(crate) fn start_background_tasks(bundle: &Arc<Self>) {
        Self::spawn_health_bridge(bundle);
        Self::spawn_viewer_health_bridge(bundle);
        Self::spawn_transport_health_bridge(bundle);
        Self::spawn_quota_health_bridge(bundle);
        Self::spawn_quota_exhaustion_bridge(bundle);
        Self::spawn_identity_refresh(bundle);
        Self::spawn_token_expiry_bridge(bundle);
    }

    pub fn viewer_source(&self) -> Box<dyn LiveViewerSource> {
        Box::new(YouTubeViewerSource::new(self.viewer_report_rx.clone()))
    }

    pub async fn shutdown(&self) {
        self.retired.cancel();
        if let Err(error) = self.platform.disconnect().await {
            tracing::warn!(%error, "youtube chat disconnect failed at shutdown");
        }
    }

    fn current_state(&self) -> ConnectionState {
        self.platform.connection_state()
    }

    fn spawn_health_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut state_rx = bundle.state_rx.clone();
        tokio::spawn(async move {
            let mut previous = *state_rx.borrow();
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = state_rx.changed() => if changed.is_err() { break },
                }
                let current = *state_rx.borrow();

                let chat_delta = HealthDelta {
                    metric: LIVE_CHAT_METRIC,
                    new_value: chat_poller_health_value(
                        current,
                        *bundle.transport_mode_rx.borrow(),
                    ),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(chat_delta);

                let events_delta = HealthDelta {
                    metric: EVENTS_METRIC,
                    new_value: events_health_value(current),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(events_delta);

                if current.is_connected() && !previous.is_connected() {
                    Self::spawn_identity_refresh(&bundle);
                }
                previous = current;
            }
        });
    }

    fn spawn_transport_health_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut mode_rx = bundle.transport_mode_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = mode_rx.changed() => if changed.is_err() { break },
                }
                let delta = HealthDelta {
                    metric: LIVE_CHAT_METRIC,
                    new_value: chat_poller_health_value(
                        bundle.current_state(),
                        *mode_rx.borrow_and_update(),
                    ),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(delta);
            }
        });
    }

    fn spawn_quota_health_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut spent_rx = bundle.quota.subscribe_changes();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = spent_rx.changed() => if changed.is_err() { break },
                }
                let delta = HealthDelta {
                    metric: API_CALLS_METRIC,
                    new_value: bundle.quota_metric().value,
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(delta);
            }
        });
    }

    fn spawn_quota_exhaustion_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let exhaustion = bundle.quota.exhaustion().clone();
        let status_changes = bundle
            .credentials_manager
            .credential_state()
            .status_signal();
        let mut exhausted_rx = exhaustion.subscribe();
        tokio::spawn(async move {
            loop {
                let latched = exhausted_rx.borrow().is_some();
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = exhausted_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        status_changes.bump();
                    }
                    () = exhaustion.release_at_reset(), if latched => {}
                }
            }
        });
    }

    fn spawn_viewer_health_bridge(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        let mut reports_rx = bundle.viewer_report_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = bundle.retired.cancelled() => break,
                    changed = reports_rx.changed() => if changed.is_err() { break },
                }
                let delta = HealthDelta {
                    metric: HealthMetricId::VIEWERS,
                    new_value: viewers_health_value(*reports_rx.borrow()),
                };
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "having no subscribers is a normal state"
                )]
                let _ = bundle.health_tx.send(delta);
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
                *bundle.token_expires_at.write_recover() = expiry;
            }
        });
    }

    fn spawn_identity_refresh(bundle: &Arc<Self>) {
        let bundle = Arc::clone(bundle);
        tokio::spawn(async move {
            bundle.refresh_identity().await;
        });
    }

    pub(crate) async fn refresh_identity(&self) {
        let Ok(Some(stored)) = self.credentials_manager.load().await else {
            return;
        };
        self.token_expires_at
            .write_recover()
            .get_or_insert_with(|| SystemTime::from(stored.expires_at));
        let stored = if stored.identity_pending() {
            match self.credentials_manager.resolve_identity().await {
                Ok(resolved) => resolved,
                Err(PlatformError::QuotaExhausted) => {
                    self.schedule_wake_at_quota_reset();
                    return;
                }
                Err(error) => {
                    tracing::warn!(%error, "youtube channel identity lookup failed");
                    return;
                }
            }
        } else {
            stored
        };
        if self.platform.channel_handle().is_pending() {
            self.platform.channel_handle().adopt(&stored.channel_id);
        }
        let stored = if stored.channel_handle.is_some() {
            stored
        } else {
            self.credentials_manager
                .ensure_channel_handle()
                .await
                .unwrap_or(stored)
        };
        *self.hero_name.write_recover() = Some(
            handle_hero_name(stored.channel_handle.as_deref())
                .unwrap_or_else(|| stored.channel_title.clone()),
        );
    }

    fn schedule_wake_at_quota_reset(&self) {
        let Some(bundle) = self.this.upgrade() else {
            return;
        };
        if bundle.quota_wake_scheduled.swap(true, Ordering::AcqRel) {
            return;
        }
        let exhaustion = bundle.quota.exhaustion().clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                () = bundle.retired.cancelled() => return,
                () = exhaustion.release_at_reset() => {}
            }
            bundle.quota_wake_scheduled.store(false, Ordering::Release);
            if let Err(error) = BuiltinControl::reconnect(bundle.as_ref()).await {
                tracing::warn!(?error, "youtube reconnect after quota reset failed");
            }
        });
    }

    pub(crate) async fn settle_pending_identity(&self) {
        if self.platform.channel_handle().is_pending() {
            self.refresh_identity().await;
        }
    }

    pub(crate) fn credentials_manager(&self) -> &Arc<YouTubeCredentialsManager> {
        &self.credentials_manager
    }

    pub(crate) fn platform(&self) -> &Arc<YouTubePlatform> {
        &self.platform
    }

    pub(crate) fn follow_lookup(&self) -> &YouTubeFollowLookup {
        &self.follow_lookup
    }

    fn quota_metric(&self) -> HealthMetric {
        HealthMetric {
            id: API_CALLS_METRIC,
            value: HealthValue::Count {
                value: self.quota.spent_this_session(),
            },
        }
    }
}

fn message_text(message: MessageRef) -> HealthText {
    HealthText::Text(message.into())
}

fn chat_poller_health_value(state: ConnectionState, mode: ChatTransportMode) -> HealthValue {
    let transport = match mode {
        ChatTransportMode::Streaming => messages::health_chat_transport_streaming(),
        ChatTransportMode::Polling => messages::health_chat_transport_polling(),
    };
    HealthValue::Status {
        label: HealthText::Connection(state),
        active: state.is_connected(),
        detail: Some(message_text(transport)),
    }
}

fn events_health_value(state: ConnectionState) -> HealthValue {
    HealthValue::Status {
        label: HealthText::Connection(state),
        active: state.is_connected(),
        detail: Some(message_text(messages::health_shared_chat_feed())),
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

fn handle_hero_name(channel_handle: Option<&str>) -> Option<String> {
    channel_handle
        .map(str::trim)
        .filter(|handle| !handle.is_empty())
        .map(|handle| format!("@{}", handle.trim_start_matches('@')))
}

impl BuiltinStatus for YouTubeIntegrationBundle {
    fn id(&self) -> &IntegrationId {
        &self.id
    }

    fn display_name(&self) -> &str {
        "YouTube"
    }

    fn version(&self) -> Option<String> {
        None
    }

    fn connection(&self) -> ConnectionState {
        self.current_state()
    }

    fn uptime(&self) -> Option<Duration> {
        None
    }

    fn endpoint(&self) -> Option<UserText> {
        Some(messages::ENDPOINT_SUMMARY.into())
    }

    fn capability_flags(&self) -> CapabilityFlags {
        if self.quota.exhaustion().exhausted_until().is_some() {
            return CapabilityFlags {
                limited: true,
                label: Some(messages::quota_exhausted().into()),
            };
        }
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

    fn limitation_ends_at(&self) -> Option<SystemTime> {
        self.quota.exhaustion().exhausted_until()
    }

    fn hero_name(&self) -> Option<String> {
        self.hero_name.read_recover().clone()
    }

    fn name_badges(&self) -> Vec<HeroBadge> {
        if self.platform.channel_handle().is_pending() {
            return Vec::new();
        }
        vec![HeroBadge {
            label: messages::channel_id_badge(&self.platform.channel_id()).into(),
            tone: HeroBadgeTone::Neutral,
            is_identifier: true,
        }]
    }

    fn credential_state(&self) -> forge_platform_core::CredentialState {
        self.credentials_manager.credential_state().current()
    }

    fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        Some(self.credentials_manager.credential_state().revisions())
    }
}

impl BuiltinHealth for YouTubeIntegrationBundle {
    fn metrics(&self) -> [HealthMetric; 4] {
        let state = self.current_state();
        [
            HealthMetric {
                id: LIVE_CHAT_METRIC,
                value: chat_poller_health_value(state, *self.transport_mode_rx.borrow()),
            },
            HealthMetric {
                id: EVENTS_METRIC,
                value: events_health_value(state),
            },
            HealthMetric {
                id: HealthMetricId::VIEWERS,
                value: viewers_health_value(*self.viewer_report_rx.borrow()),
            },
            self.quota_metric(),
        ]
    }

    fn stream(&self) -> HealthStream {
        let rx = self.health_tx.subscribe();
        Box::pin(BroadcastStream::new(rx).filter_map(|r| r.ok()))
    }
}

impl BuiltinContent for YouTubeIntegrationBundle {
    fn sections(&self) -> Vec<DetailSection> {
        Vec::new()
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

#[async_trait::async_trait]
impl BuiltinCurrentValues for YouTubeIntegrationBundle {
    async fn read_current(
        &self,
        field_keys: &[String],
    ) -> std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue> {
        crate::broadcast::current_stream_values::read_stream_values(
            self.platform.api(),
            &Self::token_source(&self.credentials_manager),
            &self.platform.active_broadcast_id(),
            field_keys,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use crate::register_youtube_triggers;
    use forge_registry::TriggerRegistry;
    use forge_storage::test_support::MemoryCredentials;
    use forge_types::OAuthToken;
    use std::collections::{BTreeMap, BTreeSet};

    use forge_registry::{FormField, SubActionRegistry};
    use forge_storage::CredentialsRepo;
    use futures::future::BoxFuture;
    use rstest::rstest;
    use time::OffsetDateTime;
    use tokio_stream::StreamExt;

    use super::*;
    use crate::account::credentials::YouTubeCredentials;
    use crate::api::poll_health::PollLinkHealth;
    use crate::api::quota_state::{QUOTA_RESET_WAKE_MARGIN, today_pacific};
    use crate::broadcast::active_broadcast_id::ActiveBroadcastIdHandle;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use crate::broadcast::stream_metadata::YouTubeStreamMetadata;
    use crate::chat::moderation::YouTubeModeration;
    use crate::chat::send_chat::YouTubeSendChat;
    use crate::sub_actions::register_youtube_sub_actions;
    use crate::vocabulary::labels;
    use forge_platform_core::{
        PlatformError, QuickActionChoiceSource, QuickActionFieldKind, QuickActionFieldValue,
        QuickActions,
    };

    fn token_source()
    -> Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync> {
        Arc::new(|| Box::pin(async { Ok("test-token".to_owned()) }))
    }

    fn make_bundle(
        repo: Arc<dyn CredentialsRepo>,
    ) -> (Arc<YouTubeIntegrationBundle>, Arc<YouTubePlatform>) {
        make_bundle_with_quota(repo, SharedQuota::default())
    }

    fn make_bundle_with_quota(
        repo: Arc<dyn CredentialsRepo>,
        quota: SharedQuota,
    ) -> (Arc<YouTubeIntegrationBundle>, Arc<YouTubePlatform>) {
        let manager = Arc::new(YouTubeCredentialsManager::new(
            repo,
            crate::endpoints_test_support::unreachable_oauth_client(),
            crate::endpoints_test_support::unreachable_data_api(),
        ));
        let platform = Arc::new(YouTubePlatform::new(
            crate::endpoints_test_support::data_api_charging("http://127.0.0.1:0", quota),
            Arc::clone(&manager),
            crate::chat::ban_ledger_test_support::MemoryBanLedger::shared(),
            crate::YouTubePlatformConfig {
                channel_id: "UCabc123".to_owned(),
                live_chat_id: LiveChatIdHandle::new(),
                active_broadcast_id: ActiveBroadcastIdHandle::new(),
                avatars: crate::AvatarBook::default(),
                lookup_wake: crate::BroadcastLookupWake::new(),
                timings: crate::ChatPollTimings::DEFAULT,
            },
        ));
        let bundle = YouTubeIntegrationBundle::new(Arc::clone(&platform), manager);
        YouTubeIntegrationBundle::start_background_tasks(&bundle);
        (bundle, platform)
    }

    fn sub_action_registry() -> SubActionRegistry {
        let api = crate::endpoints_test_support::unreachable_data_api();
        let sender = Arc::new(YouTubeSendChat::new(
            api.clone(),
            token_source(),
            LiveChatIdHandle::new(),
        ));
        let moderation = Arc::new(YouTubeModeration::new(
            api.clone(),
            token_source(),
            crate::chat::ban_ledger_test_support::broadcaster_source(),
            LiveChatIdHandle::new(),
            crate::chat::ban_ledger_test_support::MemoryBanLedger::shared(),
        ));
        let metadata = Arc::new(YouTubeStreamMetadata::new(
            api.clone(),
            token_source(),
            ActiveBroadcastIdHandle::new(),
        ));
        let stream_stats = Arc::new(crate::broadcast::stream_stats::YouTubeStreamStats::new(
            api.clone(),
            token_source(),
            ActiveBroadcastIdHandle::new(),
        ));
        let ad_break = Arc::new(crate::broadcast::ad_break::YouTubeAdBreak::new(
            api.clone(),
            token_source(),
            ActiveBroadcastIdHandle::new(),
        ));
        let thumbnail = Arc::new(crate::broadcast::thumbnail::YouTubeThumbnail::new(
            api.clone(),
            token_source(),
            ActiveBroadcastIdHandle::new(),
        ));
        let channel_lookup = Arc::new(crate::broadcast::channel_lookup::YouTubeChannelLookup::new(
            api,
            token_source(),
        ));
        let mut reg = SubActionRegistry::new();
        register_youtube_sub_actions(
            &mut reg,
            sender,
            moderation,
            metadata,
            stream_stats,
            ad_break,
            thumbnail,
            channel_lookup,
        )
        .unwrap();
        reg
    }

    fn form_field_keys(field: &FormField, out: &mut BTreeSet<String>) {
        out.insert(field.key().to_owned());
        if let FormField::Optional { inner, .. } = field {
            form_field_keys(inner, out);
        }
    }

    fn stored_credential_json(
        channel_title: &str,
        channel_handle: Option<&str>,
        expires_at: OffsetDateTime,
    ) -> String {
        serde_json::to_string(&YouTubeCredentials {
            access_token: OAuthToken::new("access"),
            refresh_token: OAuthToken::new("refresh"),
            client_id: "client".to_owned(),
            channel_id: "UCabc123".to_owned(),
            channel_title: channel_title.to_owned(),
            channel_handle: channel_handle.map(str::to_owned),
            expires_at,
        })
        .unwrap()
    }

    fn signed_in_repo() -> Arc<MemoryCredentials> {
        Arc::new(MemoryCredentials::holding(
            crate::account::credentials::YOUTUBE_CREDENTIAL_ID,
            &stored_credential_json(
                "Live",
                None,
                OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
            ),
        ))
    }

    fn filled_values(
        action: &forge_platform_core::QuickAction,
    ) -> BTreeMap<String, QuickActionFieldValue> {
        action
            .fields
            .iter()
            .filter(|field| field.default.is_none())
            .map(|field| {
                let sample = match field.key.as_str() {
                    "options" => "Pizza\nSushi",
                    "channel_id" => "UC1",
                    _ => "supplied",
                };
                (
                    field.key.clone(),
                    QuickActionFieldValue::Text(sample.to_owned()),
                )
            })
            .collect()
    }

    fn static_choices(
        action: &forge_platform_core::QuickAction,
    ) -> Vec<(String, BTreeSet<String>)> {
        action
            .fields
            .iter()
            .filter_map(|field| match &field.kind {
                QuickActionFieldKind::Choice(QuickActionChoiceSource::Static(options)) => Some((
                    field.key.clone(),
                    options.iter().map(|o| o.value.clone()).collect(),
                )),
                _ => None,
            })
            .collect()
    }

    async fn next_api_calls_value(health: &mut HealthStream) -> HealthValue {
        tokio::time::timeout(forge_test_support::HANG_GUARD, async {
            loop {
                let delta = health.next().await.unwrap();
                if delta.metric == API_CALLS_METRIC {
                    return delta.new_value;
                }
            }
        })
        .await
        .unwrap()
    }

    async fn bundle_with_quota_spent(
        spent: u32,
    ) -> (Arc<YouTubeIntegrationBundle>, Arc<YouTubePlatform>) {
        let quota = SharedQuota::default();
        quota.charge(spent, today_pacific()).await.unwrap();
        make_bundle_with_quota(Arc::new(MemoryCredentials::default()), quota)
    }

    async fn next_live_chat_value(health: &mut HealthStream) -> HealthValue {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let delta = health.next().await.unwrap();
                if delta.metric == LIVE_CHAT_METRIC {
                    return delta.new_value;
                }
            }
        })
        .await
        .unwrap()
    }

    const STORED_DEFAULT_CONFIGS: [(&str, &str); 16] = [
        (
            "youtube.chat.create_poll",
            r#"{"options":{"type":"string","value":""},"question":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.chat.delete_message",
            r#"{"message_id":{"type":"string","value":"%message_id%"}}"#,
        ),
        (
            "youtube.chat.send_message",
            r#"{"message":{"type":"string","value":""}}"#,
        ),
        ("youtube.lookup.stream_stats", r#"{}"#),
        (
            "youtube.lookup.viewer",
            r#"{"identifier":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.moderation.add_moderator",
            r#"{"channel_id":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.moderation.ban_user",
            r#"{"channel_id":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.moderation.remove_moderator",
            r#"{"channel_id":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.moderation.timeout_user",
            r#"{"channel_id":{"type":"string","value":""},"duration_seconds":{"type":"int","value":300}}"#,
        ),
        (
            "youtube.moderation.unban_user",
            r#"{"channel_id":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.stream.insert_ad_break",
            r#"{"duration_seconds":{"type":"int","value":30}}"#,
        ),
        (
            "youtube.stream.set_thumbnail",
            r#"{"image_path":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.stream.update_category",
            r#"{"category_id":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.stream.update_description",
            r#"{"description":{"type":"string","value":""}}"#,
        ),
        (
            "youtube.stream.update_privacy",
            r#"{"privacy_status":{"type":"string","value":"public"}}"#,
        ),
        (
            "youtube.stream.update_title",
            r#"{"title":{"type":"string","value":""}}"#,
        ),
    ];

    const CHANNELS_PATH: &str = "/channels";
    const LIVE_BROADCASTS_PATH: &str = "/liveBroadcasts";
    const LONGEST_WAIT_FOR_RESET: Duration = Duration::from_secs(26 * 3_600);
    const LEGACY_SAVED_BUNDLE: &str = r#"{"access_token":"ya29.access-sentinel","refresh_token":"1//refresh-sentinel","client_id":"client.apps.example","channel_id":"UC123","channel_title":"Канал","channel_handle":"@handle","expires_at":[2026,264,14,13,20,123456789,0,0,0]}"#;

    fn pending_credential_json() -> String {
        serde_json::to_string(&YouTubeCredentials {
            access_token: OAuthToken::new("access"),
            refresh_token: OAuthToken::new("refresh"),
            client_id: "client".to_owned(),
            channel_id: String::new(),
            channel_title: String::new(),
            channel_handle: None,
            expires_at: OffsetDateTime::now_utc() + time::Duration::days(1),
        })
        .unwrap()
    }

    fn repo_holding(json: &str) -> Arc<MemoryCredentials> {
        Arc::new(MemoryCredentials::holding(
            crate::account::credentials::YOUTUBE_CREDENTIAL_ID,
            json,
        ))
    }

    fn stored_json(repo: &MemoryCredentials) -> Option<String> {
        repo.stored(crate::account::credentials::YOUTUBE_CREDENTIAL_ID)
    }

    fn resolved_channel_reply() -> crate::endpoints_test_support::StubReply {
        crate::endpoints_test_support::StubReply::ok(&serde_json::json!({
            "items": [{ "id": "UCresolved", "snippet": { "title": "Resolved", "customUrl": "@resolved" } }]
        }))
    }

    fn quota_refusal_reply() -> crate::endpoints_test_support::StubReply {
        let status = reqwest::StatusCode::FORBIDDEN.as_u16();
        crate::endpoints_test_support::StubReply::json(
            status,
            &serde_json::json!({ "error": { "code": status, "errors": [{ "reason": "quotaExceeded" }] } }),
        )
    }

    struct IdentityRig {
        server: crate::endpoints_test_support::StubServer,
        repo: Arc<MemoryCredentials>,
        quota: SharedQuota,
        bundle: Arc<YouTubeIntegrationBundle>,
        platform: Arc<YouTubePlatform>,
    }

    async fn identity_rig(stored: &str, platform_channel_id: &str) -> IdentityRig {
        let server = crate::endpoints_test_support::StubServer::start().await;
        let repo = repo_holding(stored);
        let quota = SharedQuota::default();
        let manager = Arc::new(YouTubeCredentialsManager::new(
            Arc::clone(&repo) as Arc<dyn CredentialsRepo>,
            crate::endpoints_test_support::oauth_client_at(&server.uri()),
            crate::endpoints_test_support::data_api_charging(&server.uri(), quota.clone()),
        ));
        let platform = Arc::new(YouTubePlatform::new(
            crate::endpoints_test_support::data_api_charging(&server.uri(), quota.clone()),
            Arc::clone(&manager),
            crate::chat::ban_ledger_test_support::MemoryBanLedger::shared(),
            crate::YouTubePlatformConfig {
                channel_id: platform_channel_id.to_owned(),
                live_chat_id: LiveChatIdHandle::new(),
                active_broadcast_id: ActiveBroadcastIdHandle::new(),
                avatars: crate::AvatarBook::default(),
                lookup_wake: crate::BroadcastLookupWake::new(),
                timings: crate::ChatPollTimings::DEFAULT,
            },
        ));
        let bundle = YouTubeIntegrationBundle::new(Arc::clone(&platform), manager);
        IdentityRig {
            server,
            repo,
            quota,
            bundle,
            platform,
        }
    }

    async fn pending_rig() -> IdentityRig {
        identity_rig(&pending_credential_json(), "").await
    }

    async fn pending_rig_with_quota_used_up() -> IdentityRig {
        let rig = pending_rig().await;
        crate::endpoints_test_support::exhaust_quota(&rig.quota).await;
        rig
    }

    fn quota_limited() -> CapabilityFlags {
        CapabilityFlags {
            limited: true,
            label: Some(messages::quota_exhausted().into()),
        }
    }

    fn not_limited() -> CapabilityFlags {
        CapabilityFlags {
            limited: false,
            label: None,
        }
    }

    fn revision_moved(revisions: &mut forge_platform_core::CollectionRevisions) -> bool {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let changed = std::pin::pin!(revisions.changed());
        changed.poll(&mut context).is_ready()
    }

    async fn idle(span: Duration) {
        tokio::time::sleep(span).await;
    }

    async fn quiet_bundle() -> (
        Arc<YouTubeIntegrationBundle>,
        Arc<YouTubePlatform>,
        forge_platform_core::CollectionRevisions,
    ) {
        let (bundle, platform) = make_bundle(Arc::new(MemoryCredentials::default()));
        idle(Duration::from_secs(1)).await;
        let revisions = BuiltinStatus::status_revisions(bundle.as_ref()).unwrap();
        (bundle, platform, revisions)
    }

    fn signed_in_json() -> String {
        stored_credential_json(
            "Live",
            None,
            OffsetDateTime::now_utc() + time::Duration::days(1),
        )
    }

    fn stored_creds_channel_id(repo: &MemoryCredentials) -> Option<String> {
        stored_json(repo)
            .and_then(|json| serde_json::from_str::<YouTubeCredentials>(&json).ok())
            .map(|creds| creds.channel_id)
    }

    mod registry {
        use super::*;

        #[test]
        fn registers_every_stored_kind_id() {
            let mut reg = TriggerRegistry::new();
            register_youtube_triggers(&mut reg).unwrap();

            let ids = [
                "youtube.chat.message",
                "youtube.chat.command",
                "youtube.chat.super_chat",
                "youtube.chat.super_sticker",
                "youtube.channel.member",
                "youtube.channel.member_milestone",
                "youtube.channel.user_banned",
                "youtube.chat.message_deleted",
                "youtube.channel.member_gift",
                "youtube.channel.member_gift_received",
                "youtube.stream.online",
                "youtube.stream.offline",
                "youtube.stream.title_changed",
            ];

            for id in ids {
                assert!(reg.get(id).is_some(), "missing kind id: {id}");
            }
        }
    }

    mod chat_poller_health_value {
        use super::*;

        #[rstest]
        #[case::connected_streaming(
            ConnectionState::Connected,
            true,
            ChatTransportMode::Streaming,
            messages::health_chat_transport_streaming()
        )]
        #[case::connected_polling(
            ConnectionState::Connected,
            true,
            ChatTransportMode::Polling,
            messages::health_chat_transport_polling()
        )]
        #[case::connecting_streaming(
            ConnectionState::Connecting,
            false,
            ChatTransportMode::Streaming,
            messages::health_chat_transport_streaming()
        )]
        #[case::connecting_polling(
            ConnectionState::Connecting,
            false,
            ChatTransportMode::Polling,
            messages::health_chat_transport_polling()
        )]
        #[case::reconnecting_streaming(
            ConnectionState::Reconnecting,
            false,
            ChatTransportMode::Streaming,
            messages::health_chat_transport_streaming()
        )]
        #[case::reconnecting_polling(
            ConnectionState::Reconnecting,
            false,
            ChatTransportMode::Polling,
            messages::health_chat_transport_polling()
        )]
        #[case::disconnected_streaming(
            ConnectionState::Disconnected,
            false,
            ChatTransportMode::Streaming,
            messages::health_chat_transport_streaming()
        )]
        #[case::disconnected_polling(
            ConnectionState::Disconnected,
            false,
            ChatTransportMode::Polling,
            messages::health_chat_transport_polling()
        )]
        fn maps_state_with_transport(
            #[case] state: ConnectionState,
            #[case] active: bool,
            #[case] mode: ChatTransportMode,
            #[case] detail: MessageRef,
        ) {
            assert_eq!(
                chat_poller_health_value(state, mode),
                HealthValue::Status {
                    label: HealthText::Connection(state),
                    active,
                    detail: Some(message_text(detail)),
                }
            );
        }
    }

    mod viewers_health_value {
        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::many(1234)]
        fn shows_count_when_live(#[case] count: u64) {
            assert_eq!(
                viewers_health_value(ViewerReport::Live { count }),
                HealthValue::Text {
                    primary: HealthText::Count(count),
                    secondary: Some(message_text(messages::health_viewers_live())),
                }
            );
        }

        #[test]
        fn shows_zero_without_detail_when_absent() {
            assert_eq!(
                viewers_health_value(ViewerReport::Absent),
                HealthValue::Text {
                    primary: HealthText::Count(0),
                    secondary: None,
                }
            );
        }
    }

    mod quick_actions {
        use super::*;

        #[tokio::test]
        async fn use_only_runner_config_keys() {
            let reg = sub_action_registry();
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            for action in QuickActions::actions(bundle.as_ref()) {
                let kind = &action.subaction_template.kind_id;
                assert!(
                    reg.get(kind).is_some(),
                    "quick action {:?} targets unregistered runner {kind}",
                    action.label
                );
                let runner = reg.get(kind).unwrap();

                let mut runner_keys: BTreeSet<String> =
                    runner.default_config().into_keys().collect();
                for field in runner.config_fields() {
                    form_field_keys(&field, &mut runner_keys);
                }

                for config_key in action.subaction_template.config.keys() {
                    assert!(
                        runner_keys.contains(config_key),
                        "quick action {:?}: config key {config_key:?} is not consumed by runner {kind}",
                        action.label
                    );
                }
                for field in &action.fields {
                    assert!(
                        runner_keys.contains(&field.key),
                        "quick action {:?}: field key {:?} is not consumed by runner {kind}",
                        action.label,
                        field.key
                    );
                }
            }
        }

        #[tokio::test]
        async fn merged_template_passes_runner_validation() {
            let reg = sub_action_registry();
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            for action in QuickActions::actions(bundle.as_ref()) {
                let step = action.merge_config(&filled_values(&action));
                let verdict = reg
                    .get(&step.kind_id)
                    .unwrap()
                    .validate_config(&step.config);

                assert!(
                    verdict.is_ok(),
                    "quick action {:?} merges a config its runner rejects: {verdict:?}",
                    action.label
                );
            }
        }

        #[tokio::test]
        async fn free_text_fields_open_blank() {
            for action in QuickActions::actions(
                make_bundle(Arc::new(MemoryCredentials::default()))
                    .0
                    .as_ref(),
            ) {
                for field in &action.fields {
                    if !matches!(
                        field.kind,
                        QuickActionFieldKind::Text | QuickActionFieldKind::Multiline
                    ) || (action.subaction_template.kind_id == "youtube.stream.update_category"
                        && field.key == "category_id")
                    {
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

        #[tokio::test]
        async fn static_choices_match_runner_options() {
            let reg = sub_action_registry();
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            let mut checked = 0;
            for action in QuickActions::actions(bundle.as_ref()) {
                let runner = reg.get(&action.subaction_template.kind_id).unwrap();
                let runner_selects: BTreeMap<String, BTreeSet<String>> = runner
                    .config_fields()
                    .into_iter()
                    .filter_map(|f| match f {
                        FormField::Select { key, options, .. } => Some((
                            key.to_owned(),
                            options.iter().map(|o| (*o).to_owned()).collect(),
                        )),
                        _ => None,
                    })
                    .collect();

                for (key, option_values) in static_choices(&action) {
                    if let Some(runner_options) = runner_selects.get(&key) {
                        assert_eq!(
                            &option_values, runner_options,
                            "quick action {:?}: choice {key:?} options diverge from runner enum",
                            action.label
                        );
                        checked += 1;
                    }
                }
            }
            assert!(checked >= 1, "expected at least the privacy static choice");
        }

        #[tokio::test]
        async fn static_choice_default_is_offered() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            let mut checked = 0;
            for action in QuickActions::actions(bundle.as_ref()) {
                for (key, option_values) in static_choices(&action) {
                    let default = action
                        .fields
                        .iter()
                        .find(|field| field.key == key)
                        .and_then(|field| field.default.clone());
                    if let Some(QuickActionFieldValue::Text(default)) = default {
                        assert!(
                            option_values.contains(&default),
                            "quick action {:?}: default {default:?} is not among choice {key:?} options",
                            action.label
                        );
                        checked += 1;
                    }
                }
            }
            assert!(checked >= 1, "expected at least the privacy default");
        }

        #[tokio::test]
        async fn groups_are_contiguous_in_design_order() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            let groups: Vec<String> = QuickActions::actions(bundle.as_ref())
                .into_iter()
                .filter_map(|a| a.group)
                .map(|group| group.label.code_or_text())
                .collect();

            let mut order = Vec::new();
            for group in &groups {
                if !order.contains(group) {
                    order.push(group.clone());
                }
            }
            assert_eq!(
                order,
                vec![
                    labels::BROADCAST.to_string(),
                    labels::POLLS.to_string(),
                    labels::CHAT.to_string(),
                    labels::CONTENT.to_string(),
                ]
            );

            let mut seen = BTreeSet::new();
            let mut previous: Option<&String> = None;
            for group in &groups {
                if previous != Some(group) {
                    assert!(
                        seen.insert(group.clone()),
                        "group {group:?} reappears after another group started: {groups:?}"
                    );
                }
                previous = Some(group);
            }
        }

        #[tokio::test]
        async fn destructive_actions_are_delete_message_with_ban_user() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            let destructive: BTreeSet<String> = QuickActions::actions(bundle.as_ref())
                .into_iter()
                .filter(|a| a.destructive)
                .map(|a| a.label.code_or_text())
                .collect();

            assert_eq!(
                destructive,
                BTreeSet::from([
                    labels::DELETE_MESSAGE.to_string(),
                    labels::BAN_USER.to_string()
                ])
            );
        }
    }

    mod health {
        use super::*;

        #[tokio::test]
        async fn metric_ids_are_unique() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            let metrics = BuiltinHealth::metrics(bundle.as_ref());

            let ids: std::collections::HashSet<_> =
                metrics.iter().map(|metric| &metric.id).collect();

            assert_eq!(ids.len(), metrics.len());
        }

        #[tokio::test]
        async fn metric_ids_are_catalogued() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            let uncatalogued: Vec<_> = BuiltinHealth::metrics(bundle.as_ref())
                .into_iter()
                .map(|metric| metric.id)
                .filter(|id| {
                    *id != HealthMetricId::VIEWERS
                        && !crate::vocabulary::messages::YOUTUBE_MESSAGES
                            .codes
                            .contains(id.label().code())
                })
                .collect();

            assert_eq!(uncatalogued, Vec::new());
        }

        #[tokio::test]
        async fn api_calls_metric_excludes_units_spent_before_session() {
            let quota = SharedQuota::new(crate::api::quota_state::QuotaState {
                used_today: 9_500,
                last_reset_date: today_pacific(),
            });
            let (bundle, _platform) =
                make_bundle_with_quota(Arc::new(MemoryCredentials::default()), quota);

            assert_eq!(bundle.quota_metric().value, HealthValue::Count { value: 0 });
        }

        #[rstest]
        #[case::polling(ChatTransportMode::Polling)]
        #[case::streaming(ChatTransportMode::Streaming)]
        #[tokio::test]
        async fn live_chat_metric_shows_transport(#[case] mode: ChatTransportMode) {
            let (bundle, platform) = make_bundle(Arc::new(MemoryCredentials::default()));

            platform.transport_mode_sink().publish(mode);

            let live_chat = BuiltinHealth::metrics(bundle.as_ref())
                .into_iter()
                .find(|metric| metric.id == LIVE_CHAT_METRIC)
                .unwrap();
            assert_eq!(
                live_chat.value,
                chat_poller_health_value(ConnectionState::Disconnected, mode)
            );
        }
    }

    mod health_stream {
        use super::*;

        #[tokio::test]
        async fn emits_api_calls_on_quota_charge() {
            let (bundle, platform) = bundle_with_quota_spent(100).await;
            let mut health = BuiltinHealth::stream(bundle.as_ref());

            platform
                .api()
                .quota()
                .charge(5, today_pacific())
                .await
                .unwrap();

            assert_eq!(
                next_api_calls_value(&mut health).await,
                HealthValue::Count { value: 105 }
            );
        }

        #[tokio::test]
        async fn emits_api_calls_on_quota_refund() {
            let (bundle, platform) = bundle_with_quota_spent(100).await;
            let mut health = BuiltinHealth::stream(bundle.as_ref());

            platform.api().quota().refund(40, today_pacific()).await;

            assert_eq!(
                next_api_calls_value(&mut health).await,
                HealthValue::Count { value: 60 }
            );
        }

        #[rstest]
        #[case::live_chat(LIVE_CHAT_METRIC)]
        #[case::events(EVENTS_METRIC)]
        #[tokio::test]
        async fn emits_connecting_on_connect(#[case] metric: HealthMetricId) {
            let (bundle, platform) = make_bundle(signed_in_repo());
            let mut health = BuiltinHealth::stream(bundle.as_ref());

            platform.connect().await.unwrap();

            let delta = tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    let delta = health.next().await.unwrap();
                    if delta.metric == metric {
                        return delta;
                    }
                }
            })
            .await
            .unwrap();
            assert!(matches!(
                delta.new_value,
                HealthValue::Status {
                    label: HealthText::Connection(ConnectionState::Connecting),
                    active: false,
                    ..
                }
            ));
        }

        #[tokio::test]
        async fn emits_live_chat_on_transport_change() {
            let (bundle, platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            let mut health = BuiltinHealth::stream(bundle.as_ref());
            platform.report_link_health(PollLinkHealth::Lost);
            next_live_chat_value(&mut health).await;

            platform
                .transport_mode_sink()
                .publish(ChatTransportMode::Polling);

            assert_eq!(
                next_live_chat_value(&mut health).await,
                chat_poller_health_value(ConnectionState::Reconnecting, ChatTransportMode::Polling)
            );
        }
    }

    mod status {
        use super::*;

        #[tokio::test]
        async fn header_actions_offer_refresh_token_with_disconnect() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            assert_eq!(
                BuiltinStatus::header_actions(bundle.as_ref()),
                vec![HeaderAction::RefreshToken, HeaderAction::Disconnect]
            );
        }

        #[tokio::test]
        async fn name_badge_is_neutral_channel_id() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            assert_eq!(
                BuiltinStatus::name_badges(bundle.as_ref()),
                vec![HeroBadge {
                    label: messages::channel_id_badge("UCabc123").into(),
                    tone: HeroBadgeTone::Neutral,
                    is_identifier: true,
                }]
            );
        }

        #[tokio::test]
        async fn identity_is_absent_before_credential_loads() {
            let (bundle, _platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            assert_eq!(
                (
                    BuiltinStatus::hero_name(bundle.as_ref()),
                    BuiltinStatus::token_expiry(bundle.as_ref())
                ),
                (None, None)
            );
        }

        #[tokio::test]
        async fn shows_no_badge_when_identity_is_pending() {
            let rig = pending_rig().await;
            rig.server
                .reply_always(CHANNELS_PATH, quota_refusal_reply());

            rig.bundle.refresh_identity().await;

            assert_eq!(
                BuiltinStatus::name_badges(rig.bundle.as_ref()),
                Vec::<HeroBadge>::new()
            );
        }

        #[tokio::test]
        async fn shows_resolved_identity() {
            let rig = pending_rig().await;
            rig.server
                .reply_always(CHANNELS_PATH, resolved_channel_reply());

            rig.bundle.refresh_identity().await;

            assert_eq!(
                (
                    BuiltinStatus::name_badges(rig.bundle.as_ref())
                        .into_iter()
                        .map(|badge| badge.label)
                        .collect::<Vec<_>>(),
                    BuiltinStatus::hero_name(rig.bundle.as_ref())
                ),
                (
                    vec![messages::channel_id_badge("UCresolved").into()],
                    Some("@resolved".to_owned())
                )
            );
        }
    }

    mod refresh_identity {
        use super::*;

        #[tokio::test]
        async fn sets_identity_from_credential() {
            let expires_at = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
            let repo = Arc::new(MemoryCredentials::holding(
                crate::account::credentials::YOUTUBE_CREDENTIAL_ID,
                &stored_credential_json("GTNH Live", Some("@gtnhlive"), expires_at),
            ));
            let (bundle, _platform) = make_bundle(repo);

            bundle.refresh_identity().await;

            assert_eq!(
                (
                    BuiltinStatus::hero_name(bundle.as_ref()),
                    BuiltinStatus::token_expiry(bundle.as_ref())
                ),
                (
                    Some("@gtnhlive".to_owned()),
                    Some(SystemTime::from(expires_at))
                )
            );
        }

        #[rstest]
        #[case::handle_renamed("Old Title", Some("@renamed"), "@renamed")]
        #[case::handle_removed("New Title", None, "New Title")]
        #[tokio::test]
        async fn replaces_hero_name(
            #[case] title: &str,
            #[case] handle: Option<&str>,
            #[case] hero: &str,
        ) {
            let expires_at = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
            let repo = Arc::new(MemoryCredentials::holding(
                crate::account::credentials::YOUTUBE_CREDENTIAL_ID,
                &stored_credential_json("Old Title", Some("@old"), expires_at),
            ));
            let (bundle, _platform) = make_bundle(Arc::clone(&repo) as Arc<dyn CredentialsRepo>);
            bundle.refresh_identity().await;
            repo.put(
                crate::account::credentials::YOUTUBE_CREDENTIAL_ID,
                &stored_credential_json(title, handle, expires_at),
            );

            bundle.refresh_identity().await;

            assert_eq!(
                BuiltinStatus::hero_name(bundle.as_ref()).as_deref(),
                Some(hero)
            );
        }

        #[tokio::test]
        async fn stays_limited_without_lookup_after_quota_refusal() {
            let rig = pending_rig().await;
            rig.server
                .reply_times(CHANNELS_PATH, quota_refusal_reply(), 1);
            rig.server
                .reply_always(CHANNELS_PATH, resolved_channel_reply());
            rig.bundle.refresh_identity().await;

            rig.bundle.refresh_identity().await;

            assert_eq!(
                (
                    rig.server.request_count(CHANNELS_PATH),
                    BuiltinStatus::capability_flags(rig.bundle.as_ref())
                ),
                (1, quota_limited())
            );
        }

        #[tokio::test]
        async fn keeps_saved_bundle_unchanged_without_lookup_when_channel_id_is_known() {
            let rig = identity_rig(LEGACY_SAVED_BUNDLE, "UC123").await;

            rig.bundle.refresh_identity().await;

            assert_eq!(
                (
                    stored_json(&rig.repo).as_deref(),
                    rig.server.request_count(CHANNELS_PATH),
                    BuiltinStatus::hero_name(rig.bundle.as_ref()),
                    BuiltinStatus::capability_flags(rig.bundle.as_ref())
                ),
                (
                    Some(LEGACY_SAVED_BUNDLE),
                    0,
                    Some("@handle".to_owned()),
                    not_limited()
                )
            );
        }
    }

    mod shutdown {
        use super::*;

        #[tokio::test]
        async fn twice_releases_every_bridge() {
            let (bundle, platform) = make_bundle(signed_in_repo());
            platform.connect().await.unwrap();

            bundle.shutdown().await;
            bundle.shutdown().await;

            forge_test_support::settle_until("every bridge released the bundle", || {
                Arc::strong_count(&bundle) == 1
            })
            .await;
            assert!(!platform.connection_state().is_connected());
        }
    }

    mod default_config {
        use super::*;

        #[test]
        fn is_pinned_for_every_registered_runner() {
            let reg = sub_action_registry();
            let registered: BTreeSet<&str> = reg.all().map(|runner| runner.id()).collect();
            let pinned: BTreeSet<&str> = STORED_DEFAULT_CONFIGS.iter().map(|(id, _)| *id).collect();

            assert_eq!(registered, pinned);
        }

        #[test]
        fn matches_stored_snapshot() {
            let reg = sub_action_registry();

            let diverging: Vec<&str> = STORED_DEFAULT_CONFIGS
                .iter()
                .filter(|(id, stored)| {
                    let expected: serde_json::Value = serde_json::from_str(stored).unwrap();
                    serde_json::to_value(reg.get(id).unwrap().default_config()).unwrap() != expected
                })
                .map(|(id, _)| *id)
                .collect();

            assert_eq!(diverging, Vec::<&str>::new());
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::send_message("youtube.chat.send_message", "message")]
        #[case::ban_user("youtube.moderation.ban_user", "channel_id")]
        #[case::add_moderator("youtube.moderation.add_moderator", "channel_id")]
        #[case::update_title("youtube.stream.update_title", "title")]
        #[case::update_description("youtube.stream.update_description", "description")]
        #[case::update_category("youtube.stream.update_category", "category_id")]
        #[case::set_thumbnail("youtube.stream.set_thumbnail", "image_path")]
        #[case::lookup_viewer("youtube.lookup.viewer", "identifier")]
        fn rejects_whitespace_required_field(#[case] id: &str, #[case] key: &str) {
            let reg = sub_action_registry();
            let config = BTreeMap::from([(
                key.to_owned(),
                forge_types::Variant::String(" \t ".to_owned()),
            )]);

            let problem = reg
                .get(id)
                .unwrap()
                .validate_config(&config)
                .err()
                .map(forge_registry::RegistryError::into_config_problem);

            assert_eq!(
                problem,
                Some(forge_registry::ConfigProblem::field(
                    key,
                    forge_registry::ConfigReason::Required
                ))
            );
        }
    }

    mod catalog {
        use super::*;

        #[tokio::test]
        async fn every_shown_code_is_catalogued() {
            use crate::vocabulary::messages::YOUTUBE_MESSAGES;
            use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};

            let (bundle, _platform) = make_bundle(signed_in_repo());
            let emitted = emitted_codes(&serde_json::json!((
                QuickActions::actions(bundle.as_ref()),
                BuiltinContent::sections(bundle.as_ref()),
            )));

            assert!(!emitted.is_empty());
            assert_eq!(
                uncatalogued(&emitted, &[YOUTUBE_MESSAGES, forge_types::COMMON_MESSAGES]),
                Vec::<String>::new()
            );
        }
    }

    mod refresh_token {
        use super::*;

        #[tokio::test]
        async fn reports_unauthorized_with_reauth_when_google_refuses() {
            use forge_platform_core::{BuiltinControl, ControlFailure, CredentialState};

            let near_expiry = stored_credential_json(
                "Live",
                None,
                OffsetDateTime::now_utc() + time::Duration::seconds(60),
            );
            let rig = identity_rig(&near_expiry, "UCabc123").await;
            rig.server.reply_always(
                "/token",
                crate::endpoints_test_support::StubReply::json(
                    reqwest::StatusCode::BAD_REQUEST.as_u16(),
                    &serde_json::json!({ "error": "invalid_grant" }),
                ),
            );
            YouTubeIntegrationBundle::start_background_tasks(&rig.bundle);
            let mut revisions = rig.bundle.status_revisions().unwrap();

            let outcome = rig.bundle.refresh_token().await;

            let moved = tokio::time::timeout(Duration::from_secs(30), revisions.changed())
                .await
                .is_ok();
            assert_eq!(
                (outcome, rig.bundle.credential_state(), moved),
                (
                    Err(ControlFailure::Unauthorized),
                    CredentialState::ReauthRequired,
                    true
                )
            );
        }
    }

    mod capability_flags {
        use super::*;

        #[tokio::test]
        async fn limited_with_quota_label_when_identity_lookup_hits_quota() {
            let rig = pending_rig().await;
            rig.server
                .reply_always(CHANNELS_PATH, quota_refusal_reply());

            rig.bundle.refresh_identity().await;

            assert_eq!(
                BuiltinStatus::capability_flags(rig.bundle.as_ref()),
                quota_limited()
            );
        }
    }

    mod limitation_ends_at {
        use super::*;

        #[tokio::test]
        async fn is_set_only_while_limited() {
            let (bundle, platform) = make_bundle(Arc::new(MemoryCredentials::default()));
            let declared = || {
                (
                    BuiltinStatus::capability_flags(bundle.as_ref()).limited,
                    BuiltinStatus::limitation_ends_at(bundle.as_ref()),
                )
            };
            let before = declared();

            platform
                .api()
                .quota()
                .exhaustion()
                .latch(OffsetDateTime::now_utc());

            assert_eq!(before, (false, None));
            assert_eq!(
                declared(),
                (true, platform.api().quota().exhaustion().exhausted_until())
            );
            assert!(declared().1.is_some());
        }
    }

    mod status_revision {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn bumps_once_on_quota_latch() {
            let (_bundle, platform, mut revisions) = quiet_bundle().await;

            platform
                .api()
                .quota()
                .exhaustion()
                .latch(OffsetDateTime::now_utc());
            idle(Duration::from_secs(1)).await;

            assert!(revision_moved(&mut revisions));
            assert!(!revision_moved(&mut revisions));
        }

        #[tokio::test(start_paused = true)]
        async fn bumps_with_cleared_limitation_on_quota_reset() {
            let (bundle, platform, mut revisions) = quiet_bundle().await;
            platform
                .api()
                .quota()
                .exhaustion()
                .latch(OffsetDateTime::now_utc());
            idle(Duration::from_secs(1)).await;
            assert!(revision_moved(&mut revisions));

            idle(LONGEST_WAIT_FOR_RESET + QUOTA_RESET_WAKE_MARGIN).await;

            assert_eq!(BuiltinStatus::limitation_ends_at(bundle.as_ref()), None);
            assert!(revision_moved(&mut revisions));
            idle(LONGEST_WAIT_FOR_RESET).await;
            assert!(!revision_moved(&mut revisions));
        }

        #[tokio::test(start_paused = true)]
        async fn bumps_once_when_call_releases_lapsed_latch() {
            let (bundle, platform, mut revisions) = quiet_bundle().await;
            let exhaustion = platform.api().quota().exhaustion().clone();
            let two_days_ago = OffsetDateTime::now_utc() - time::Duration::days(2);
            exhaustion.latch(two_days_ago);

            let held = exhaustion.holds_at(OffsetDateTime::now_utc());
            idle(Duration::from_secs(1)).await;

            assert!(!held);
            assert_eq!(BuiltinStatus::limitation_ends_at(bundle.as_ref()), None);
            assert!(revision_moved(&mut revisions));
            idle(LONGEST_WAIT_FOR_RESET).await;
            assert!(!revision_moved(&mut revisions));
        }
    }

    mod quota_wake {
        use super::*;

        #[tokio::test]
        async fn is_scheduled_once_for_repeated_blocked_refreshes() {
            let rig = pending_rig_with_quota_used_up().await;

            for _ in 0..3 {
                rig.bundle.refresh_identity().await;
            }

            assert_eq!(Arc::strong_count(&rig.bundle), 2);
        }

        #[tokio::test]
        async fn is_not_scheduled_when_identity_is_resolved() {
            let rig = identity_rig(&signed_in_json(), "UCabc123").await;
            crate::endpoints_test_support::exhaust_quota(&rig.quota).await;

            rig.bundle.refresh_identity().await;

            assert_eq!(Arc::strong_count(&rig.bundle), 1);
        }

        #[tokio::test]
        async fn is_cancelled_on_shutdown() {
            let rig = pending_rig_with_quota_used_up().await;
            rig.bundle.refresh_identity().await;
            let scheduled = Arc::strong_count(&rig.bundle);

            rig.bundle.shutdown().await;

            forge_test_support::settle_until("the quota wake released the bundle", || {
                Arc::strong_count(&rig.bundle) == 1
            })
            .await;
            assert_eq!(scheduled, 2);
        }

        #[tokio::test]
        async fn reconnects_with_resolved_identity_after_reset() {
            let rig = pending_rig_with_quota_used_up().await;
            rig.server
                .reply_always(CHANNELS_PATH, resolved_channel_reply());
            rig.server.reply_always(
                LIVE_BROADCASTS_PATH,
                crate::endpoints_test_support::StubReply::held(),
            );
            rig.bundle.refresh_identity().await;
            *rig.quota.lock().await = crate::api::quota_state::QuotaState::default();

            tokio::task::yield_now().await;
            tokio::time::pause();
            tokio::time::advance(LONGEST_WAIT_FOR_RESET).await;
            tokio::time::resume();
            let polled = crate::endpoints_test_support::wait_until(|| {
                rig.server.request_count(LIVE_BROADCASTS_PATH) == 1
            })
            .await;

            assert_eq!(
                (
                    polled,
                    rig.platform.channel_id(),
                    stored_creds_channel_id(&rig.repo)
                ),
                (true, "UCresolved".to_owned(), Some("UCresolved".to_owned()))
            );
        }

        #[tokio::test(start_paused = true)]
        async fn schedules_next_wake_when_still_refused() {
            let recording =
                forge_test_support::log_capture::LogRecording::start(tracing::Level::WARN);
            let rig = pending_rig_with_quota_used_up().await;
            rig.bundle.refresh_identity().await;
            let first_wake = crate::api::quota_state::until_next_reset(OffsetDateTime::now_utc())
                + QUOTA_RESET_WAKE_MARGIN;

            tokio::task::yield_now().await;
            tokio::time::advance(first_wake + Duration::from_secs(2)).await;
            forge_test_support::settle_until("the quota wake retried the reconnect", || {
                recording
                    .lines()
                    .iter()
                    .any(|line| line.message().contains("after quota reset"))
            })
            .await;

            assert_eq!(Arc::strong_count(&rig.bundle), 2);
        }
    }
}
