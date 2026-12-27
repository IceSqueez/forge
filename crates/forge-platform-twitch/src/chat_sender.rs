use crate::error::TwitchError;
use std::collections::BTreeMap;
use std::sync::Arc;

use forge_events::{ActingSender, SENT_AS_FIELD, SenderRole};
use forge_events::{EventPublisher, EventSource, TypedEvent};
use forge_platform_core::{SenderPreference, SentChat};
use forge_types::SubActionOutcome;
use tracing::warn;

use crate::account::identity::SelfIdentity;
use crate::account::user_target::UserTarget;
use crate::bot_account::{BotIdentity, BotModerator, BotUnavailable, TwitchBotAccount};
use crate::cadence::CadenceLedger;
use crate::chat::refusal_text;
use crate::chat::{send_chat, send_chat_reply, send_whisper, send_whisper_to};
use crate::helix::{HelixFailure, HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::undelivered_chat::UndeliveredChat;
use crate::vocabulary::{FallbackLevel, SenderFallback};
use forge_types::MessageRef;

const ANNOUNCEMENTS_PATH: &str = "/helix/chat/announcements";
const SHOUTOUTS_PATH: &str = "/helix/chat/shoutouts";

#[derive(Clone, Copy)]
pub(crate) enum ChatDelivery<'a> {
    Message {
        text: &'a str,
    },
    Reply {
        text: &'a str,
        parent_message_id: &'a str,
    },
    Announcement {
        text: &'a str,
        color: &'a str,
    },
    Shoutout {
        target: UserTarget<'a>,
    },
    WhisperToLogin {
        login: &'a str,
        text: &'a str,
    },
    WhisperToTarget {
        recipient: Option<UserTarget<'a>>,
        text: &'a str,
    },
}

impl ChatDelivery<'_> {
    const fn operation(&self) -> &'static str {
        match self {
            Self::Message { .. } => "message",
            Self::Reply { .. } => "reply",
            Self::Announcement { .. } => "announcement",
            Self::Shoutout { .. } => "shoutout",
            Self::WhisperToLogin { .. } | Self::WhisperToTarget { .. } => "whisper",
        }
    }

    const fn needs_moderator(&self) -> bool {
        matches!(self, Self::Announcement { .. } | Self::Shoutout { .. })
    }

    const fn is_whisper(&self) -> bool {
        matches!(
            self,
            Self::WhisperToLogin { .. } | Self::WhisperToTarget { .. }
        )
    }
}

struct Actor {
    role: SenderRole,
    user_id: String,
    login: String,
    transport: Arc<dyn HelixTransport>,
}

impl Actor {
    fn acting_sender(&self) -> ActingSender {
        ActingSender {
            role: self.role,
            login: self.login.clone(),
        }
    }

    fn from_bot(bot: BotIdentity) -> Self {
        Self {
            role: SenderRole::Bot,
            user_id: bot.user_id,
            login: bot.login,
            transport: bot.transport,
        }
    }
}

pub(crate) struct DeliveredChat {
    pub(crate) sender: ActingSender,
    pub(crate) message_id: Option<String>,
}

impl DeliveredChat {
    pub(crate) fn into_sent_chat(self) -> SentChat {
        SentChat {
            sent_as: Some(self.sender),
            message_id: self.message_id,
        }
    }
}

pub(crate) struct ChatSenders {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
    bot: Option<Arc<TwitchBotAccount>>,
    cadence: Arc<CadenceLedger>,
}

impl ChatSenders {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
            bot: None,
            cadence: Arc::default(),
        }
    }

    pub(crate) fn with_cadence(mut self, cadence: Arc<CadenceLedger>) -> Self {
        self.cadence = cadence;
        self
    }

    pub(crate) fn with_bot(mut self, bot: Option<Arc<TwitchBotAccount>>) -> Self {
        self.bot = bot;
        self
    }

    pub(crate) async fn deliver(
        &self,
        delivery: ChatDelivery<'_>,
        preference: SenderPreference,
        events: &dyn EventPublisher,
    ) -> Result<ActingSender, UndeliveredChat> {
        self.deliver_tracked(delivery, preference, events)
            .await
            .map(|delivered| delivered.sender)
    }

    pub(crate) async fn deliver_tracked(
        &self,
        delivery: ChatDelivery<'_>,
        preference: SenderPreference,
        events: &dyn EventPublisher,
    ) -> Result<DeliveredChat, UndeliveredChat> {
        let broadcaster = self
            .identity
            .broadcaster()
            .map_err(UndeliveredChat::before_hand_off)?;
        let broadcaster_id = broadcaster.user_id().to_owned();
        let streamer = Actor {
            role: SenderRole::Streamer,
            user_id: broadcaster_id.clone(),
            login: broadcaster.login().to_owned(),
            transport: Arc::clone(&self.transport),
        };
        match preference {
            SenderPreference::Streamer => self.post(&streamer, &broadcaster_id, delivery).await,
            SenderPreference::BotOnly => self.send_as_bot(&broadcaster_id, delivery).await,
            SenderPreference::Default => match self.send_as_bot(&broadcaster_id, delivery).await {
                Err(undelivered) => match &undelivered.error {
                    TwitchError::BotNotConnected(reason) => {
                        if *reason != BotUnavailable::NotConnected {
                            announce_fallback(events, *reason, &delivery);
                        }
                        self.post(&streamer, &broadcaster_id, delivery).await
                    }
                    _ => Err(undelivered),
                },
                delivered => delivered,
            },
        }
    }

    async fn send_as_bot(
        &self,
        broadcaster_id: &str,
        delivery: ChatDelivery<'_>,
    ) -> Result<DeliveredChat, UndeliveredChat> {
        let Some(bot_account) = &self.bot else {
            return Err(UndeliveredChat::before_hand_off(
                TwitchError::BotNotConnected(BotUnavailable::NotConnected),
            ));
        };
        let bot = Actor::from_bot(bot_account.identity().await.map_err(|reason| {
            UndeliveredChat::before_hand_off(TwitchError::BotNotConnected(reason))
        })?);
        if delivery.needs_moderator()
            && bot_account.moderator_status() == BotModerator::NotModerator
        {
            return Err(UndeliveredChat::before_hand_off(
                TwitchError::BotNotModerator,
            ));
        }
        let undelivered = match self.post(&bot, broadcaster_id, delivery).await {
            Err(undelivered) => undelivered,
            delivered => return delivered,
        };
        match &undelivered.error {
            TwitchError::PermissionDenied(_) if delivery.needs_moderator() => {
                bot_account.refresh_moderator_status().await;
                Err(undelivered)
            }
            TwitchError::ReauthRequired => {
                if delivery.is_whisper() && !bot_account.token_confirmed_invalid().await {
                    return Err(undelivered.relabel(|_| TwitchError::BotPhoneUnverified));
                }
                bot_account.mark_reauth_required();
                Err(undelivered
                    .relabel(|_| TwitchError::BotNotConnected(BotUnavailable::ReauthRequired)))
            }
            _ => Err(undelivered),
        }
    }
}

