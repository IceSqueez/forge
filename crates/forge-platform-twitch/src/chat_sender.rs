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
    use rstest::rstest;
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

    const ANNOUNCE_PATH: &str = "/helix/chat/announcements";
    const SHOUTOUT_PATH: &str = "/helix/chat/shoutouts";
    const ANNOUNCE: ChatDelivery<'static> = ChatDelivery::Announcement {
        text: "hello",
        color: "primary",
    };
    const SHOUTOUT: ChatDelivery<'static> = ChatDelivery::Shoutout {
        target: UserTarget::Id("555"),
    };
    const DEFAULT: SenderPreference = SenderPreference::Default;
    const STREAMER: SenderPreference = SenderPreference::Streamer;
    const BOT_ONLY: SenderPreference = SenderPreference::BotOnly;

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

    fn unauthorized() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)
    }

    fn connected() -> BotStatus {
        BotStatus::Connected {
            login: BOT_LOGIN.to_owned(),
        }
    }

    fn shoutout_to(login: &'static str) -> ChatDelivery<'static> {
        ChatDelivery::Shoutout {
            target: UserTarget::Login(login),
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

    async fn rejecting_bot_chat_token(harness: BotHarness) -> Rig {
        let rig = Rig::over(harness, vec![Ok(sent_body()), Ok(sent_body())]);
        rig.harness.mount("POST", CHAT_PATH, unauthorized()).await;
        rig.harness.mount("POST", "/token", rotated_tokens()).await;
        rig
    }

    mod default_preference {
        use super::*;

        #[derive(Clone, Copy, Debug)]
        enum Unavailable {
            NoBotRow,
            UnreadableBotRow,
            ReauthRequired,
            RejectedAfterRefresh,
            RefreshRejected,
        }

        async fn rig_with(unavailable: Unavailable) -> Rig {
            let harness = match unavailable {
                Unavailable::NoBotRow | Unavailable::UnreadableBotRow => {
                    BotHarness::without_bot_row().await
                }
                _ => BotHarness::connected().await,
            };
            let rig = Rig::over(harness, vec![Ok(sent_body())]);
            match unavailable {
                Unavailable::NoBotRow => {}
                Unavailable::UnreadableBotRow => rig
                    .harness
                    .repo
                    .put(TWITCH_BOT_CREDENTIAL_ID, "{not json".to_owned()),
                Unavailable::ReauthRequired => rig.harness.bot.mark_reauth_required(),
                Unavailable::RejectedAfterRefresh => {
                    rig.harness.mount("POST", CHAT_PATH, unauthorized()).await;
                    rig.harness.mount("POST", "/token", rotated_tokens()).await;
                }
                Unavailable::RefreshRejected => {
                    rig.harness.mount("POST", CHAT_PATH, unauthorized()).await;
                    rig.harness
                        .mount(
                            "POST",
                            "/token",
                            ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
                        )
                        .await;
                }
            }
            rig
        }

        #[tokio::test]
        async fn sends_as_connected_bot_with_bot_token() {
            let rig = connected_rig().await;

            let acting = rig.send(MESSAGE, DEFAULT).await.unwrap();

            let request = &rig.harness.requests_to(CHAT_PATH).await[0];
            assert_eq!(
                (
                    acting,
                    request
                        .headers
                        .get("authorization")
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                    rig.bot_bodies(CHAT_PATH).await[0]["sender_id"].clone(),
                    rig.streamer.call_count(),
                    rig.fallbacks().len()
                ),
                (
                    as_bot(),
                    format!("Bearer {BOT_ACCESS}"),
                    json!(BOT_USER_ID),
                    0,
                    0
                )
            );
        }

        #[tokio::test]
        async fn sends_plain_chat_as_non_moderator_bot() {
            let rig = connected_rig().await;
            with_moderator_lookup(&rig, false).await;

            let acting = rig.send(MESSAGE, DEFAULT).await.unwrap();

            assert_eq!(acting, as_bot());
        }

        #[rstest]
        #[case::no_bot_row(Unavailable::NoBotRow)]
        #[case::unreadable_bot_row(Unavailable::UnreadableBotRow)]
        #[case::reauth_required(Unavailable::ReauthRequired)]
        #[case::rejected_after_refresh(Unavailable::RejectedAfterRefresh)]
        #[case::refresh_rejected(Unavailable::RefreshRejected)]
        #[tokio::test]
        async fn falls_back_to_streamer_when_bot_unavailable(#[case] unavailable: Unavailable) {
            let rig = rig_with(unavailable).await;

            let acting = rig.send(MESSAGE, DEFAULT).await;

            assert_eq!(
                (acting.unwrap(), rig.streamer.call_count()),
                (as_streamer(), 1)
            );
        }

        #[rstest]
        #[case::no_bot_row(Unavailable::NoBotRow, None)]
        #[case::unreadable_bot_row(
            Unavailable::UnreadableBotRow,
            Some(BotUnavailable::StorageFailure)
        )]
        #[case::reauth_required(Unavailable::ReauthRequired, Some(BotUnavailable::ReauthRequired))]
        #[case::rejected_after_refresh(
            Unavailable::RejectedAfterRefresh,
            Some(BotUnavailable::ReauthRequired)
        )]
        #[case::refresh_rejected(
            Unavailable::RefreshRejected,
            Some(BotUnavailable::ReauthRequired)
        )]
        #[tokio::test]
        async fn warns_with_unavailability_reason(
            #[case] unavailable: Unavailable,
            #[case] warned: Option<BotUnavailable>,
        ) {
            let rig = rig_with(unavailable).await;

            rig.send(MESSAGE, DEFAULT).await.unwrap();

            let reasons: Vec<Value> = rig
                .fallbacks()
                .iter()
                .map(|payload| payload["reason"].clone())
                .collect();
            let expected: Vec<Value> = warned
                .iter()
                .map(|reason| Value::String(reason.to_string()))
                .collect();
            assert_eq!(reasons, expected);
        }
    }

    mod streamer_preference {
        use super::*;

        #[tokio::test]
        async fn sends_as_broadcaster_with_bot_connected() {
            let rig = connected_rig().await;

            let acting = rig.send(MESSAGE, STREAMER).await.unwrap();

            assert_eq!(
                (
                    acting,
                    rig.streamer.last_request().body.unwrap()["sender_id"].clone(),
                    rig.harness.requests_to(CHAT_PATH).await.len()
                ),
                (as_streamer(), json!(SELF_USER_ID), 0)
            );
        }
    }

    mod chat_delivery {
        use super::*;

        #[rstest]
        #[tokio::test]
        async fn targets_broadcaster_channel(
            #[values(DEFAULT, STREAMER, BOT_ONLY)] preference: SenderPreference,
            #[values(MESSAGE, REPLY)] delivery: ChatDelivery<'static>,
        ) {
            let rig = connected_rig().await;

            rig.send(delivery, preference).await.unwrap();

            let mut bodies = rig.bot_bodies(CHAT_PATH).await;
            bodies.extend(
                (0..rig.streamer.call_count())
                    .map(|index| rig.streamer.request(index).body.unwrap()),
            );
            assert_eq!(
                bodies
                    .iter()
                    .map(|body| body["broadcaster_id"].clone())
                    .collect::<Vec<_>>(),
                vec![json!(SELF_USER_ID)]
            );
        }
    }

    mod fallback {
        use super::*;

        async fn fallen_back_reply() -> Rig {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
            rig.harness.bot.mark_reauth_required();
            rig.send(REPLY, DEFAULT).await.unwrap();
            rig
        }

        #[tokio::test]
        async fn names_operation_with_reason() {
            let rig = fallen_back_reply().await;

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
        async fn is_published_at_warning_severity() {
            let rig = fallen_back_reply().await;

            let severities: Vec<_> = rig
                .harness
                .bus
                .of_kind(crate::vocabulary::event_kinds::SENDER_FALLBACK)
                .into_iter()
                .map(|event| event.severity)
                .collect();
            assert_eq!(severities, vec![forge_events::EventSeverity::Warning]);
        }
    }

    mod rejected_bot_token {
        use super::*;

        #[rstest]
        #[case::status_synced(BotHarness::connected())]
        #[case::status_unsynced(BotHarness::with_bot_row())]
        #[tokio::test]
        async fn stops_using_bot_on_next_send(
            #[case] harness: impl std::future::Future<Output = BotHarness>,
        ) {
            let rig = rejecting_bot_chat_token(harness.await).await;
            rig.send(MESSAGE, DEFAULT).await.unwrap();
            let chat_attempts = rig.harness.requests_to(CHAT_PATH).await.len();
            let refreshes = rig.harness.requests_to("/token").await.len();

            let second = rig.send(MESSAGE, DEFAULT).await;

            assert_eq!(
                (
                    second.unwrap(),
                    rig.harness.requests_to(CHAT_PATH).await.len(),
                    rig.harness.requests_to("/token").await.len()
                ),
                (as_streamer(), chat_attempts, refreshes)
            );
        }

        #[tokio::test]
        async fn marks_bot_reauth_after_refresh() {
            let rig = rejecting_bot_chat_token(BotHarness::connected().await).await;

            rig.send(MESSAGE, DEFAULT).await.unwrap();

            assert!(matches!(
                rig.harness.bot.current_status(),
                BotStatus::ReauthRequired { .. }
            ));
        }
    }

    mod bot_only {
        use super::*;

        async fn rig_without(reason: BotUnavailable) -> Rig {
            let harness = match reason {
                BotUnavailable::ReauthRequired => {
                    let harness = BotHarness::connected().await;
                    harness.bot.mark_reauth_required();
                    harness
                }
                _ => BotHarness::without_bot_row().await,
            };
            if reason == BotUnavailable::StorageFailure {
                harness
                    .repo
                    .put(TWITCH_BOT_CREDENTIAL_ID, "{not json".to_owned());
            }
            Rig::over(harness, vec![Ok(sent_body())])
        }

        #[rstest]
        #[case::not_connected(BotUnavailable::NotConnected)]
        #[case::reauth_required(BotUnavailable::ReauthRequired)]
        #[case::storage_failure(BotUnavailable::StorageFailure)]
        #[tokio::test]
        async fn fails_without_send_when_bot_unavailable(#[case] expected: BotUnavailable) {
            let rig = rig_without(expected).await;

            let failure = rig.send(MESSAGE, BOT_ONLY).await.unwrap_err();

            assert!(
                matches!(&failure, TwitchError::BotNotConnected(reason) if *reason == expected)
                    && rig.streamer.call_count() == 0
                    && rig.fallbacks().is_empty(),
                "{failure:?}"
            );
        }
    }

    mod bot_refusal {
        use super::*;

        type Expectation = fn(&TwitchError) -> bool;

        fn dropped() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(json!({"data": [{
                "message_id": "",
                "is_sent": false,
                "drop_reason": {"code": "user_banned", "message": "You are banned."}
            }]}))
        }

        fn forbidden() -> ResponseTemplate {
            ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN).set_body_json(json!({
                "error": "Forbidden",
                "status": 403,
                "message": "The sender is banned from this channel."
            }))
        }

        #[rstest]
        #[case::dropped(
            dropped(),
            |f: &TwitchError| matches!(f, TwitchError::MessageDropped { code, .. } if code == "user_banned")
        )]
        #[case::forbidden(
            forbidden(),
            |f: &TwitchError| matches!(f, TwitchError::MessageForbidden(m) if m == "The sender is banned from this channel.")
        )]
        #[case::throttled(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS),
            |f: &TwitchError| matches!(f, TwitchError::RateLimited)
        )]
        #[tokio::test]
        async fn fails_without_fallback_or_resend(
            #[case] response: ResponseTemplate,
            #[case] expected: Expectation,
            #[values(DEFAULT, BOT_ONLY)] preference: SenderPreference,
        ) {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(sent_body())]);
            rig.harness.mount("POST", CHAT_PATH, response).await;

            let failure = rig.send(MESSAGE, preference).await.unwrap_err();

            assert!(expected(&failure), "{failure:?}");
            assert_eq!(
                (
                    rig.streamer.call_count(),
                    rig.harness.requests_to(CHAT_PATH).await.len(),
                    rig.harness.bot.current_status(),
                    rig.fallbacks().len()
                ),
                (0, 1, connected(), 0)
            );
        }
    }

    mod whisper {
        use super::*;

        async fn rig_rejecting_bot(validate_status: u16) -> Rig {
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
                .mount("POST", WHISPER_PATH, unauthorized())
                .await;
            rig.harness.mount("POST", "/token", rotated_tokens()).await;
            rig.harness
                .mount_validate(validate_status, TWITCH_BOT_SCOPES, CLIENT_ID)
                .await;
            rig
        }

        #[rstest]
        #[case::token_valid(200)]
        #[case::validation_inconclusive(503)]
        #[tokio::test]
        async fn is_phone_refusal_without_fallback_when_token_not_invalid(
            #[case] validate_status: u16,
        ) {
            let rig = rig_rejecting_bot(validate_status).await;

            let failure = rig.send(WHISPER, DEFAULT).await.unwrap_err();

            assert!(
                matches!(failure, TwitchError::BotPhoneUnverified),
                "{failure:?}"
            );
            assert_eq!(
                (
                    rig.streamer.call_count(),
                    rig.fallbacks().len(),
                    rig.harness.bot.current_status()
                ),
                (0, 0, connected())
            );
        }

        #[tokio::test]
        async fn falls_back_to_streamer_when_bot_validation_rejects() {
            let rig = rig_rejecting_bot(401).await;

            let acting = rig.send(WHISPER, DEFAULT).await.unwrap();

            assert_eq!(
                (acting, rig.streamer.last_request().path),
                (as_streamer(), WHISPER_PATH)
            );
        }

        #[tokio::test]
        async fn marks_bot_reauth_when_bot_validation_rejects() {
            let rig = rig_rejecting_bot(401).await;

            rig.send(WHISPER, DEFAULT).await.unwrap();

            assert!(matches!(
                rig.harness.bot.current_status(),
                BotStatus::ReauthRequired { .. }
            ));
        }

        #[tokio::test]
        async fn never_falls_back_when_recipient_refuses() {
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

            let failure = rig.send(WHISPER, DEFAULT).await.unwrap_err();

            assert!(
                matches!(failure, TwitchError::RecipientRejectsWhispers)
                    && rig.streamer.call_count() == 0,
                "{failure:?}"
            );
        }
    }

    mod moderator_action {
        use super::*;

        async fn accepting_rig(delivery: &ChatDelivery<'_>) -> Rig {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
            rig.harness
                .mount(
                    "POST",
                    path_of(delivery),
                    ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT),
                )
                .await;
            rig
        }

        async fn forbidden_announcement() -> (Rig, TwitchError) {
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
            let failure = rig.send(ANNOUNCE, DEFAULT).await.unwrap_err();
            (rig, failure)
        }

        #[rstest]
        #[tokio::test]
        async fn acts_as_bot_in_broadcaster_channel_by_default(
            #[values(ANNOUNCE, SHOUTOUT)] delivery: ChatDelivery<'static>,
        ) {
            let rig = accepting_rig(&delivery).await;

            rig.send(delivery, DEFAULT).await.unwrap();

            let query: Vec<(String, String)> = rig.harness.requests_to(path_of(&delivery)).await[0]
                .url
                .query_pairs()
                .into_owned()
                .collect();
            assert!(
                query.contains(&(channel_key(&delivery).to_owned(), SELF_USER_ID.to_owned()))
                    && query.contains(&("moderator_id".to_owned(), BOT_USER_ID.to_owned())),
                "{query:?}"
            );
        }

        #[rstest]
        #[tokio::test]
        async fn acts_as_streamer_in_broadcaster_channel_by_streamer_preference(
            #[values(ANNOUNCE, SHOUTOUT)] delivery: ChatDelivery<'static>,
        ) {
            let rig = accepting_rig(&delivery).await;

            rig.send(delivery, STREAMER).await.unwrap();

            let query = rig.streamer.last_request().query;
            assert!(
                query.contains(&(channel_key(&delivery).to_owned(), SELF_USER_ID.to_owned()))
                    && query.contains(&("moderator_id".to_owned(), SELF_USER_ID.to_owned())),
                "{query:?}"
            );
        }

        #[rstest]
        #[tokio::test]
        async fn fails_without_request_when_bot_not_moderator(
            #[values(DEFAULT, BOT_ONLY)] preference: SenderPreference,
            #[values(ANNOUNCE, SHOUTOUT)] delivery: ChatDelivery<'static>,
        ) {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
            with_moderator_lookup(&rig, false).await;

            let failure = rig.send(delivery, preference).await.unwrap_err();

            assert!(
                matches!(failure, TwitchError::BotNotModerator),
                "{failure:?}"
            );
            assert_eq!(
                (
                    rig.harness.requests_to(path_of(&delivery)).await.len(),
                    rig.streamer.call_count(),
                    rig.fallbacks().len()
                ),
                (0, 0, 0)
            );
        }

        #[tokio::test]
        async fn forbidden_is_permission_denied_without_fallback() {
            let (rig, failure) = forbidden_announcement().await;

            assert!(
                matches!(&failure, TwitchError::PermissionDenied(m) if m.contains("not a moderator"))
                    && rig.streamer.call_count() == 0,
                "{failure:?}"
            );
        }

        #[tokio::test]
        async fn forbidden_rechecks_moderator_status() {
            let (rig, _) = forbidden_announcement().await;

            assert_eq!(
                rig.harness.bot.moderator_status(),
                crate::bot_account::BotModerator::NotModerator
            );
        }

        #[rstest]
        #[case::offline(400, "channel is offline", |f: &TwitchError| matches!(f, TwitchError::SendRefused(_)))]
        #[case::throttled(429, "cooldown", |f: &TwitchError| matches!(f, TwitchError::ModerationThrottled))]
        #[tokio::test]
        async fn refusal_fails_without_fallback_or_resend(
            #[case] status: u16,
            #[case] message: &str,
            #[case] expected: fn(&TwitchError) -> bool,
            #[values(ANNOUNCE, SHOUTOUT)] delivery: ChatDelivery<'static>,
        ) {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
            rig.harness
                .mount(
                    "POST",
                    path_of(&delivery),
                    ResponseTemplate::new(status)
                        .set_body_json(json!({"status": status, "message": message})),
                )
                .await;

            let failure = rig.send(delivery, DEFAULT).await.unwrap_err();

            assert!(expected(&failure), "{failure:?}");
            assert_eq!(
                (
                    rig.streamer.call_count(),
                    rig.harness.requests_to(path_of(&delivery)).await.len(),
                    rig.fallbacks().len()
                ),
                (0, 1, 0)
            );
        }

        #[tokio::test]
        async fn falls_back_to_streamer_when_bot_token_rejected() {
            let rig = Rig::over(BotHarness::connected().await, vec![Ok(Value::Null)]);
            rig.harness
                .mount("POST", ANNOUNCE_PATH, unauthorized())
                .await;
            rig.harness
                .mount(
                    "POST",
                    "/token",
                    ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST),
                )
                .await;

            let acting = rig.send(ANNOUNCE, DEFAULT).await.unwrap();

            assert_eq!(
                (
                    acting,
                    rig.streamer
                        .last_request()
                        .query
                        .contains(&("moderator_id".to_owned(), SELF_USER_ID.to_owned()))
                ),
                (as_streamer(), true)
            );
        }

        #[rstest]
        #[case::no_content(reqwest::StatusCode::NO_CONTENT, Ok(as_streamer()))]
        #[case::forbidden(
            reqwest::StatusCode::FORBIDDEN,
            Err(forge_events::FailedDelivery::NotDelivered)
        )]
        #[case::service_unavailable(
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
            Err(forge_events::FailedDelivery::Unconfirmed)
        )]
        #[tokio::test]
        async fn classes_delivery_by_answer_to_bodyless_request(
            #[case] status: reqwest::StatusCode,
            #[case] expected: Result<ActingSender, forge_events::FailedDelivery>,
            #[values(ANNOUNCE, SHOUTOUT)] delivery: ChatDelivery<'static>,
        ) {
            let server = moderator_server(path_of(&delivery), ResponseTemplate::new(status)).await;

            let delivered = streamer_delivery_on(&server, delivery).await;

            assert_eq!(delivered, expected);
        }
    }

    mod shoutout {
        use super::*;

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

        async fn after_streamer_shoutout() -> Rig {
            let rig = Rig::over(
                BotHarness::connected().await,
                vec![users_fixture("555"), Ok(Value::Null)],
            );
            rig.send(shoutout_to("Target"), STREAMER).await.unwrap();
            rig
        }

        async fn no_further_calls(rig: &Rig) -> bool {
            rig.streamer.call_count() == 2
                && rig.harness.requests_to(SHOUTOUT_PATH).await.is_empty()
                && rig.harness.requests_to("/helix/users").await.is_empty()
        }

        async fn by_login_then_after_channel_window() -> StreamerRig {
            let rig = StreamerRig::over(vec![
                users_fixture("555"),
                Ok(Value::Null),
                users_fixture("777"),
                Ok(Value::Null),
            ]);
            rig.send(shoutout_to("target"), STREAMER).await.unwrap();
            tokio::time::advance(
                crate::cadence::SHOUTOUT_CHANNEL_INTERVAL + std::time::Duration::from_secs(1),
            )
            .await;
            rig
        }

        #[tokio::test]
        async fn refuses_same_target_for_bot_during_target_cooldown() {
            let rig = after_streamer_shoutout().await;

            let as_bot = rig.send(shoutout_to("target"), BOT_ONLY).await;

            assert!(
                cooldown_refusal(&as_bot, crate::cadence::SHOUTOUT_TARGET_INTERVAL)
                    && no_further_calls(&rig).await,
                "{as_bot:?}"
            );
        }

        #[tokio::test]
        async fn refuses_other_target_during_channel_cooldown() {
            let rig = after_streamer_shoutout().await;

            let other_target = rig.send(shoutout_to("other"), STREAMER).await;

            assert!(
                cooldown_refusal(&other_target, crate::cadence::SHOUTOUT_CHANNEL_INTERVAL)
                    && no_further_calls(&rig).await,
                "{other_target:?}"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_login_target_blocked_by_id_after_channel_window() {
            let rig = by_login_then_after_channel_window().await;

            let same_by_id = rig.send(SHOUTOUT, STREAMER).await;

            let target_window_left = crate::cadence::SHOUTOUT_TARGET_INTERVAL
                - crate::cadence::SHOUTOUT_CHANNEL_INTERVAL
                - std::time::Duration::from_secs(1);
            assert!(
                cooldown_refusal(&same_by_id, target_window_left) && rig.streamer.call_count() == 2,
                "{same_by_id:?}"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn admits_other_target_after_channel_window() {
            let rig = by_login_then_after_channel_window().await;

            let other = rig.send(shoutout_to("other"), STREAMER).await;

            assert_eq!(
                (other.unwrap(), rig.streamer.call_count()),
                (as_streamer(), 4)
            );
        }

        #[tokio::test]
        async fn refused_leaves_no_cooldown() {
            let rig = StreamerRig::over(vec![
                Err(TwitchError::Http {
                    status: 400,
                    body: json!({"message": "channel is offline"}).to_string(),
                }),
                Ok(Value::Null),
            ]);
            let refused = rig.send(SHOUTOUT, STREAMER).await;

            let retried = rig.send(SHOUTOUT, STREAMER).await;

            assert!(
                matches!(refused, Err(TwitchError::SendRefused(_))),
                "{refused:?}"
            );
            assert_eq!(
                (retried.unwrap(), rig.streamer.call_count()),
                (as_streamer(), 2)
            );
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
        async fn admits_one_of_two_racing_lookups() {
            let transport = Arc::new(HeldUserLookup::default());
            let senders = streamer_senders(Arc::clone(&transport) as Arc<dyn HelixTransport>);
            let bus = crate::test_support::bot_account::RecordingBus::default();

            let first = senders.deliver(shoutout_to("first"), STREAMER, &bus);
            let second = async {
                transport.entered.notified().await;
                let refused = senders
                    .deliver(shoutout_to("second"), STREAMER, &bus)
                    .await
                    .map_err(|undelivered| undelivered.error);
                transport.release.notify_one();
                refused
            };
            let (first, second) = tokio::join!(first, second);

            assert!(
                matches!(second, Err(TwitchError::ShoutoutCooldown { .. })),
                "{second:?}"
            );
            assert_eq!(
                (
                    first.unwrap(),
                    transport
                        .shoutouts
                        .load(std::sync::atomic::Ordering::SeqCst)
                ),
                (as_streamer(), 1)
            );
        }

        #[tokio::test]
        async fn releases_slot_when_user_lookup_fails() {
            let rig = StreamerRig::over(vec![
                Err(TwitchError::Transport("connection reset".to_owned())),
                users_fixture("555"),
                Ok(Value::Null),
            ]);

            let failed = rig.send(shoutout_to("target"), STREAMER).await;
            let retried = rig.send(shoutout_to("target"), STREAMER).await;

            assert!(failed.is_err());
            assert_eq!(retried.unwrap(), as_streamer());
        }

        #[tokio::test]
        async fn is_not_delivered_when_target_lookup_fails() {
            let server = moderator_server(
                "/helix/users",
                ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE),
            )
            .await;

            let delivered = streamer_delivery_on(&server, shoutout_to("viewer")).await;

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

    mod announcement {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn spaces_back_to_back_sends_by_interval() {
            let rig = StreamerRig::over(vec![Ok(Value::Null), Ok(Value::Null)]);
            let started = tokio::time::Instant::now();

            rig.send(ANNOUNCE, STREAMER).await.unwrap();
            let after_first = started.elapsed();
            rig.send(ANNOUNCE, STREAMER).await.unwrap();

            assert_eq!(
                (after_first, started.elapsed()),
                (
                    std::time::Duration::ZERO,
                    crate::cadence::ANNOUNCEMENT_INTERVAL
                )
            );
        }

        #[tokio::test(start_paused = true)]
        async fn failure_does_not_delay_next() {
            let rig = StreamerRig::over(vec![
                Err(TwitchError::Http {
                    status: 400,
                    body: json!({"message": "channel is offline"}).to_string(),
                }),
                Ok(Value::Null),
            ]);
            let started = tokio::time::Instant::now();

            let failed = rig.send(ANNOUNCE, STREAMER).await;
            rig.send(ANNOUNCE, STREAMER).await.unwrap();

            assert!(
                matches!(failed, Err(TwitchError::SendRefused(_))),
                "{failed:?}"
            );
            assert_eq!(started.elapsed(), std::time::Duration::ZERO);
        }
    }
}
