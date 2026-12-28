mod add_blocked_term;
mod approve_automod_message;
mod ban_user;
mod cancel_prediction;
mod cancel_raid;
mod cancel_redemption;
mod clear_chat;
mod create_marker;
mod create_reward;
mod delete_message;
mod delete_reward;
mod deny_automod_message;
mod end_poll;
mod fields;
mod fulfill_redemption;
mod get_current_goal;
mod guest_star;
mod guest_star_assign_slot;
mod guest_star_end_session;
mod guest_star_invite;
mod guest_star_remove_guest;
mod guest_star_update_slot;
mod lock_prediction;
mod remove_blocked_term;
mod reply_chat;
mod resolve_prediction;
mod reward_toggle;
mod role_grant;
mod run_ad;
mod send_announcement;
mod send_shoutout;
mod send_whisper;
mod set_mode;
mod shield_mode;
mod snooze_ad;
mod start_poll;
mod start_prediction;
mod start_raid;
mod timeout_user;
mod unban_user;
mod update_automod_settings;
mod update_category;
mod update_reward;
mod update_tags;
mod update_title;
mod warn_user;

use std::sync::Arc;

use forge_registry::{RegistryError, SubActionRegistry, SubActionRunner};

use crate::account::broadcaster::BroadcasterSlot;
use crate::account::identity::SelfIdentity;

pub(crate) use end_poll::PollEndStatus;
pub(crate) use fields::ModeToggle;
pub(crate) use run_ad::{AD_LENGTH, AdLength};
pub(crate) use send_announcement::{AnnouncementColor, COLOR as ANNOUNCEMENT_COLOR};
pub(crate) use set_mode::{EMOTE_ONLY, FOLLOWER_MODE_MIN_AGE, SLOW_MODE_WAIT};
pub(crate) use start_poll::POLL_DURATION;
pub(crate) use start_prediction::PREDICTION_WINDOW;
pub(crate) use timeout_user::TIMEOUT_DURATION;

pub(crate) use cancel_raid::CancelRaidRunner;
pub(crate) use reply_chat::ReplyChatRunner;
pub(crate) use send_announcement::SendAnnouncementRunner;
pub(crate) use send_shoutout::SendShoutoutRunner;
pub(crate) use send_whisper::SendWhisperRunner;
pub(crate) use shield_mode::ShieldModeRunner;
pub(crate) use start_raid::StartRaidRunner;

pub(crate) use add_blocked_term::AddBlockedTermRunner;
pub(crate) use approve_automod_message::ApproveAutomodMessageRunner;
pub(crate) use ban_user::BanUserRunner;
pub(crate) use cancel_prediction::CancelPredictionRunner;
pub(crate) use cancel_redemption::CancelRedemptionRunner;
pub(crate) use clear_chat::ClearChatRunner;
pub(crate) use create_marker::CreateMarkerRunner;
pub(crate) use create_reward::CreateRewardRunner;
pub(crate) use delete_message::DeleteMessageRunner;
pub(crate) use delete_reward::DeleteRewardRunner;
pub(crate) use deny_automod_message::DenyAutomodMessageRunner;
pub(crate) use end_poll::EndPollRunner;
pub(crate) use fulfill_redemption::FulfillRedemptionRunner;
pub(crate) use get_current_goal::GetCurrentGoalRunner;
pub(crate) use guest_star_assign_slot::GuestStarAssignSlotRunner;
pub(crate) use guest_star_end_session::GuestStarEndSessionRunner;
pub(crate) use guest_star_invite::GuestStarInviteRunner;
pub(crate) use guest_star_remove_guest::GuestStarRemoveGuestRunner;
pub(crate) use guest_star_update_slot::GuestStarUpdateSlotRunner;
pub(crate) use lock_prediction::LockPredictionRunner;
pub(crate) use remove_blocked_term::RemoveBlockedTermRunner;
pub(crate) use resolve_prediction::ResolvePredictionRunner;
pub(crate) use reward_toggle::RewardToggleRunner;
pub(crate) use role_grant::RoleGrantRunner;
pub(crate) use run_ad::RunAdRunner;
pub(crate) use set_mode::SetModeRunner;
pub(crate) use snooze_ad::SnoozeAdRunner;
pub(crate) use start_poll::StartPollRunner;
pub(crate) use start_prediction::StartPredictionRunner;
pub(crate) use timeout_user::TimeoutUserRunner;
pub(crate) use unban_user::UnbanUserRunner;
pub(crate) use update_automod_settings::UpdateAutomodSettingsRunner;
pub(crate) use update_category::UpdateCategoryRunner;
pub(crate) use update_reward::UpdateRewardRunner;
pub(crate) use update_tags::UpdateTagsRunner;
pub(crate) use update_title::UpdateTitleRunner;
pub(crate) use warn_user::WarnUserRunner;