impl ChatSenders {
    async fn post(
        &self,
        actor: &Actor,
        broadcaster_id: &str,
        delivery: ChatDelivery<'_>,
    ) -> Result<DeliveredChat, UndeliveredChat> {
        let transport = actor.transport.as_ref();
        let message_id = match delivery {
            ChatDelivery::Message { text } => Some(
                send_chat(transport, broadcaster_id, &actor.user_id, text)
                    .await?
                    .0,
            ),
            ChatDelivery::Reply {
                text,
                parent_message_id,
            } => Some(
                send_chat_reply(
                    transport,
                    broadcaster_id,
                    &actor.user_id,
                    text,
                    parent_message_id,
                )
                .await?
                .0,
            ),
            ChatDelivery::Announcement { text, color } => {
                let reservation = self.cadence.reserve_announcement();
                if !reservation.wait().is_zero() {
                    tokio::time::sleep(reservation.wait()).await;
                }
                let request = HelixRequest::new(HelixMethod::Post, ANNOUNCEMENTS_PATH)
                    .query("broadcaster_id", broadcaster_id)
                    .query("moderator_id", actor.user_id.as_str())
                    .body(serde_json::json!({ "message": text, "color": color }));
                transport
                    .dispatch(request)
                    .await
                    .map_err(moderation_failure)?;
                reservation.commit();
                None
            }
            ChatDelivery::Shoutout { target } => {
                let requested_key = target_key(target);
                let mut reservation = self
                    .cadence
                    .reserve_shoutout(&[&requested_key])
                    .map_err(shoutout_cooldown)?;
                let target_id = target
                    .user_id(transport)
                    .await
                    .map_err(|error| UndeliveredChat::before_hand_off(moderation_refusal(error)))?;
                let id_key = target_key(UserTarget::Id(&target_id));
                reservation.extend(&[&id_key]).map_err(shoutout_cooldown)?;
                let request = HelixRequest::new(HelixMethod::Post, SHOUTOUTS_PATH)
                    .query("from_broadcaster_id", broadcaster_id)
                    .query("to_broadcaster_id", target_id.as_str())
                    .query("moderator_id", actor.user_id.as_str());
                transport
                    .dispatch(request)
                    .await
                    .map_err(moderation_failure)?;
                reservation.commit();
                None
            }
            ChatDelivery::WhisperToLogin { login, text } => {
                send_whisper(transport, &actor.user_id, login, text).await?;
                None
            }
            ChatDelivery::WhisperToTarget { recipient, text } => {
                send_whisper_to(transport, &actor.user_id, recipient, text).await?;
                None
            }
        };
        Ok(DeliveredChat {
            sender: actor.acting_sender(),
            message_id,
        })
    }
}

fn target_key(target: UserTarget<'_>) -> String {
    match target {
        UserTarget::Id(id) => format!("id:{id}"),
        UserTarget::Login(login) => format!("login:{}", login.to_lowercase()),
    }
}

fn shoutout_cooldown(remaining: std::time::Duration) -> UndeliveredChat {
    UndeliveredChat::before_hand_off(TwitchError::ShoutoutCooldown {
        retry_after: remaining.max(std::time::Duration::from_secs(1)),
    })
}

fn moderation_failure(failure: HelixFailure) -> UndeliveredChat {
    UndeliveredChat::helix(failure).relabel(moderation_refusal)
}

fn moderation_refusal(error: TwitchError) -> TwitchError {
    match error {
        TwitchError::RateLimited => TwitchError::ModerationThrottled,
        TwitchError::Http { status, body } if status == forge_net::status::FORBIDDEN => {
            TwitchError::PermissionDenied(format!("HTTP {status}: {}", refusal_text(&body)))
        }
        TwitchError::Http { status, body } => {
            TwitchError::SendRefused(format!("HTTP {status}: {}", refusal_text(&body)))
        }
        other => other,
    }
}

fn announce_fallback(
    events: &dyn EventPublisher,
    reason: BotUnavailable,
    delivery: &ChatDelivery<'_>,
) {
    warn!(
        reason = %reason,
        operation = delivery.operation(),
        "bot account unavailable; sending as the streamer"
    );
    SenderFallback {
        level: FallbackLevel::Warning,
        operation: delivery.operation().to_owned(),
        reason: reason.to_string(),
    }
    .publish(events, EventSource::Twitch, None);
}

pub(crate) type StepResult = (SubActionOutcome, BTreeMap<String, String>);