use crate::bot_account::TwitchBotAccount;
use crate::cadence::CadenceLedger;
use crate::helix::HelixTransport;
use crate::lifecycle::TwitchLifecycle;

type RunnerBuild = fn(Arc<dyn HelixTransport>, Arc<SelfIdentity>) -> Box<dyn SubActionRunner>;

const PLAIN_RUNNERS: &[RunnerBuild] = &[
    |transport, identity| Box::new(DeleteMessageRunner::new(transport, identity)),
    |transport, identity| Box::new(ClearChatRunner::new(transport, identity)),
    |transport, identity| Box::new(SetModeRunner::new(transport, identity)),
    |transport, identity| Box::new(BanUserRunner::new(transport, identity)),
    |transport, identity| Box::new(TimeoutUserRunner::new(transport, identity)),
    |transport, identity| Box::new(UnbanUserRunner::new(transport, identity)),
    |transport, identity| Box::new(WarnUserRunner::new(transport, identity)),
    |transport, identity| Box::new(RoleGrantRunner::add_moderator(transport, identity)),
    |transport, identity| Box::new(RoleGrantRunner::remove_moderator(transport, identity)),
    |transport, identity| Box::new(RoleGrantRunner::add_vip(transport, identity)),
    |transport, identity| Box::new(RoleGrantRunner::remove_vip(transport, identity)),
    |transport, identity| Box::new(UpdateTitleRunner::new(transport, identity)),
    |transport, identity| Box::new(UpdateCategoryRunner::new(transport, identity)),
    |transport, identity| Box::new(UpdateTagsRunner::new(transport, identity)),
    |transport, identity| Box::new(CreateMarkerRunner::new(transport, identity)),
    |transport, identity| Box::new(RunAdRunner::new(transport, identity)),
    |transport, identity| Box::new(SnoozeAdRunner::new(transport, identity)),
    |transport, identity| Box::new(CreateRewardRunner::new(transport, identity)),
    |transport, identity| Box::new(UpdateRewardRunner::new(transport, identity)),
    |transport, identity| Box::new(RewardToggleRunner::enable(transport, identity)),
    |transport, identity| Box::new(RewardToggleRunner::disable(transport, identity)),
    |transport, identity| Box::new(RewardToggleRunner::pause(transport, identity)),
    |transport, identity| Box::new(RewardToggleRunner::resume(transport, identity)),
    |transport, identity| Box::new(DeleteRewardRunner::new(transport, identity)),
    |transport, identity| Box::new(FulfillRedemptionRunner::new(transport, identity)),
    |transport, identity| Box::new(CancelRedemptionRunner::new(transport, identity)),
    |transport, identity| Box::new(StartPollRunner::new(transport, identity)),
    |transport, identity| Box::new(EndPollRunner::new(transport, identity)),
    |transport, identity| Box::new(StartPredictionRunner::new(transport, identity)),
    |transport, identity| Box::new(LockPredictionRunner::new(transport, identity)),
    |transport, identity| Box::new(CancelPredictionRunner::new(transport, identity)),
    |transport, identity| Box::new(ResolvePredictionRunner::new(transport, identity)),
    |transport, identity| Box::new(GetCurrentGoalRunner::new(transport, identity)),
    |transport, identity| Box::new(ApproveAutomodMessageRunner::new(transport, identity)),
    |transport, identity| Box::new(DenyAutomodMessageRunner::new(transport, identity)),
    |transport, identity| Box::new(UpdateAutomodSettingsRunner::new(transport, identity)),
    |transport, identity| Box::new(AddBlockedTermRunner::new(transport, identity)),
    |transport, identity| Box::new(RemoveBlockedTermRunner::new(transport, identity)),
    |transport, identity| Box::new(GuestStarInviteRunner::new(transport, identity)),
    |transport, identity| Box::new(GuestStarAssignSlotRunner::new(transport, identity)),
    |transport, identity| Box::new(GuestStarRemoveGuestRunner::new(transport, identity)),
    |transport, identity| Box::new(GuestStarUpdateSlotRunner::new(transport, identity)),
    |transport, identity| Box::new(GuestStarEndSessionRunner::new(transport, identity)),
];

pub fn register_twitch_sub_actions(
    reg: &mut SubActionRegistry,
    transport: Arc<dyn HelixTransport>,
    broadcaster: Arc<BroadcasterSlot>,
    lifecycle: TwitchLifecycle,
    bot: Option<Arc<TwitchBotAccount>>,
) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::TWITCH_INTEGRATION.id);
    let identity = Arc::new(SelfIdentity::new(broadcaster));
    let cadence = Arc::new(CadenceLedger::default());
    reg.register(Box::new(
        SendAnnouncementRunner::new(Arc::clone(&transport), Arc::clone(&identity))
            .with_bot(bot.clone())
            .with_cadence(Arc::clone(&cadence)),
    ))?;
    reg.register(Box::new(ShieldModeRunner::on(
        Arc::clone(&transport),
        Arc::clone(&identity),
    )))?;
    reg.register(Box::new(ShieldModeRunner::off(
        Arc::clone(&transport),
        Arc::clone(&identity),
    )))?;
    reg.register(Box::new(
        ReplyChatRunner::new(Arc::clone(&transport), Arc::clone(&identity)).with_bot(bot.clone()),
    ))?;
    reg.register(Box::new(
        SendWhisperRunner::new(Arc::clone(&transport), Arc::clone(&identity)).with_bot(bot.clone()),
    ))?;
    reg.register(Box::new(
        SendShoutoutRunner::new(Arc::clone(&transport), Arc::clone(&identity))
            .with_bot(bot.clone())
            .with_cadence(Arc::clone(&cadence)),
    ))?;
    reg.register(Box::new(StartRaidRunner::new(
        Arc::clone(&transport),
        Arc::clone(&identity),
        lifecycle.clone(),
    )))?;
    reg.register(Box::new(CancelRaidRunner::new(
        Arc::clone(&transport),
        Arc::clone(&identity),
        lifecycle,
    )))?;
    for build in PLAIN_RUNNERS {
        reg.register(build(Arc::clone(&transport), Arc::clone(&identity)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::MAX_MESSAGE_LEN;
    use crate::error::TwitchError;
    use crate::test_support::{
        MockTransport, TOKEN_SENTINEL, assert_failed_with_detail, make_ctx, self_broadcaster,
        users_fixture,
    };
    use forge_platform_core::SENDER_FIELD;
    use forge_types::{
        ArgStack, MessageArg, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant,
    };
    use rstest::rstest;

    pub(super) struct Harness {
        pub(super) transport: Arc<MockTransport>,
        registry: SubActionRegistry,
    }

    impl Harness {
        pub(super) fn signed_in(responses: Vec<Result<serde_json::Value, TwitchError>>) -> Self {
            Self::holding(Some(self_broadcaster()), responses)
        }

        pub(super) fn signed_out() -> Self {
            Self::holding(None, Vec::new())
        }

        fn holding(
            broadcaster: Option<crate::account::broadcaster::BroadcasterIdentity>,
            responses: Vec<Result<serde_json::Value, TwitchError>>,
        ) -> Self {
            let transport = Arc::new(MockTransport::returning_sequence(responses));
            let mut registry = SubActionRegistry::new();
            register_twitch_sub_actions(
                &mut registry,
                Arc::clone(&transport) as Arc<dyn HelixTransport>,
                Arc::new(BroadcasterSlot::holding(broadcaster)),
                TwitchLifecycle::new(),
                None,
            )
            .unwrap();
            Self {
                transport,
                registry,
            }
        }

        pub(super) fn runner(&self, id: &str) -> &dyn SubActionRunner {
            self.registry
                .get(id)
                .unwrap_or_else(|| panic!("missing sub-action: {id}"))
        }

        pub(super) async fn execute(
            &self,
            id: &str,
            config: &SubActionConfig,
            args: &ArgStack,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            self.runner(id).execute(config, &make_ctx(args)).await
        }

        pub(super) async fn run(
            &self,
            id: &str,
            config: &SubActionConfig,
            args: &ArgStack,
        ) -> (SubActionOutcome, Option<ArgStack>) {
            let (telemetry, output) = self.execute(id, config, args).await;
            (telemetry.outcome, output)
        }
    }

    pub(super) fn config(pairs: &[(&str, &str)]) -> SubActionConfig {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
            .collect()
    }

    pub(super) fn sorted_query(request: &crate::helix::HelixRequest) -> Vec<(String, String)> {
        let mut query = request.query.clone();
        query.sort();
        query
    }

    fn with_sender(pairs: &[(&str, &str)], sender: Variant) -> SubActionConfig {
        let mut stored = config(pairs);
        stored.insert(SENDER_FIELD.to_owned(), sender);
        stored
    }

    fn http_error(status: u16) -> TwitchError {
        TwitchError::Http {
            status,
            body: format!("refused {TOKEN_SENTINEL}"),
        }
    }

    fn reply_sent() -> Result<serde_json::Value, TwitchError> {
        Ok(serde_json::json!({ "data": [{ "message_id": "m-1", "is_sent": true }] }))
    }

    fn sent_as(telemetry: &SubActionTelemetry) -> Option<serde_json::Value> {
        telemetry
            .produced
            .get(forge_events::SENT_AS_FIELD)
            .map(|json| serde_json::from_str(json).unwrap())
    }

    #[derive(Debug, PartialEq)]
    struct Refusal {
        code: String,
        status: Option<MessageArg>,
        has_detail: bool,
        leaks_secret: bool,
    }

    fn refusal_of(outcome: &SubActionOutcome) -> Option<Refusal> {
        let SubActionOutcome::Failed(forge_types::UserText::Message(message)) = outcome else {
            return None;
        };
        let wire = serde_json::to_string(message).unwrap();
        Some(Refusal {
            code: message.code().to_string(),
            status: message.arg("status").cloned(),
            has_detail: message.detail().is_some(),
            leaks_secret: wire.contains(TOKEN_SENTINEL) || wire.contains("api.twitch.tv"),
        })
    }

    mod helix_refusal {
        use super::*;

        #[tokio::test]
        async fn reports_status_without_secret() {
            let cases: Vec<(&str, SubActionConfig, bool, u16)> = vec![
                (
                    "twitch.automod.add_blocked_term",
                    config(&[("text", "badword")]),
                    false,
                    400,
                ),
                (
                    "twitch.automod.approve_message",
                    config(&[("message_id", "msg77")]),
                    false,
                    403,
                ),
                (
                    "twitch.automod.update_settings",
                    config(&[("overall_level", "1")]),
                    false,
                    500,
                ),
                (
                    "twitch.automod.remove_blocked_term",
                    config(&[("term_id", "bt99")]),
                    false,
                    404,
                ),
                ("twitch.channel.cancel_raid", config(&[]), false, 404),
                (
                    "twitch.channel.create_marker",
                    config(&[("description", "x")]),
                    false,
                    404,
                ),
                (
                    "twitch.channel.run_ad",
                    config(&[("duration_seconds", "60")]),
                    false,
                    401,
                ),
                ("twitch.channel.snooze_ad", config(&[]), false, 429),
                (
                    "twitch.channel.start_raid",
                    config(&[("to_broadcaster_login", "target")]),
                    true,
                    409,
                ),
                (
                    "twitch.channel.update_category",
                    config(&[("category_id", "509658")]),
                    false,
                    400,
                ),
                (
                    "twitch.channel.update_tags",
                    config(&[("tags", "Chill")]),
                    false,
                    403,
                ),
                (
                    "twitch.channel.update_title",
                    config(&[("title", "Live now")]),
                    false,
                    401,
                ),
                (
                    "twitch.channel_points.create_reward",
                    config(&[("title", "My Reward"), ("cost", "500")]),
                    false,
                    400,
                ),
                (
                    "twitch.channel_points.delete_reward",
                    config(&[("reward_id", "rw7")]),
                    false,
                    404,
                ),
                (
                    "twitch.channel_points.enable_reward",
                    config(&[("reward_id", "rw9")]),
                    false,
                    403,
                ),
                (
                    "twitch.channel_points.fulfill_redemption",
                    config(&[("redemption_id", "rd5"), ("reward_id", "rw7")]),
                    false,
                    401,
                ),
                (
                    "twitch.channel_points.update_reward",
                    config(&[("reward_id", "abc"), ("title", "Hi")]),
                    false,
                    400,
                ),
                ("twitch.chat.clear", config(&[]), false, 403),
                (
                    "twitch.chat.delete_message",
                    config(&[("message_id", "abc-123")]),
                    false,
                    403,
                ),
                (
                    "twitch.chat.send_whisper",
                    config(&[("to_user_login", "target"), ("message", "hello")]),
                    true,
                    403,
                ),
                (
                    "twitch.chat.set_mode",
                    config(&[("emote_only", "on")]),
                    false,
                    403,
                ),
                ("twitch.goal.get_current", config(&[]), false, 401),
                (
                    "twitch.guest_star.end_session",
                    config(&[("session_id", "SESSION-END")]),
                    false,
                    404,
                ),
                (
                    "twitch.guest_star.invite",
                    config(&[("session_id", "S"), ("target_user_login", "ghost")]),
                    true,
                    429,
                ),
                (
                    "twitch.guest_star.update_slot",
                    config(&[
                        ("session_id", "SESSION-7"),
                        ("slot_id", "2"),
                        ("audio_enabled", "on"),
                    ]),
                    false,
                    400,
                ),
                (
                    "twitch.moderation.add_moderator",
                    config(&[("target_user_login", "target")]),
                    true,
                    422,
                ),
                (
                    "twitch.moderation.ban_user",
                    config(&[("target_user_login", "target"), ("reason", "spam")]),
                    true,
                    403,
                ),
                (
                    "twitch.moderation.timeout_user",
                    config(&[("target_user_login", "target")]),
                    true,
                    403,
                ),
                (
                    "twitch.moderation.unban_user",
                    config(&[("target_user_login", "target")]),
                    true,
                    404,
                ),
                (
                    "twitch.moderation.warn_user",
                    config(&[("target_user_login", "target"), ("reason", "first strike")]),
                    true,
                    403,
                ),
                (
                    "twitch.poll.end",
                    config(&[("poll_id", "poll-1"), ("status", "terminated")]),
                    false,
                    404,
                ),
                (
                    "twitch.poll.start",
                    config(&[("title", "Best?"), ("choices", "A\nB")]),
                    false,
                    400,
                ),
                (
                    "twitch.prediction.cancel",
                    config(&[("prediction_id", "pr42")]),
                    false,
                    401,
                ),
                (
                    "twitch.automod.deny_message",
                    config(&[("message_id", "msg77")]),
                    false,
                    403,
                ),
                (
                    "twitch.channel_points.cancel_redemption",
                    config(&[("redemption_id", "rd5"), ("reward_id", "rw7")]),
                    false,
                    401,
                ),
                (
                    "twitch.prediction.lock",
                    config(&[("prediction_id", "pr42")]),
                    false,
                    401,
                ),
                (
                    "twitch.prediction.start",
                    config(&[("title", "Win?"), ("outcomes", "Yes\nNo")]),
                    false,
                    400,
                ),
            ];
            let mut observed = Vec::new();
            let mut expected = Vec::new();
            for (id, stored, resolves_login, status) in cases {
                let mut responses = Vec::new();
                if resolves_login {
                    responses.push(users_fixture("555"));
                }
                responses.push(Err(http_error(status)));
                let harness = Harness::signed_in(responses);

                let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

                observed.push((id, refusal_of(&outcome), harness.transport.call_count()));
                expected.push((
                    id,
                    Some(Refusal {
                        code: "twitch.request_refused".to_owned(),
                        status: Some(MessageArg::Int(i64::from(status))),
                        has_detail: false,
                        leaks_secret: false,
                    }),
                    usize::from(resolves_login) + 1,
                ));
            }
            assert_eq!(observed, expected);
        }
    }

    mod chat_delivery_refusal {
        use super::*;

        #[rstest]
        #[case::reply("twitch.chat.reply", config(&[("message", "hello"), ("parent_message_id", "msg-parent-123")]), false, 400, "twitch.request_failed")]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "big news")]), false, 403, "twitch.permission_denied")]
        #[case::send_shoutout("twitch.channel.send_shoutout", config(&[("to_broadcaster_login", "target")]), true, 429, "twitch.request_failed")]
        #[tokio::test]
        async fn reports_status_in_detail(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
            #[case] resolves_login: bool,
            #[case] status: u16,
            #[case] code: &str,
        ) {
            let mut responses = Vec::new();
            if resolves_login {
                responses.push(users_fixture("555"));
            }
            responses.push(Err(http_error(status)));
            let harness = Harness::signed_in(responses);

            let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

            assert_failed_with_detail(&outcome, code, &format!("HTTP {status}"));
        }
    }

    mod blank_required_field {
        use super::*;

        #[tokio::test]
        async fn refused_without_request() {
            let cases: Vec<(&str, &str, SubActionConfig)> = vec![
                (
                    "add_blocked_term",
                    "twitch.automod.add_blocked_term",
                    config(&[("text", "")]),
                ),
                (
                    "approve_message",
                    "twitch.automod.approve_message",
                    config(&[("message_id", "")]),
                ),
                (
                    "remove_blocked_term",
                    "twitch.automod.remove_blocked_term",
                    config(&[("term_id", "")]),
                ),
                (
                    "start_raid",
                    "twitch.channel.start_raid",
                    config(&[("to_broadcaster_login", "")]),
                ),
                (
                    "update_title",
                    "twitch.channel.update_title",
                    config(&[("title", "")]),
                ),
                (
                    "delete_reward",
                    "twitch.channel_points.delete_reward",
                    config(&[("reward_id", "")]),
                ),
                (
                    "enable_reward",
                    "twitch.channel_points.enable_reward",
                    config(&[("reward_id", "")]),
                ),
                (
                    "fulfill_redemption_without_redemption",
                    "twitch.channel_points.fulfill_redemption",
                    config(&[("redemption_id", ""), ("reward_id", "rw7")]),
                ),
                (
                    "fulfill_redemption_without_reward",
                    "twitch.channel_points.fulfill_redemption",
                    config(&[("redemption_id", "rd5"), ("reward_id", "")]),
                ),
                (
                    "update_reward",
                    "twitch.channel_points.update_reward",
                    config(&[("reward_id", ""), ("title", "Hi")]),
                ),
                (
                    "delete_message",
                    "twitch.chat.delete_message",
                    config(&[("message_id", "")]),
                ),
                (
                    "reply_without_message",
                    "twitch.chat.reply",
                    config(&[("message", ""), ("parent_message_id", "p")]),
                ),
                (
                    "reply_without_parent",
                    "twitch.chat.reply",
                    config(&[("message", "hi"), ("parent_message_id", "")]),
                ),
                (
                    "send_announcement",
                    "twitch.chat.send_announcement",
                    config(&[("message", "")]),
                ),
                (
                    "send_whisper",
                    "twitch.chat.send_whisper",
                    config(&[("to_user_login", "target"), ("message", "")]),
                ),
                (
                    "assign_slot",
                    "twitch.guest_star.assign_slot",
                    config(&[
                        ("session_id", "S"),
                        ("target_user_login", "ghost"),
                        ("slot_id", ""),
                    ]),
                ),
                (
                    "end_session",
                    "twitch.guest_star.end_session",
                    config(&[("session_id", "")]),
                ),
                (
                    "invite_without_session",
                    "twitch.guest_star.invite",
                    config(&[("session_id", ""), ("target_user_login", "ghost")]),
                ),
                (
                    "invite_without_login",
                    "twitch.guest_star.invite",
                    config(&[("session_id", "S"), ("target_user_login", "")]),
                ),
                (
                    "remove_guest",
                    "twitch.guest_star.remove_guest",
                    config(&[
                        ("session_id", "S"),
                        ("target_user_login", "ghost"),
                        ("slot_id", ""),
                    ]),
                ),
                (
                    "update_slot_without_session",
                    "twitch.guest_star.update_slot",
                    config(&[
                        ("session_id", ""),
                        ("slot_id", "2"),
                        ("audio_enabled", "on"),
                    ]),
                ),
                (
                    "update_slot_without_slot",
                    "twitch.guest_star.update_slot",
                    config(&[
                        ("session_id", "SESSION-7"),
                        ("slot_id", ""),
                        ("audio_enabled", "on"),
                    ]),
                ),
                (
                    "add_moderator",
                    "twitch.moderation.add_moderator",
                    config(&[("target_user_login", "")]),
                ),
                (
                    "warn_user",
                    "twitch.moderation.warn_user",
                    config(&[("target_user_login", "target"), ("reason", "")]),
                ),
                (
                    "end_poll",
                    "twitch.poll.end",
                    config(&[("poll_id", ""), ("status", "terminated")]),
                ),
                (
                    "lock_prediction",
                    "twitch.prediction.lock",
                    config(&[("prediction_id", "")]),
                ),
                (
                    "resolve_without_prediction",
                    "twitch.prediction.resolve",
                    config(&[("prediction_id", ""), ("winning_outcome_id", "outcome-a")]),
                ),
                (
                    "resolve_without_outcome",
                    "twitch.prediction.resolve",
                    config(&[("prediction_id", "pr42"), ("winning_outcome_id", "")]),
                ),
            ];
            let mut observed = Vec::new();
            let mut expected = Vec::new();
            for (label, id, stored) in cases {
                let harness =
                    Harness::signed_in(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

                let saved = harness.runner(id).validate_config(&stored);
                let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

                observed.push((
                    label,
                    saved.is_err(),
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    harness.transport.call_count(),
                ));
                expected.push((label, true, true, 0));
            }
            assert_eq!(observed, expected);
        }
    }

    mod login_lookup {
        use super::*;

        #[rstest]
        #[case::start_raid("twitch.channel.start_raid", config(&[("to_broadcaster_login", "ghost")]))]
        #[case::send_shoutout("twitch.channel.send_shoutout", config(&[("to_broadcaster_login", "ghost")]))]
        #[case::invite("twitch.guest_star.invite", config(&[("session_id", "S"), ("target_user_login", "ghost")]))]
        #[tokio::test]
        async fn failure_skips_action(#[case] id: &str, #[case] stored: SubActionConfig) {
            let harness = Harness::signed_in(vec![Err(http_error(404))]);

            let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

            assert_eq!(
                (
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    harness.transport.call_count()
                ),
                (true, 1)
            );
        }
    }

    mod signed_out {
        use super::*;

        #[rstest]
        #[case::get_current_goal("twitch.goal.get_current", config(&[]))]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "big news")]))]
        #[case::start_poll("twitch.poll.start", config(&[("title", "Best?"), ("choices", "A\nB")]))]
        #[case::start_prediction("twitch.prediction.start", config(&[("title", "Win?"), ("outcomes", "Yes\nNo")]))]
        #[tokio::test]
        async fn fails_without_request(#[case] id: &str, #[case] stored: SubActionConfig) {
            let harness = Harness::signed_out();

            let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

            assert_eq!(
                (
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    harness.transport.call_count()
                ),
                (true, 0)
            );
        }
    }

    mod missing_row {
        use super::*;

        #[rstest]
        #[case::add_blocked_term("twitch.automod.add_blocked_term", config(&[("text", "badword")]))]
        #[case::create_marker("twitch.channel.create_marker", config(&[("description", "x")]))]
        #[case::create_reward("twitch.channel_points.create_reward", config(&[("title", "My Reward"), ("cost", "500")]))]
        #[case::start_poll("twitch.poll.start", config(&[("title", "Best?"), ("choices", "A\nB")]))]
        #[case::start_prediction("twitch.prediction.start", config(&[("title", "Win?"), ("outcomes", "Yes\nNo")]))]
        #[tokio::test]
        async fn fails_without_output(#[case] id: &str, #[case] stored: SubActionConfig) {
            let harness = Harness::signed_in(vec![Ok(serde_json::json!({ "data": [] }))]);

            let (outcome, output) = harness.run(id, &stored, &ArgStack::new()).await;

            assert_eq!(
                (
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    output.is_none()
                ),
                (true, true)
            );
        }
    }

    mod message_length {
        use super::*;

        fn message_of(chars: usize) -> ArgStack {
            ArgStack::new().set("msg".to_owned(), Variant::String("я".repeat(chars)))
        }

        #[rstest]
        #[case::reply("twitch.chat.reply", config(&[("message", "%msg%"), ("parent_message_id", "parent-id-fixed")]), reply_sent())]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "%msg%")]), Ok(serde_json::Value::Null))]
        #[tokio::test]
        async fn sends_at_limit(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
            #[case] answer: Result<serde_json::Value, TwitchError>,
        ) {
            let harness = Harness::signed_in(vec![answer]);

            let (outcome, _) = harness.run(id, &stored, &message_of(MAX_MESSAGE_LEN)).await;

            assert_eq!(
                (outcome, harness.transport.call_count()),
                (SubActionOutcome::Success, 1)
            );
        }

        #[rstest]
        #[case::reply("twitch.chat.reply", config(&[("message", "%msg%"), ("parent_message_id", "parent-id-fixed")]))]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "%msg%")]))]
        #[tokio::test]
        async fn fails_over_limit_without_request(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
        ) {
            let harness = Harness::signed_in(vec![Ok(serde_json::Value::Null)]);

            let (outcome, _) = harness
                .run(id, &stored, &message_of(MAX_MESSAGE_LEN + 1))
                .await;

            assert_eq!(
                (
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    harness.transport.call_count()
                ),
                (true, 0)
            );
        }
    }

    mod sender {
        use super::*;

        #[rstest]
        #[case::reply("twitch.chat.reply", with_sender(&[("message", "hello"), ("parent_message_id", "parent-1")], Variant::String("moderator".to_owned())))]
        #[case::send_announcement("twitch.chat.send_announcement", with_sender(&[("message", "hello")], Variant::String("mod".to_owned())))]
        #[case::send_shoutout("twitch.channel.send_shoutout", with_sender(&[("to_broadcaster_login", "target")], Variant::Int(0)))]
        #[case::send_whisper("twitch.chat.send_whisper", with_sender(&[("to_user_login", "target"), ("message", "hey")], Variant::Int(2)))]
        #[tokio::test]
        async fn unknown_refused_without_request(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
        ) {
            let harness =
                Harness::signed_in(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

            let saved = harness.runner(id).validate_config(&stored);
            let (outcome, _) = harness.run(id, &stored, &ArgStack::new()).await;

            assert_eq!(
                (
                    saved.is_err(),
                    matches!(outcome, SubActionOutcome::Failed(_)),
                    harness.transport.call_count()
                ),
                (true, true, 0)
            );
        }

        #[rstest]
        #[case::reply("twitch.chat.reply", config(&[("message", "hello"), ("parent_message_id", "parent-1")]), vec![reply_sent()])]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "hello")]), vec![Ok(serde_json::Value::Null)])]
        #[case::send_shoutout("twitch.channel.send_shoutout", config(&[("to_broadcaster_login", "target")]), vec![users_fixture("555"), Ok(serde_json::Value::Null)])]
        #[case::send_whisper("twitch.chat.send_whisper", config(&[("to_user_login", "target"), ("message", "hey")]), vec![users_fixture("555"), Ok(serde_json::Value::Null)])]
        #[tokio::test]
        async fn records_streamer_for_sent_step(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
            #[case] answers: Vec<Result<serde_json::Value, TwitchError>>,
        ) {
            let harness = Harness::signed_in(answers);

            let (telemetry, _) = harness.execute(id, &stored, &ArgStack::new()).await;

            assert_eq!(
                sent_as(&telemetry),
                Some(serde_json::json!({ "role": "streamer", "login": "streamer" }))
            );
        }

        #[rstest]
        #[case::reply("twitch.chat.reply", config(&[("message", "hello"), ("parent_message_id", "parent-1")]))]
        #[case::send_announcement("twitch.chat.send_announcement", config(&[("message", "hello")]))]
        #[tokio::test]
        async fn records_nothing_for_refused_step(
            #[case] id: &str,
            #[case] stored: SubActionConfig,
        ) {
            let harness = Harness::signed_in(vec![Err(http_error(400))]);

            let (telemetry, _) = harness.execute(id, &stored, &ArgStack::new()).await;

            assert_eq!(sent_as(&telemetry), None);
        }
    }
}