pub(crate) fn step_result(result: Result<ActingSender, UndeliveredChat>) -> StepResult {
    match result {
        Ok(acting) => {
            let produced = serde_json::to_string(&acting)
                .map(|json| BTreeMap::from([(SENT_AS_FIELD.to_owned(), json)]))
                .unwrap_or_default();
            (SubActionOutcome::Success, produced)
        }
        Err(failure) => (
            SubActionOutcome::Failed(step_failure::helix_message(&failure.error).into()),
            BTreeMap::new(),
        ),
    }
}

pub(crate) fn failed_step(reason: MessageRef) -> StepResult {
    (SubActionOutcome::Failed(reason.into()), BTreeMap::new())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::ResponseTemplate;

    use super::*;
    use crate::account::user_target::UserTarget;
    use crate::auth::TWITCH_BOT_SCOPES;
    use crate::bot_account::BotStatus;
    use crate::credentials::TWITCH_BOT_CREDENTIAL_ID;
    use crate::test_support::bot_account::{
        BOT_ACCESS, BOT_LOGIN, BOT_USER_ID, BotHarness, CLIENT_ID,
    };
    use crate::test_support::{MockTransport, SELF_USER_ID, users_fixture};

    const CHAT_PATH: &str = "/helix/chat/messages";
    const WHISPER_PATH: &str = "/helix/whispers";

    struct Rig {
        harness: BotHarness,
        streamer: Arc<MockTransport>,
        senders: ChatSenders,
    }

    impl Rig {
        fn over(harness: BotHarness, streamer_responses: Vec<Result<Value, TwitchError>>) -> Self {
            let streamer = Arc::new(MockTransport::returning_sequence(streamer_responses));
            let senders = ChatSenders::new(
                Arc::clone(&streamer) as Arc<dyn HelixTransport>,
                crate::test_support::self_identity(),
            )
            .with_bot(Some(Arc::clone(&harness.bot)));
            Self {
                harness,
                streamer,
                senders,
            }
        }

        async fn send(
            &self,
            delivery: ChatDelivery<'_>,
            preference: SenderPreference,
        ) -> Result<ActingSender, TwitchError> {
            self.senders
                .deliver(delivery, preference, self.harness.bus.as_ref())
                .await
                .map_err(|undelivered| undelivered.error)
        }

        async fn bot_bodies(&self, route: &str) -> Vec<Value> {
            self.harness
                .requests_to(route)
                .await
                .iter()
                .map(|request| serde_json::from_slice(&request.body).unwrap_or(Value::Null))
                .collect()
        }

        fn fallbacks(&self) -> Vec<Value> {
            self.harness
                .bus
                .of_kind(crate::vocabulary::event_kinds::SENDER_FALLBACK)
                .into_iter()
                .map(|event| event.payload)
                .collect()
        }
    }

    fn sent_body() -> Value {
        json!({"data": [{"message_id": "m-1", "is_sent": true}]})
    }

    fn chat_accepted() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(sent_body())
    }

    fn rotated_tokens() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({
            "access_token": "rotated_bot_access",
            "refresh_token": "rotated_bot_refresh",
            "expires_in": 14400,
        }))
    }

    const MESSAGE: ChatDelivery<'static> = ChatDelivery::Message { text: "hello" };
    const REPLY: ChatDelivery<'static> = ChatDelivery::Reply {
        text: "hello",
        parent_message_id: "parent-1",
    };
    const WHISPER: ChatDelivery<'static> = ChatDelivery::WhisperToLogin {
        login: "viewer",
        text: "psst",
    };

    fn streamer_senders(transport: Arc<dyn HelixTransport>) -> ChatSenders {
        ChatSenders::new(transport, crate::test_support::self_identity())
    }

    struct StreamerRig {
        streamer: Arc<MockTransport>,
        senders: ChatSenders,
        bus: crate::test_support::bot_account::RecordingBus,
    }

    impl StreamerRig {
        fn over(streamer_responses: Vec<Result<Value, TwitchError>>) -> Self {
            let streamer = Arc::new(MockTransport::returning_sequence(streamer_responses));
            Self {
                senders: streamer_senders(Arc::clone(&streamer) as Arc<dyn HelixTransport>),
                streamer,
                bus: Default::default(),
            }
        }

        async fn send(
            &self,
            delivery: ChatDelivery<'_>,
            preference: SenderPreference,
        ) -> Result<ActingSender, TwitchError> {
            self.senders
                .deliver(delivery, preference, &self.bus)
                .await
                .map_err(|undelivered| undelivered.error)
        }
    }

    fn as_streamer() -> ActingSender {
        ActingSender {
            role: SenderRole::Streamer,
            login: "streamer".to_owned(),
        }
    }

    fn as_bot() -> ActingSender {
        ActingSender {
            role: SenderRole::Bot,
            login: BOT_LOGIN.to_owned(),
        }
    }

    async fn connected_rig() -> Rig {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
        rig.harness.mount("POST", CHAT_PATH, chat_accepted()).await;
        rig
    }

    #[tokio::test]
    async fn default_sends_as_the_connected_bot_with_the_bot_token() {
        let rig = connected_rig().await;

        let acting = rig.send(MESSAGE, SenderPreference::Default).await.unwrap();

        assert_eq!(acting, as_bot());
        let request = &rig.harness.requests_to(CHAT_PATH).await[0];
        assert_eq!(
            request.headers.get("authorization").unwrap(),
            format!("Bearer {BOT_ACCESS}").as_str()
        );
        assert_eq!(rig.bot_bodies(CHAT_PATH).await[0]["sender_id"], BOT_USER_ID);
        assert_eq!(rig.streamer.call_count(), 0);
        assert!(rig.fallbacks().is_empty());
    }

    #[tokio::test]
    async fn streamer_preference_sends_as_the_broadcaster_even_with_a_bot_connected() {
        let rig = connected_rig().await;

        let acting = rig.send(MESSAGE, SenderPreference::Streamer).await.unwrap();

        assert_eq!(acting, as_streamer());
        assert_eq!(
            rig.streamer.last_request().body.unwrap()["sender_id"],
            SELF_USER_ID
        );
        assert!(rig.harness.requests_to(CHAT_PATH).await.is_empty());
    }

    #[tokio::test]
    async fn every_preference_and_chat_operation_targets_the_broadcaster_channel() {
        for preference in SenderPreference::ALL {
            for delivery in [MESSAGE, REPLY] {
                let rig = connected_rig().await;

                rig.send(delivery, preference).await.unwrap();

                let mut bodies = rig.bot_bodies(CHAT_PATH).await;
                bodies.extend(
                    (0..rig.streamer.call_count())
                        .map(|index| rig.streamer.request(index).body.unwrap()),
                );
                assert_eq!(bodies.len(), 1, "{preference:?} {}", delivery.operation());
                assert_eq!(
                    bodies[0]["broadcaster_id"],
                    SELF_USER_ID,
                    "{preference:?} {}",
                    delivery.operation()
                );
            }
        }
    }

    #[tokio::test]
    async fn default_falls_back_to_the_streamer_whenever_the_bot_is_unavailable() {
        enum Setup {
            NoBotRow,
            UnreadableBotRow,
            ReauthRequired,
            RejectedAfterRefresh,
            RefreshRejected,
        }
        let reauth = Some(BotUnavailable::ReauthRequired);
        for (label, setup, warned) in [
            ("no bot row", Setup::NoBotRow, None),
            (
                "unreadable bot row",
                Setup::UnreadableBotRow,
                Some(BotUnavailable::StorageFailure),
            ),
            ("bot needs reauth", Setup::ReauthRequired, reauth),
            (
                "token rejected after refresh",
                Setup::RejectedAfterRefresh,
                reauth,
            ),
            ("refresh rejected", Setup::RefreshRejected, reauth),
        ] {
            let harness = match setup {
                Setup::NoBotRow | Setup::UnreadableBotRow => BotHarness::without_bot_row().await,
                _ => BotHarness::connected().await,
            };
            let rig = Rig::over(harness, vec![Ok(sent_body())]);
            match setup {
                Setup::NoBotRow => {}
                Setup::UnreadableBotRow => rig
                    .harness
                    .repo
                    .put(TWITCH_BOT_CREDENTIAL_ID, "{not json".to_owned()),
                Setup::ReauthRequired => rig.harness.bot.mark_reauth_required(),
                Setup::RejectedAfterRefresh => {
                    rig.harness
                        .mount(
                            "POST",
                            CHAT_PATH,
                            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
                        )
                        .await;
                    rig.harness.mount("POST", "/token", rotated_tokens()).await;
                }
                Setup::RefreshRejected => {
                    rig.harness
                        .mount(
                            "POST",
                            CHAT_PATH,
                            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
                        )
                        .await;
                    rig.harness
                        .mount(
                            "POST",
                            "/token",
                            ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
                        )
                        .await;
                }
            }

            let acting = rig.send(MESSAGE, SenderPreference::Default).await;

            assert_eq!(acting.unwrap(), as_streamer(), "{label}");
            assert_eq!(rig.streamer.call_count(), 1, "{label}");
            let reasons: Vec<Value> = rig
                .fallbacks()
                .iter()
                .map(|payload| payload["reason"].clone())
                .collect();
            let expected: Vec<Value> = warned
                .iter()
                .map(|reason| Value::String(reason.to_string()))
                .collect();
            assert_eq!(reasons, expected, "{label}");
        }
    }

    #[tokio::test]
    async fn fallback_publishes_a_warning_naming_the_operation_and_reason() {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
        rig.harness.bot.mark_reauth_required();

        rig.send(REPLY, SenderPreference::Default).await.unwrap();

        assert_eq!(
            rig.fallbacks(),
            vec![json!({
                "level": "warning",
                "operation": "reply",
                "reason": BotUnavailable::ReauthRequired.to_string(),
            })]
        );
    }

    #[tokio::test]
    async fn fallback_is_published_at_warning_severity() {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
        rig.harness.bot.mark_reauth_required();

        rig.send(REPLY, SenderPreference::Default).await.unwrap();

        let severities: Vec<_> = rig
            .harness
            .bus
            .of_kind(crate::vocabulary::event_kinds::SENDER_FALLBACK)
            .into_iter()
            .map(|event| event.severity)
            .collect();
        assert_eq!(severities, vec![forge_events::EventSeverity::Warning]);
    }

    #[tokio::test]
    async fn a_rejected_bot_token_is_not_retried_even_before_the_status_was_synced() {
        let rig = Rig::over(
            BotHarness::with_bot_row().await,
            vec![Ok(sent_body()), Ok(sent_body())],
        );
        rig.harness
            .mount(
                "POST",
                CHAT_PATH,
                ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            )
            .await;
        rig.harness.mount("POST", "/token", rotated_tokens()).await;

        rig.send(MESSAGE, SenderPreference::Default).await.unwrap();
        let chat_attempts = rig.harness.requests_to(CHAT_PATH).await.len();
        let refreshes = rig.harness.requests_to("/token").await.len();
        let second = rig.send(MESSAGE, SenderPreference::Default).await;

        assert_eq!(second.unwrap(), as_streamer());
        assert_eq!(
            rig.harness.requests_to(CHAT_PATH).await.len(),
            chat_attempts
        );
        assert_eq!(
            rig.harness.requests_to("/token").await.len(),
            refreshes,
            "a rejected bot token must not be refreshed again on the next send"
        );
    }

    #[tokio::test]
    async fn a_bot_token_rejected_after_refresh_marks_the_bot_reauth_and_stops_using_it() {
        let rig = Rig::over(
            BotHarness::connected().await,
            vec![Ok(sent_body()), Ok(sent_body())],
        );
        rig.harness
            .mount(
                "POST",
                CHAT_PATH,
                ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            )
            .await;
        rig.harness.mount("POST", "/token", rotated_tokens()).await;

        rig.send(MESSAGE, SenderPreference::Default).await.unwrap();
        let bot_attempts = rig.harness.requests_to(CHAT_PATH).await.len();
        rig.send(MESSAGE, SenderPreference::Default).await.unwrap();

        assert!(matches!(
            rig.harness.bot.current_status(),
            BotStatus::ReauthRequired { .. }
        ));
        assert_eq!(
            rig.harness.requests_to(CHAT_PATH).await.len(),
            bot_attempts,
            "a bot marked reauth-required must not be tried again"
        );
    }

    #[tokio::test]
    async fn bot_only_fails_visibly_and_sends_nothing_when_the_bot_is_unavailable() {
        for expected in [
            BotUnavailable::NotConnected,
            BotUnavailable::ReauthRequired,
            BotUnavailable::StorageFailure,
        ] {
            let harness = match expected {
                BotUnavailable::ReauthRequired => {
                    let harness = BotHarness::connected().await;
                    harness.bot.mark_reauth_required();
                    harness
                }
                _ => BotHarness::without_bot_row().await,
            };
            if expected == BotUnavailable::StorageFailure {
                harness
                    .repo
                    .put(TWITCH_BOT_CREDENTIAL_ID, "{not json".to_owned());
            }
            let rig = Rig::over(harness, vec![Ok(sent_body())]);

            let failure = rig
                .send(MESSAGE, SenderPreference::BotOnly)
                .await
                .unwrap_err();

            assert!(
                matches!(failure, TwitchError::BotNotConnected(reason) if reason == expected),
                "{expected:?}: {failure:?}"
            );
            assert_eq!(rig.streamer.call_count(), 0, "{expected:?}");
            assert!(rig.fallbacks().is_empty(), "{expected:?}");
        }
    }

    #[tokio::test]
    async fn bot_refusals_never_fall_back_or_resend() {
        type Expectation = fn(&TwitchError) -> bool;
        type Refusal = (&'static str, fn() -> ResponseTemplate, Expectation);
        let refusals: [Refusal; 3] = [
            (
                "is_sent=false",
                || {
                    ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({"data": [{
                        "message_id": "",
                        "is_sent": false,
                        "drop_reason": {"code": "user_banned", "message": "You are banned."}
                    }]}))
                },
                |f| matches!(f, TwitchError::MessageDropped { code, .. } if code == "user_banned"),
            ),
            (
                "403",
                || {
                    ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN).set_body_json(json!({
                        "error": "Forbidden",
                        "status": 403,
                        "message": "The sender is banned from this channel."
                    }))
                },
                |f| matches!(f, TwitchError::MessageForbidden(m) if m == "The sender is banned from this channel."),
            ),
            (
                "429",
                || ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS),
                |f| matches!(f, TwitchError::RateLimited),
            ),
        ];

        for preference in [SenderPreference::Default, SenderPreference::BotOnly] {
            for (label, response, expected) in refusals {
                let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
                rig.harness.mount("POST", CHAT_PATH, response()).await;

                let failure = rig.send(MESSAGE, preference).await.unwrap_err();

                assert!(expected(&failure), "{preference:?} {label}: {failure:?}");
                assert_eq!(rig.streamer.call_count(), 0, "{preference:?} {label}");
                assert_eq!(
                    rig.harness.requests_to(CHAT_PATH).await.len(),
                    1,
                    "{preference:?} {label} must not be resent"
                );
                assert_eq!(
                    rig.harness.bot.current_status(),
                    BotStatus::Connected {
                        login: BOT_LOGIN.to_owned()
                    }
                );
                assert!(rig.fallbacks().is_empty(), "{preference:?} {label}");
            }
        }
    }

    async fn whisper_rig_rejecting_the_bot(validate_status: u16) -> Rig {
        let rig = Rig::over(
            BotHarness::connected().await,
            vec![users_fixture("555"), Ok(Value::Null)],
        );
        rig.harness
            .mount(
                "GET",
                "/helix/users",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({"data": [{"id": "555", "login": "viewer"}]})),
            )
            .await;
        rig.harness
            .mount(
                "POST",
                WHISPER_PATH,
                ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            )
            .await;
        rig.harness.mount("POST", "/token", rotated_tokens()).await;
        rig.harness
            .mount_validate(validate_status, TWITCH_BOT_SCOPES, CLIENT_ID)
            .await;
        rig
    }

    #[tokio::test]
    async fn whisper_401_without_a_confirmed_invalid_token_is_a_phone_refusal_without_fallback() {
        for validate_status in [200, 503] {
            let rig = whisper_rig_rejecting_the_bot(validate_status).await;

            let failure = rig
                .send(WHISPER, SenderPreference::Default)
                .await
                .unwrap_err();

            assert!(
                matches!(failure, TwitchError::BotPhoneUnverified),
                "validate {validate_status}: {failure:?}"
            );
            assert_eq!(rig.streamer.call_count(), 0, "validate {validate_status}");
            assert!(rig.fallbacks().is_empty(), "validate {validate_status}");
            assert!(
                matches!(
                    rig.harness.bot.current_status(),
                    BotStatus::Connected { .. }
                ),
                "validate {validate_status}"
            );
        }
    }

    #[tokio::test]
    async fn whisper_401_with_a_failing_bot_validation_falls_back_as_an_unavailable_bot() {
        let rig = whisper_rig_rejecting_the_bot(401).await;

        let acting = rig.send(WHISPER, SenderPreference::Default).await.unwrap();

        assert_eq!(acting, as_streamer());
        assert_eq!(rig.streamer.last_request().path, WHISPER_PATH);
        assert!(matches!(
            rig.harness.bot.current_status(),
            BotStatus::ReauthRequired { .. }
        ));
    }

    const ANNOUNCE_PATH: &str = "/helix/chat/announcements";
    const SHOUTOUT_PATH: &str = "/helix/chat/shoutouts";
    const ANNOUNCE: ChatDelivery<'static> = ChatDelivery::Announcement {
        text: "hello",
        color: "primary",
    };
    const SHOUTOUT: ChatDelivery<'static> = ChatDelivery::Shoutout {
        target: UserTarget::Id("555"),
    };

    fn path_of(delivery: &ChatDelivery<'_>) -> &'static str {
        match delivery {
            ChatDelivery::Announcement { .. } => ANNOUNCE_PATH,
            _ => SHOUTOUT_PATH,
        }
    }

    fn channel_key(delivery: &ChatDelivery<'_>) -> &'static str {
        match delivery {
            ChatDelivery::Announcement { .. } => "broadcaster_id",
            _ => "from_broadcaster_id",
        }
    }

    async fn with_moderator_lookup(rig: &Rig, listed: bool) {
        let data = if listed {
            json!({"data": [{"user_id": BOT_USER_ID}]})
        } else {
            json!({"data": []})
        };
        rig.harness
            .broadcaster
            .route_to(Arc::new(MockTransport::returning_sequence(vec![
                Ok(data),
                Ok(json!({"data": []})),
            ])));
        rig.harness.bot.refresh_moderator_status().await;
    }

    #[tokio::test]
    async fn moderator_actions_act_as_the_resolved_sender_in_the_broadcaster_channel() {
        for delivery in [ANNOUNCE, SHOUTOUT] {
            for (preference, actor_id) in [
                (SenderPreference::Default, BOT_USER_ID),
                (SenderPreference::Streamer, SELF_USER_ID),
            ] {
                let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
                rig.harness
                    .mount(
                        "POST",
                        path_of(&delivery),
                        ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT),
                    )
                    .await;

                rig.send(delivery, preference).await.unwrap();

                let query: Vec<(String, String)> = if actor_id == BOT_USER_ID {
                    rig.harness.requests_to(path_of(&delivery)).await[0]
                        .url
                        .query_pairs()
                        .into_owned()
                        .collect()
                } else {
                    rig.streamer.last_request().query
                };
                let label = format!("{preference:?} {}", delivery.operation());
                assert!(
                    query.contains(&(channel_key(&delivery).to_owned(), SELF_USER_ID.to_owned())),
                    "{label}: {query:?}"
                );
                assert!(
                    query.contains(&("moderator_id".to_owned(), actor_id.to_owned())),
                    "{label}: {query:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_bot_known_not_to_be_a_moderator_fails_moderator_actions_without_any_request() {
        for preference in [SenderPreference::Default, SenderPreference::BotOnly] {
            for delivery in [ANNOUNCE, SHOUTOUT] {
                let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
                with_moderator_lookup(&rig, false).await;

                let failure = rig.send(delivery, preference).await.unwrap_err();

                let label = format!("{preference:?} {}", delivery.operation());
                assert!(
                    matches!(failure, TwitchError::BotNotModerator),
                    "{label}: {failure:?}"
                );
                assert!(
                    rig.harness.requests_to(path_of(&delivery)).await.is_empty(),
                    "{label}"
                );
                assert_eq!(rig.streamer.call_count(), 0, "{label}");
                assert!(rig.fallbacks().is_empty(), "{label}");
            }
        }
    }

    #[tokio::test]
    async fn a_bot_that_is_not_a_moderator_still_sends_plain_chat() {
        let rig = connected_rig().await;
        with_moderator_lookup(&rig, false).await;

        let acting = rig.send(MESSAGE, SenderPreference::Default).await.unwrap();

        assert_eq!(acting, as_bot());
    }

    #[tokio::test]
    async fn a_403_on_a_bot_moderator_action_rechecks_moderator_status_and_is_a_refusal() {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
        with_moderator_lookup(&rig, true).await;
        rig.harness
            .mount(
                "POST",
                ANNOUNCE_PATH,
                ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN)
                    .set_body_json(json!({"status": 403, "message": "not a moderator"})),
            )
            .await;

        let failure = rig
            .send(ANNOUNCE, SenderPreference::Default)
            .await
            .unwrap_err();

        assert!(
            matches!(&failure, TwitchError::PermissionDenied(m) if m.contains("not a moderator")),
            "{failure:?}"
        );
        assert_eq!(
            rig.harness.bot.moderator_status(),
            crate::bot_account::BotModerator::NotModerator
        );
        assert_eq!(rig.streamer.call_count(), 0);
    }

    #[tokio::test]
    async fn moderator_action_refusals_never_fall_back_or_resend() {
        for delivery in [ANNOUNCE, SHOUTOUT] {
            for (status, message) in [(400, "channel is offline"), (429, "cooldown")] {
                let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
                rig.harness
                    .mount(
                        "POST",
                        path_of(&delivery),
                        ResponseTemplate::new(status)
                            .set_body_json(json!({"status": status, "message": message})),
                    )
                    .await;

                let failure = rig
                    .send(delivery, SenderPreference::Default)
                    .await
                    .unwrap_err();

                let label = format!("{} {status}", delivery.operation());
                let expected_failure = match status {
                    429 => matches!(failure, TwitchError::ModerationThrottled),
                    _ => matches!(failure, TwitchError::SendRefused(_)),
                };
                assert!(expected_failure, "{label}: {failure:?}");
                assert_eq!(rig.streamer.call_count(), 0, "{label}");
                assert_eq!(
                    rig.harness.requests_to(path_of(&delivery)).await.len(),
                    1,
                    "{label}"
                );
                assert!(rig.fallbacks().is_empty(), "{label}");
            }
        }
    }

    #[tokio::test]
    async fn a_rejected_bot_token_on_a_moderator_action_falls_back_to_the_streamer() {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
        rig.harness
            .mount(
                "POST",
                ANNOUNCE_PATH,
                ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED),
            )
            .await;
        rig.harness
            .mount(
                "POST",
                "/token",
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
            )
            .await;

        let acting = rig.send(ANNOUNCE, SenderPreference::Default).await.unwrap();

        assert_eq!(acting, as_streamer());
        assert!(
            rig.streamer
                .last_request()
                .query
                .contains(&("moderator_id".to_owned(), SELF_USER_ID.to_owned()))
        );
    }

    const COOLDOWN_SLACK: std::time::Duration = std::time::Duration::from_secs(30);

    fn cooldown_refusal(
        result: &Result<ActingSender, TwitchError>,
        interval: std::time::Duration,
    ) -> bool {
        matches!(
            result,
            Err(TwitchError::ShoutoutCooldown { retry_after })
                if retry_after.as_secs() <= interval.as_secs()
                    && retry_after.as_secs() + COOLDOWN_SLACK.as_secs() > interval.as_secs()
        )
    }

    #[tokio::test]
    async fn a_shoutout_in_cooldown_is_refused_for_every_sender_without_any_helix_call() {
        let rig = Rig::over(
            BotHarness::connected().await,
            vec![users_fixture("555"), Ok(Value::Null)],
        );
        let target = ChatDelivery::Shoutout {
            target: UserTarget::Login("Target"),
        };
        rig.send(target, SenderPreference::Streamer).await.unwrap();

        let as_bot = rig
            .send(
                ChatDelivery::Shoutout {
                    target: UserTarget::Login("target"),
                },
                SenderPreference::BotOnly,
            )
            .await;
        let other_target = rig
            .send(
                ChatDelivery::Shoutout {
                    target: UserTarget::Login("other"),
                },
                SenderPreference::Streamer,
            )
            .await;

        assert!(
            cooldown_refusal(&as_bot, crate::cadence::SHOUTOUT_TARGET_INTERVAL),
            "{as_bot:?}"
        );
        assert!(
            cooldown_refusal(&other_target, crate::cadence::SHOUTOUT_CHANNEL_INTERVAL),
            "{other_target:?}"
        );
        assert_eq!(rig.streamer.call_count(), 2);
        assert!(rig.harness.requests_to(SHOUTOUT_PATH).await.is_empty());
        assert!(rig.harness.requests_to("/helix/users").await.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_target_shouted_out_by_login_stays_blocked_by_id_after_the_channel_window() {
        let rig = StreamerRig::over(vec![
            users_fixture("555"),
            Ok(Value::Null),
            users_fixture("777"),
            Ok(Value::Null),
        ]);
        rig.send(
            ChatDelivery::Shoutout {
                target: UserTarget::Login("target"),
            },
            SenderPreference::Streamer,
        )
        .await
        .unwrap();
        tokio::time::advance(
            crate::cadence::SHOUTOUT_CHANNEL_INTERVAL + std::time::Duration::from_secs(1),
        )
        .await;

        let same_by_id = rig.send(SHOUTOUT, SenderPreference::Streamer).await;
        let calls_after_blocked = rig.streamer.call_count();
        let other = rig
            .send(
                ChatDelivery::Shoutout {
                    target: UserTarget::Login("other"),
                },
                SenderPreference::Streamer,
            )
            .await;

        let target_window_left = crate::cadence::SHOUTOUT_TARGET_INTERVAL
            - crate::cadence::SHOUTOUT_CHANNEL_INTERVAL
            - std::time::Duration::from_secs(1);
        assert!(
            cooldown_refusal(&same_by_id, target_window_left),
            "{same_by_id:?}"
        );
        assert_eq!(calls_after_blocked, 2);
        assert_eq!(other.unwrap(), as_streamer());
        assert_eq!(rig.streamer.call_count(), 4);
    }

    #[tokio::test]
    async fn a_refused_shoutout_leaves_no_cooldown_behind() {
        let rig = StreamerRig::over(vec![
            Err(TwitchError::Http {
                status: 400,
                body: json!({"message": "channel is offline"}).to_string(),
            }),
            Ok(Value::Null),
        ]);
        let refused = rig.send(SHOUTOUT, SenderPreference::Streamer).await;

        let retried = rig.send(SHOUTOUT, SenderPreference::Streamer).await;

        assert!(matches!(refused, Err(TwitchError::SendRefused(_))));
        assert_eq!(retried.unwrap(), as_streamer());
        assert_eq!(rig.streamer.call_count(), 2);
    }

    #[derive(Default)]
    struct HeldUserLookup {
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
        shoutouts: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl HelixTransport for HeldUserLookup {
        async fn dispatch(
            &self,
            request: HelixRequest,
        ) -> Result<Value, crate::helix::HelixFailure> {
            if request.path == SHOUTOUT_PATH {
                self.shoutouts
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Ok(Value::Null);
            }
            self.entered.notify_one();
            self.release.notified().await;
            users_fixture("555").map_err(crate::test_support::scripted_failure)
        }
    }

    #[tokio::test]
    async fn two_shoutouts_racing_through_the_user_lookup_let_exactly_one_through() {
        let transport = Arc::new(HeldUserLookup::default());
        let senders = streamer_senders(Arc::clone(&transport) as Arc<dyn HelixTransport>);
        let bus = crate::test_support::bot_account::RecordingBus::default();
        let by_login = |login| ChatDelivery::Shoutout {
            target: UserTarget::Login(login),
        };

        let first = senders.deliver(by_login("first"), SenderPreference::Streamer, &bus);
        let second = async {
            transport.entered.notified().await;
            let refused = senders
                .deliver(by_login("second"), SenderPreference::Streamer, &bus)
                .await
                .map_err(|undelivered| undelivered.error);
            transport.release.notify_one();
            refused
        };
        let (first, second) = tokio::join!(first, second);

        assert_eq!(first.unwrap(), as_streamer());
        assert!(matches!(second, Err(TwitchError::ShoutoutCooldown { .. })));
        assert_eq!(
            transport
                .shoutouts
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn a_failed_user_lookup_releases_the_shoutout_slot() {
        let rig = StreamerRig::over(vec![
            Err(TwitchError::Transport("connection reset".to_owned())),
            users_fixture("555"),
            Ok(Value::Null),
        ]);
        let by_login = ChatDelivery::Shoutout {
            target: UserTarget::Login("target"),
        };

        let failed = rig.send(by_login, SenderPreference::Streamer).await;
        let retried = rig.send(by_login, SenderPreference::Streamer).await;

        assert!(failed.is_err());
        assert_eq!(retried.unwrap(), as_streamer());
    }

    #[tokio::test(start_paused = true)]
    async fn back_to_back_announcements_go_out_exactly_one_interval_apart() {
        let rig = StreamerRig::over(vec![Ok(Value::Null), Ok(Value::Null)]);
        let started = tokio::time::Instant::now();

        rig.send(ANNOUNCE, SenderPreference::Streamer)
            .await
            .unwrap();
        let after_first = started.elapsed();
        rig.send(ANNOUNCE, SenderPreference::Streamer)
            .await
            .unwrap();

        assert_eq!(after_first, std::time::Duration::ZERO);
        assert_eq!(started.elapsed(), crate::cadence::ANNOUNCEMENT_INTERVAL);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_announcement_does_not_delay_the_next_one() {
        let rig = StreamerRig::over(vec![
            Err(TwitchError::Http {
                status: 400,
                body: json!({"message": "channel is offline"}).to_string(),
            }),
            Ok(Value::Null),
        ]);
        let started = tokio::time::Instant::now();

        let failed = rig.send(ANNOUNCE, SenderPreference::Streamer).await;
        rig.send(ANNOUNCE, SenderPreference::Streamer)
            .await
            .unwrap();

        assert!(matches!(failed, Err(TwitchError::SendRefused(_))));
        assert_eq!(started.elapsed(), std::time::Duration::ZERO);
    }

    #[tokio::test]
    async fn a_whisper_the_recipient_refuses_never_falls_back() {
        let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
        rig.harness
            .mount(
                "GET",
                "/helix/users",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(json!({"data": [{"id": "555", "login": "viewer"}]})),
            )
            .await;
        rig.harness
            .mount(
                "POST",
                WHISPER_PATH,
                ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST).set_body_json(json!({
                    "status": 400,
                    "message": "The recipient doesn't allow whispers from strangers"
                })),
            )
            .await;

        let failure = rig
            .send(WHISPER, SenderPreference::Default)
            .await
            .unwrap_err();

        assert!(
            matches!(failure, TwitchError::RecipientRejectsWhispers),
            "{failure:?}"
        );
        assert_eq!(rig.streamer.call_count(), 0);
    }

    async fn moderator_server(
        route: &'static str,
        answer: ResponseTemplate,
    ) -> wiremock::MockServer {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path(route))
            .respond_with(answer)
            .mount(&server)
            .await;
        server
    }

    async fn streamer_delivery_on(
        server: &wiremock::MockServer,
        delivery: ChatDelivery<'_>,
    ) -> Result<ActingSender, forge_events::FailedDelivery> {
        let (transport, bus) = crate::test_support::observed_helix_at(&server.uri());
        streamer_senders(transport)
            .deliver(delivery, SenderPreference::Streamer, bus.as_ref())
            .await
            .map_err(|undelivered| undelivered.into_failure().delivery())
    }

    #[tokio::test]
    async fn moderator_actions_are_classed_by_the_answer_to_their_bodyless_request() {
        use forge_events::FailedDelivery;
        use reqwest::StatusCode;

        for delivery in [ANNOUNCE, SHOUTOUT] {
            for (status, expected) in [
                (StatusCode::NO_CONTENT, Ok(as_streamer())),
                (StatusCode::FORBIDDEN, Err(FailedDelivery::NotDelivered)),
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Err(FailedDelivery::Unconfirmed),
                ),
            ] {
                let server =
                    moderator_server(path_of(&delivery), ResponseTemplate::new(status)).await;

                let delivered = streamer_delivery_on(&server, delivery).await;

                assert_eq!(delivered, expected, "{} {status}", delivery.operation());
            }
        }
    }

    #[tokio::test]
    async fn a_shoutout_whose_target_lookup_fails_is_not_delivered_and_posts_no_shoutout() {
        let server = moderator_server(
            "/helix/users",
            ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE),
        )
        .await;
        let by_login = ChatDelivery::Shoutout {
            target: UserTarget::Login("viewer"),
        };

        let delivered = streamer_delivery_on(&server, by_login).await;

        let shoutouts = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == SHOUTOUT_PATH)
            .count();
        assert_eq!(
            (delivered, shoutouts),
            (Err(forge_events::FailedDelivery::NotDelivered), 0)
        );
    }
}
