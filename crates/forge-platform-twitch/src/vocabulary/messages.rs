use forge_types::{
    MessageCatalog, MessageCode, MessageRef, UpstreamDetail, UserText, VerbatimText,
};

use crate::subscriptions::SubscriptionFailure;
use crate::vocabulary::PLATFORM_ID;
use crate::vocabulary::RaidDirection;
use crate::vocabulary::labels;

pub const ENDPOINT_SUMMARY: MessageCode = MessageCode::from_static(PLATFORM_ID, "endpoint_summary");
const USER_ID_BADGE: MessageCode = MessageCode::from_static(PLATFORM_ID, "user_id_badge");
const SUBSCRIPTION_INCOMING: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_incoming");
const SUBSCRIPTION_OUTGOING: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_outgoing");
const SUBSCRIPTION_UNAUTHORIZED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_unauthorized");
const SUBSCRIPTION_MISSING_SCOPE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_missing_scope");
const SUBSCRIPTION_ALREADY_EXISTS: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_already_exists");
const SUBSCRIPTION_REFUSED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_refused");
const SUBSCRIPTION_UNREADABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_unreadable");
const SUBSCRIPTION_RATE_LIMITED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_rate_limited");
const SUBSCRIPTION_TRANSPORT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_transport");
const SUBSCRIPTION_CREDENTIALS: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_credentials");
const SUBSCRIPTION_REVOKED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "subscription_revoked");

pub(crate) const REWARD_TITLE_REQUIRED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_title_required");
pub(crate) const REWARD_COLOR_FORMAT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_color_format");
pub(crate) const REWARD_ZERO_OR_MORE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_zero_or_more");
pub(crate) const REWARD_DUPLICATE_TITLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_duplicate_title");
pub(crate) const REWARD_AUTOMOD_REJECTED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_automod_rejected");
pub(crate) const REWARD_SETTINGS_REJECTED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_settings_rejected");
pub(crate) const REWARD_GONE: MessageCode = MessageCode::from_static(PLATFORM_ID, "reward_gone");
pub(crate) const REWARD_REJECTED_PER_VIEWER: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_per_viewer");
pub(crate) const REWARD_REJECTED_PER_STREAM: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_per_stream");
pub(crate) const REWARD_REJECTED_COOLDOWN: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_cooldown");
pub(crate) const REWARD_REJECTED_COLOR: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_color");
pub(crate) const REWARD_REJECTED_PROMPT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_prompt");
pub(crate) const REWARD_REJECTED_COST: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_cost");
pub(crate) const REWARD_REJECTED_TITLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_rejected_title");
pub(crate) const REWARD_UNKNOWN_COLLECTION: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_unknown_collection");
pub(crate) const REWARD_UNKNOWN_TOGGLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "reward_unknown_toggle");
const REWARD_TITLE_MAX: MessageCode = MessageCode::from_static(PLATFORM_ID, "reward_title_max");
const REWARD_PROMPT_MAX: MessageCode = MessageCode::from_static(PLATFORM_ID, "reward_prompt_max");
const REWARD_COST_MIN: MessageCode = MessageCode::from_static(PLATFORM_ID, "reward_cost_min");
const UNKNOWN_OPTION_LIST: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "unknown_option_list");

pub const STORED_SIGN_IN_UNREADABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "stored_sign_in_unreadable");

pub const HEALTH_CHAT: MessageCode = MessageCode::from_static(PLATFORM_ID, "health_chat");
pub const HEALTH_EVENTSUB: MessageCode = MessageCode::from_static(PLATFORM_ID, "health_eventsub");
pub const HEALTH_API_CALLS: MessageCode = MessageCode::from_static(PLATFORM_ID, "health_api_calls");

const HEALTH_CHAT_JOINED: MessageCode = MessageCode::from_static(PLATFORM_ID, "health_chat_joined");
const HEALTH_EVENTSUB_SUBS: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "health_eventsub_subs");
pub const HEALTH_VIEWERS_LIVE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "health_viewers_live");
const HEALTH_VIEWERS_OFFLINE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "health_viewers_offline");

const RATE_LIMITED: MessageCode = MessageCode::from_static(PLATFORM_ID, "rate_limited");
const REAUTH_REQUIRED: MessageCode = MessageCode::from_static(PLATFORM_ID, "reauth_required");
const CREDENTIALS_UNAVAILABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "credentials_unavailable");
const REQUEST_REFUSED: MessageCode = MessageCode::from_static(PLATFORM_ID, "request_refused");
const REQUEST_FAILED: MessageCode = MessageCode::from_static(PLATFORM_ID, "request_failed");
const RESPONSE_UNREADABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "response_unreadable");
const FIELD_REQUIRED: MessageCode = MessageCode::from_static(PLATFORM_ID, "field_required");
const UNRESOLVED_REFERENCE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "unresolved_reference");
const INVALID_HEX_COLOR: MessageCode = MessageCode::from_static(PLATFORM_ID, "invalid_hex_color");
const TARGET_EMPTY: MessageCode = MessageCode::from_static(PLATFORM_ID, "target_empty");
const CATEGORY_EMPTY: MessageCode = MessageCode::from_static(PLATFORM_ID, "category_empty");
const CATEGORY_NOT_FOUND: MessageCode = MessageCode::from_static(PLATFORM_ID, "category_not_found");
const USER_NOT_FOUND: MessageCode = MessageCode::from_static(PLATFORM_ID, "user_not_found");
const EMPTY_RESPONSE: MessageCode = MessageCode::from_static(PLATFORM_ID, "empty_response");
const RESPONSE_FIELD_MISSING: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "response_field_missing");
const MESSAGE_EMPTY: MessageCode = MessageCode::from_static(PLATFORM_ID, "message_empty");
const MESSAGE_TOO_LONG: MessageCode = MessageCode::from_static(PLATFORM_ID, "message_too_long");
const CHAT_NOT_CONNECTED: MessageCode = MessageCode::from_static(PLATFORM_ID, "chat_not_connected");
const BOT_NOT_SIGNED_IN: MessageCode = MessageCode::from_static(PLATFORM_ID, "bot_not_signed_in");
const BOT_REAUTH_REQUIRED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_reauth_required");
const BOT_CREDENTIALS_UNREADABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_credentials_unreadable");
const BOT_PHONE_UNVERIFIED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_phone_unverified");
const BOT_NOT_MODERATOR: MessageCode = MessageCode::from_static(PLATFORM_ID, "bot_not_moderator");
const PERMISSION_DENIED: MessageCode = MessageCode::from_static(PLATFORM_ID, "permission_denied");
const MESSAGE_FORBIDDEN: MessageCode = MessageCode::from_static(PLATFORM_ID, "message_forbidden");
const MESSAGE_DROPPED: MessageCode = MessageCode::from_static(PLATFORM_ID, "message_dropped");
const SHOUTOUT_COOLDOWN: MessageCode = MessageCode::from_static(PLATFORM_ID, "shoutout_cooldown");
const RECIPIENT_EMPTY: MessageCode = MessageCode::from_static(PLATFORM_ID, "recipient_empty");
const RECIPIENT_REJECTS_WHISPERS: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "recipient_rejects_whispers");

pub(crate) const SIGN_IN_DESCRIPTION: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "sign_in_description");
pub(crate) const CREDENTIALS_MISSING: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "credentials_missing");
const SIGN_IN_DENIED: MessageCode = MessageCode::from_static(PLATFORM_ID, "sign_in_denied");
const SIGN_IN_LINK_UNSAFE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "sign_in_link_unsafe");
const BOT_SIGN_IN_SAME_ACCOUNT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_sign_in_same_account");
const BOT_SIGN_IN_DENIED: MessageCode = MessageCode::from_static(PLATFORM_ID, "bot_sign_in_denied");
const BOT_SIGN_IN_EXPIRED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_sign_in_expired");
const BOT_SIGN_IN_FAILED: MessageCode = MessageCode::from_static(PLATFORM_ID, "bot_sign_in_failed");
const BOT_SIGN_OUT_FAILED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_sign_out_failed");
const MODERATOR_CHANGE_NO_BOT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_no_bot");
const MODERATOR_CHANGE_STREAMER_REAUTH: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_streamer_reauth");
const MODERATOR_CHANGE_BOT_BANNED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_bot_banned");
const MODERATOR_CHANGE_BOT_VIP: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_bot_vip");
const MODERATOR_CHANGE_REFUSED: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_refused");
const MODERATOR_CHANGE_UNAVAILABLE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "moderator_change_unavailable");
const BOT_FALLBACK_ACTIVE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "bot_fallback_active");

pub(crate) const CONDITION_ANY_SHARED_CHAT_MESSAGE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_shared_chat_message");
pub(crate) const CONDITION_ANY_PROFILE_CHANGE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_profile_change");
pub(crate) const CONDITION_ANY_REWARD: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_reward");
pub(crate) const CONDITION_ANY_AMOUNT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_amount");
pub(crate) const CONDITION_ANY_STATE: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_state");
pub(crate) const CONDITION_ANY_WHISPER: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_whisper");
pub(crate) const CONDITION_ANY_STATUS: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_any_status");
const CONDITION_REWARD_ID: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_reward_id");
const CONDITION_REWARD: MessageCode = MessageCode::from_static(PLATFORM_ID, "condition_reward");
const CONDITION_STATE: MessageCode = MessageCode::from_static(PLATFORM_ID, "condition_state");
const CONDITION_STATUS: MessageCode = MessageCode::from_static(PLATFORM_ID, "condition_status");
const WHISPER_PATTERN_INVALID: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "whisper_pattern_invalid");
const CONDITION_WHISPER_FROM: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_whisper_from");
const CONDITION_WHISPER_TEXT: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_whisper_text");
const CONDITION_AMOUNT_AT_LEAST: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_amount_at_least");
const CONDITION_BITS_AT_LEAST: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_bits_at_least");
const CONDITION_LEVEL_AT_LEAST: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_level_at_least");
const REWARD_CONDITION_ARG: &str = "reward";
const STATE_CONDITION_ARG: &str = "state";
const STATUS_CONDITION_ARG: &str = "status";
const SENDER_CONDITION_ARG: &str = "sender";
const TEXT_CONDITION_ARG: &str = "text";
const MIN_CONDITION_ARG: &str = "min";
const LEVEL_CONDITION_ARG: &str = "level";

const CONDITION_BITS_BETWEEN: MessageCode =
    MessageCode::from_static(PLATFORM_ID, "condition_bits_between");
const MAX_CONDITION_ARG: &str = "max";

pub const TWITCH_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: PLATFORM_ID,
    codes: &[
        ENDPOINT_SUMMARY,
        USER_ID_BADGE,
        SUBSCRIPTION_INCOMING,
        SUBSCRIPTION_OUTGOING,
        SUBSCRIPTION_UNAUTHORIZED,
        SUBSCRIPTION_MISSING_SCOPE,
        SUBSCRIPTION_ALREADY_EXISTS,
        SUBSCRIPTION_REFUSED,
        SUBSCRIPTION_UNREADABLE,
        SUBSCRIPTION_RATE_LIMITED,
        SUBSCRIPTION_TRANSPORT,
        SUBSCRIPTION_CREDENTIALS,
        SUBSCRIPTION_REVOKED,
        REWARD_TITLE_REQUIRED,
        REWARD_COLOR_FORMAT,
        REWARD_ZERO_OR_MORE,
        REWARD_DUPLICATE_TITLE,
        REWARD_AUTOMOD_REJECTED,
        REWARD_SETTINGS_REJECTED,
        REWARD_GONE,
        REWARD_REJECTED_PER_VIEWER,
        REWARD_REJECTED_PER_STREAM,
        REWARD_REJECTED_COOLDOWN,
        REWARD_REJECTED_COLOR,
        REWARD_REJECTED_PROMPT,
        REWARD_REJECTED_COST,
        REWARD_REJECTED_TITLE,
        REWARD_UNKNOWN_COLLECTION,
        REWARD_UNKNOWN_TOGGLE,
        REWARD_TITLE_MAX,
        REWARD_PROMPT_MAX,
        REWARD_COST_MIN,
        UNKNOWN_OPTION_LIST,
        STORED_SIGN_IN_UNREADABLE,
        HEALTH_CHAT,
        HEALTH_EVENTSUB,
        HEALTH_API_CALLS,
        HEALTH_CHAT_JOINED,
        HEALTH_EVENTSUB_SUBS,
        HEALTH_VIEWERS_LIVE,
        HEALTH_VIEWERS_OFFLINE,
        RATE_LIMITED,
        REAUTH_REQUIRED,
        CREDENTIALS_UNAVAILABLE,
        REQUEST_REFUSED,
        REQUEST_FAILED,
        RESPONSE_UNREADABLE,
        FIELD_REQUIRED,
        UNRESOLVED_REFERENCE,
        INVALID_HEX_COLOR,
        TARGET_EMPTY,
        CATEGORY_EMPTY,
        CATEGORY_NOT_FOUND,
        USER_NOT_FOUND,
        EMPTY_RESPONSE,
        RESPONSE_FIELD_MISSING,
        MESSAGE_EMPTY,
        MESSAGE_TOO_LONG,
        CHAT_NOT_CONNECTED,
        BOT_NOT_SIGNED_IN,
        BOT_REAUTH_REQUIRED,
        BOT_CREDENTIALS_UNREADABLE,
        BOT_PHONE_UNVERIFIED,
        BOT_NOT_MODERATOR,
        PERMISSION_DENIED,
        MESSAGE_FORBIDDEN,
        MESSAGE_DROPPED,
        SHOUTOUT_COOLDOWN,
        RECIPIENT_EMPTY,
        RECIPIENT_REJECTS_WHISPERS,
        SIGN_IN_DESCRIPTION,
        CREDENTIALS_MISSING,
        SIGN_IN_DENIED,
        SIGN_IN_LINK_UNSAFE,
        BOT_SIGN_IN_SAME_ACCOUNT,
        BOT_SIGN_IN_DENIED,
        BOT_SIGN_IN_EXPIRED,
        BOT_SIGN_IN_FAILED,
        BOT_SIGN_OUT_FAILED,
        MODERATOR_CHANGE_NO_BOT,
        MODERATOR_CHANGE_STREAMER_REAUTH,
        MODERATOR_CHANGE_BOT_BANNED,
        MODERATOR_CHANGE_BOT_VIP,
        MODERATOR_CHANGE_REFUSED,
        MODERATOR_CHANGE_UNAVAILABLE,
        BOT_FALLBACK_ACTIVE,
        WHISPER_PATTERN_INVALID,
        CONDITION_ANY_SHARED_CHAT_MESSAGE,
        CONDITION_BITS_BETWEEN,
        CONDITION_ANY_PROFILE_CHANGE,
        CONDITION_ANY_REWARD,
        CONDITION_ANY_AMOUNT,
        CONDITION_ANY_STATE,
        CONDITION_ANY_WHISPER,
        CONDITION_ANY_STATUS,
        CONDITION_REWARD_ID,
        CONDITION_REWARD,
        CONDITION_STATE,
        CONDITION_STATUS,
        CONDITION_WHISPER_FROM,
        CONDITION_WHISPER_TEXT,
        CONDITION_AMOUNT_AT_LEAST,
        CONDITION_BITS_AT_LEAST,
        CONDITION_LEVEL_AT_LEAST,
        labels::AD_120_SECONDS,
        labels::AD_150_SECONDS,
        labels::AD_180_SECONDS,
        labels::AD_30_SECONDS,
        labels::AD_60_SECONDS,
        labels::AD_90_SECONDS,
        labels::AD_COOLDOWN_HINT,
        labels::ADD_MOD,
        labels::ADD_VIP,
        labels::AFFILIATE,
        labels::ANNOUNCEMENT,
        labels::ANNOUNCEMENT_TEXT,
        labels::BACKGROUND_COLOR,
        labels::BAN_USER,
        labels::BLUE,
        labels::CANCEL_POLL,
        labels::CANCEL_RAID,
        labels::CANCEL_REFUND,
        labels::CATEGORY,
        labels::CATEGORY_EXAMPLE,
        labels::CHANNEL,
        labels::CHANNEL_NAME,
        labels::CHANNEL_POINT_REWARDS,
        labels::CHANNEL_POINTS,
        labels::CHANNEL_POINTS_VOTING,
        labels::CHAT,
        labels::CHOICES_ONE_PER_LINE,
        labels::CLEAR_CHAT,
        labels::COLOR,
        labels::CREATE_STREAM_MARKER,
        labels::CREATED_OUTSIDE_FORGE,
        labels::DURATION,
        labels::DURATION_SECONDS,
        labels::EMOTE_ONLY_MODE,
        labels::ENABLED,
        labels::END_POLL_NOW,
        labels::END_SHIELD_MODE,
        labels::EVENTSUB_SUBSCRIPTIONS,
        labels::FOLLOWERS_ONLY_MODE,
        labels::FULFILL_REDEMPTION,
        labels::GLOBAL_COOLDOWN,
        labels::GREEN,
        labels::LOCK_PREDICTION,
        labels::MANAGE_REWARDS,
        labels::MARKER_NOTE,
        labels::MAX_PER_STREAM,
        labels::MAX_PER_VIEWER,
        labels::MESSAGE,
        labels::MIN_ACCOUNT_AGE,
        labels::MODERATION,
        labels::OAUTH_SCOPES,
        labels::OFF,
        labels::ON,
        labels::ONE_CHOICE_PER_LINE,
        labels::ONE_OUTCOME_PER_LINE,
        labels::OPTIONAL,
        labels::ORANGE,
        labels::OUTCOMES_ONE_PER_LINE,
        labels::PARTNER,
        labels::PAUSED,
        labels::QUEUED_REWARD_HINT,
        labels::POLL,
        labels::POLL_QUESTION,
        labels::POLLS,
        labels::PREDICTION,
        labels::PREDICTION_QUESTION,
        labels::PREDICTIONS,
        labels::PRIMARY,
        labels::PROMPT,
        labels::PURPLE,
        labels::QUESTION,
        labels::RAID_TARGET,
        labels::RAIDS_ADS,
        labels::REASON,
        labels::REDEMPTION,
        labels::REJECT_REFUND,
        labels::REMOVE_MOD,
        labels::REMOVE_VIP,
        labels::REQUIRE_VIEWER_INPUT,
        labels::RESOLVE_PAY_OUT,
        labels::RETRY_PENDING,
        labels::REWARD,
        labels::REWARD_COST,
        labels::REWARD_TITLE_PLACEHOLDER,
        labels::RUN_COMMERCIAL,
        labels::SEND_MESSAGE,
        labels::SEND_SHOUTOUT,
        labels::SET_CATEGORY_GAME,
        labels::SHIELD_SCOPE_MISSING,
        labels::SLOW_MODE,
        labels::SNOOZE_NEXT_AD,
        labels::STANDARD,
        labels::START_POLL,
        labels::START_PREDICTION,
        labels::START_RAID,
        labels::START_SHIELD_MODE,
        labels::STREAM_INFO,
        labels::STREAM_TITLE,
        labels::TAGS_COMMA_SEP,
        labels::TAGS_EXAMPLE,
        labels::TIER_LOCKED,
        labels::TIMEOUT_USER,
        labels::TITLE,
        labels::UNBAN_USER,
        labels::UNCHANGED,
        labels::UPDATE_TAGS,
        labels::UPDATE_TITLE,
        labels::USERNAME,
        labels::USERNAME_PLACEHOLDER,
        labels::WAIT_TIME_SECONDS,
        labels::WINDOW_SECONDS,
        labels::WINNING_OUTCOME,
        labels::SUBSCRIPTION_DROPPED,
        labels::BOT_SECTION_TITLE,
        labels::BOT_INTRO,
        labels::BOT_CONNECT,
        labels::BOT_PRIVATE_WINDOW_HINT,
        labels::BOT_SIGNING_IN,
        labels::BOT_NOT_CONNECTED,
        labels::BOT_SIGN_IN_NEEDED,
        labels::BOT_REAUTH_DETAIL,
        labels::BOT_SIGN_IN_AGAIN,
        labels::BOT_DISCONNECT,
        labels::BOT_DISCONNECTING,
        labels::BOT_MAKE_MODERATOR,
        labels::BOT_MAKING_MODERATOR,
        labels::BOT_NOT_MODERATOR_NOTE,
        labels::STREAMER_REAUTHORIZE,
        labels::SENT_AS,
        labels::SENT_AS_BOT,
        labels::SENT_AS_STREAMER,
    ],
    en_ftl: include_str!("../../locales/en/messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/messages.ftl"),
};

const STATUS_ARG: &str = "status";
const FIELD_ARG: &str = "field";
const LIMIT_ARG: &str = "limit";
const CODE_ARG: &str = "code";
const CATEGORY_ARG: &str = "category";
const LOGIN_ARG: &str = "login";
const COUNT_ARG: &str = "count";
const ERROR_ARG: &str = "error";
const REASON_ARG: &str = "reason";

fn detailed(code: MessageCode, detail: &str) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn user_id_badge(user_id: &str) -> MessageRef {
    MessageRef::new(USER_ID_BADGE).with_arg("id", VerbatimText::new(user_id))
}

pub(crate) fn subscription_label(kind: &str, direction: Option<RaidDirection>) -> UserText {
    let code = match direction {
        Some(RaidDirection::Received) => SUBSCRIPTION_INCOMING,
        Some(RaidDirection::Sent) => SUBSCRIPTION_OUTGOING,
        None => return VerbatimText::new(kind).into(),
    };
    MessageRef::new(code)
        .with_arg("kind", VerbatimText::new(kind))
        .into()
}

pub(crate) fn subscription_failure(failure: &SubscriptionFailure) -> MessageRef {
    match failure {
        SubscriptionFailure::Unauthorized => SUBSCRIPTION_UNAUTHORIZED.into(),
        SubscriptionFailure::MissingScope => SUBSCRIPTION_MISSING_SCOPE.into(),
        SubscriptionFailure::AlreadyExists => SUBSCRIPTION_ALREADY_EXISTS.into(),
        SubscriptionFailure::Refused(status) => {
            MessageRef::new(SUBSCRIPTION_REFUSED).with_arg(STATUS_ARG, u32::from(*status))
        }
        SubscriptionFailure::UnreadableResponse => SUBSCRIPTION_UNREADABLE.into(),
        SubscriptionFailure::RateLimited => SUBSCRIPTION_RATE_LIMITED.into(),
        SubscriptionFailure::Transport => SUBSCRIPTION_TRANSPORT.into(),
        SubscriptionFailure::Credentials => SUBSCRIPTION_CREDENTIALS.into(),
        SubscriptionFailure::Revoked(status) => MessageRef::new(SUBSCRIPTION_REVOKED)
            .with_arg(STATUS_ARG, VerbatimText::new(status.as_str())),
    }
}

pub(crate) fn reward_title_max(max: usize) -> MessageRef {
    MessageRef::new(REWARD_TITLE_MAX).with_arg("max", max)
}

pub(crate) fn reward_prompt_max(max: usize) -> MessageRef {
    MessageRef::new(REWARD_PROMPT_MAX).with_arg("max", max)
}

pub(crate) fn reward_cost_min(min: i64) -> MessageRef {
    MessageRef::new(REWARD_COST_MIN).with_arg("min", min)
}

pub(crate) fn unknown_option_list(list: &str) -> MessageRef {
    MessageRef::new(UNKNOWN_OPTION_LIST).with_arg("list", VerbatimText::new(list))
}

fn field(code: MessageCode, name: &str) -> MessageRef {
    MessageRef::new(code).with_arg(FIELD_ARG, VerbatimText::new(name))
}

pub(crate) fn health_chat_joined() -> MessageRef {
    MessageRef::new(HEALTH_CHAT_JOINED)
}

pub(crate) fn health_eventsub_subs(count: usize) -> MessageRef {
    MessageRef::new(HEALTH_EVENTSUB_SUBS).with_arg(COUNT_ARG, count)
}

pub(crate) fn health_viewers_live() -> MessageRef {
    MessageRef::new(HEALTH_VIEWERS_LIVE)
}

pub(crate) fn health_viewers_offline() -> MessageRef {
    MessageRef::new(HEALTH_VIEWERS_OFFLINE)
}

pub(crate) fn rate_limited() -> MessageRef {
    MessageRef::new(RATE_LIMITED)
}

pub(crate) fn reauth_required() -> MessageRef {
    MessageRef::new(REAUTH_REQUIRED)
}

pub(crate) fn credentials_unavailable(detail: &str) -> MessageRef {
    detailed(CREDENTIALS_UNAVAILABLE, detail)
}

pub(crate) fn category_not_found(name: &str) -> MessageRef {
    MessageRef::new(CATEGORY_NOT_FOUND).with_arg(CATEGORY_ARG, VerbatimText::new(name))
}

pub(crate) fn user_not_found(login: &str) -> MessageRef {
    MessageRef::new(USER_NOT_FOUND).with_arg(LOGIN_ARG, VerbatimText::new(login))
}

pub(crate) fn request_refused(status: u16) -> MessageRef {
    MessageRef::new(REQUEST_REFUSED).with_arg(STATUS_ARG, i64::from(status))
}

pub(crate) fn request_failed(detail: &str) -> MessageRef {
    detailed(REQUEST_FAILED, detail)
}

pub(crate) fn response_unreadable(detail: &str) -> MessageRef {
    detailed(RESPONSE_UNREADABLE, detail)
}

pub(crate) fn field_required(name: &str) -> MessageRef {
    field(FIELD_REQUIRED, name)
}

pub(crate) fn unresolved_reference() -> MessageRef {
    MessageRef::new(UNRESOLVED_REFERENCE)
}

pub(crate) fn invalid_hex_color() -> MessageRef {
    MessageRef::new(INVALID_HEX_COLOR)
}

pub(crate) fn target_empty(login_field: &str, id_field: &str) -> MessageRef {
    MessageRef::new(TARGET_EMPTY)
        .with_arg("login", VerbatimText::new(login_field))
        .with_arg("id", VerbatimText::new(id_field))
}

pub(crate) fn category_empty() -> MessageRef {
    MessageRef::new(CATEGORY_EMPTY)
}

pub(crate) fn empty_response() -> MessageRef {
    MessageRef::new(EMPTY_RESPONSE)
}

pub(crate) fn response_field_missing(name: &str) -> MessageRef {
    field(RESPONSE_FIELD_MISSING, name)
}

pub(crate) fn message_empty() -> MessageRef {
    MessageRef::new(MESSAGE_EMPTY)
}

pub(crate) fn message_too_long(limit: usize) -> MessageRef {
    MessageRef::new(MESSAGE_TOO_LONG).with_arg(LIMIT_ARG, limit)
}

pub(crate) fn chat_not_connected() -> MessageRef {
    MessageRef::new(CHAT_NOT_CONNECTED)
}

pub(crate) fn bot_not_signed_in() -> MessageRef {
    MessageRef::new(BOT_NOT_SIGNED_IN)
}

pub(crate) fn bot_reauth_required() -> MessageRef {
    MessageRef::new(BOT_REAUTH_REQUIRED)
}

pub(crate) fn bot_credentials_unreadable() -> MessageRef {
    MessageRef::new(BOT_CREDENTIALS_UNREADABLE)
}

pub(crate) fn bot_phone_unverified() -> MessageRef {
    MessageRef::new(BOT_PHONE_UNVERIFIED)
}

pub(crate) fn bot_not_moderator() -> MessageRef {
    MessageRef::new(BOT_NOT_MODERATOR)
}

pub(crate) fn sign_in_denied() -> MessageRef {
    MessageRef::new(SIGN_IN_DENIED)
}

pub(crate) fn sign_in_link_unsafe() -> MessageRef {
    MessageRef::new(SIGN_IN_LINK_UNSAFE)
}

pub(crate) fn bot_sign_in_same_account() -> MessageRef {
    MessageRef::new(BOT_SIGN_IN_SAME_ACCOUNT)
}

pub(crate) fn bot_sign_in_denied() -> MessageRef {
    MessageRef::new(BOT_SIGN_IN_DENIED)
}

pub(crate) fn bot_sign_in_expired() -> MessageRef {
    MessageRef::new(BOT_SIGN_IN_EXPIRED)
}

pub(crate) fn bot_sign_in_failed(cause: MessageRef) -> MessageRef {
    MessageRef::new(BOT_SIGN_IN_FAILED).with_arg(ERROR_ARG, UserText::from(cause))
}

pub(crate) fn bot_sign_out_failed(cause: MessageRef) -> MessageRef {
    MessageRef::new(BOT_SIGN_OUT_FAILED).with_arg(ERROR_ARG, UserText::from(cause))
}

pub(crate) fn moderator_change_no_bot() -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_NO_BOT)
}

pub(crate) fn moderator_change_streamer_reauth() -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_STREAMER_REAUTH)
}

pub(crate) fn moderator_change_bot_banned() -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_BOT_BANNED)
}

pub(crate) fn moderator_change_bot_vip() -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_BOT_VIP)
}

pub(crate) fn moderator_change_refused(reason: &str) -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_REFUSED).with_arg(REASON_ARG, VerbatimText::new(reason))
}

pub(crate) fn moderator_change_unavailable(reason: UserText) -> MessageRef {
    MessageRef::new(MODERATOR_CHANGE_UNAVAILABLE).with_arg(REASON_ARG, reason)
}

pub(crate) fn bot_fallback_active(streamer_login: &str) -> MessageRef {
    MessageRef::new(BOT_FALLBACK_ACTIVE).with_arg(LOGIN_ARG, VerbatimText::new(streamer_login))
}

pub(crate) fn permission_denied(detail: &str) -> MessageRef {
    detailed(PERMISSION_DENIED, detail)
}

pub(crate) fn message_forbidden(detail: &str) -> MessageRef {
    detailed(MESSAGE_FORBIDDEN, detail)
}

pub(crate) fn message_dropped(code: &str, detail: &str) -> MessageRef {
    detailed(MESSAGE_DROPPED, detail).with_arg(CODE_ARG, VerbatimText::new(code))
}

pub(crate) fn recipient_empty() -> MessageRef {
    MessageRef::new(RECIPIENT_EMPTY)
}

pub(crate) fn recipient_rejects_whispers() -> MessageRef {
    MessageRef::new(RECIPIENT_REJECTS_WHISPERS)
}

pub(crate) fn shoutout_cooldown(retry_after: std::time::Duration) -> MessageRef {
    MessageRef::new(SHOUTOUT_COOLDOWN).with_arg("seconds", retry_after.as_secs())
}

pub(crate) fn condition_reward_id(reward: &str) -> MessageRef {
    MessageRef::new(CONDITION_REWARD_ID).with_arg(REWARD_CONDITION_ARG, VerbatimText::new(reward))
}

pub(crate) fn condition_reward(reward: &str) -> MessageRef {
    MessageRef::new(CONDITION_REWARD).with_arg(REWARD_CONDITION_ARG, VerbatimText::new(reward))
}

pub(crate) fn condition_state(state: &str) -> MessageRef {
    MessageRef::new(CONDITION_STATE).with_arg(STATE_CONDITION_ARG, VerbatimText::new(state))
}

pub(crate) fn condition_status(status: &str) -> MessageRef {
    MessageRef::new(CONDITION_STATUS).with_arg(STATUS_CONDITION_ARG, VerbatimText::new(status))
}

pub(crate) fn whisper_pattern_invalid(cause: &str) -> MessageRef {
    detailed(WHISPER_PATTERN_INVALID, cause)
}

pub(crate) fn condition_whisper_from(sender: &str) -> MessageRef {
    MessageRef::new(CONDITION_WHISPER_FROM)
        .with_arg(SENDER_CONDITION_ARG, VerbatimText::new(sender))
}

pub(crate) fn condition_whisper_text(text: &str) -> MessageRef {
    MessageRef::new(CONDITION_WHISPER_TEXT).with_arg(TEXT_CONDITION_ARG, VerbatimText::new(text))
}

pub(crate) fn condition_amount_at_least(min: i64) -> MessageRef {
    MessageRef::new(CONDITION_AMOUNT_AT_LEAST).with_arg(MIN_CONDITION_ARG, min)
}

pub(crate) fn condition_bits_between(min: i64, max: i64) -> MessageRef {
    MessageRef::new(CONDITION_BITS_BETWEEN)
        .with_arg(MIN_CONDITION_ARG, min)
        .with_arg(MAX_CONDITION_ARG, max)
}

pub(crate) fn condition_bits_at_least(min: i64) -> MessageRef {
    MessageRef::new(CONDITION_BITS_AT_LEAST).with_arg(MIN_CONDITION_ARG, min)
}

pub(crate) fn condition_level_at_least(level: i64) -> MessageRef {
    MessageRef::new(CONDITION_LEVEL_AT_LEAST).with_arg(LEVEL_CONDITION_ARG, level)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_types::MessageArg;

    use super::*;
    use rstest::rstest;

    fn entries(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut current = None;
        for line in source.lines() {
            if let Some((id, _)) = line.split_once(" = ").filter(|_| line.starts_with("msg-")) {
                current = Some(id.trim().to_owned());
                found.entry(id.trim().to_owned()).or_default();
            }
            let Some(id) = &current else { continue };
            let mut rest = line;
            while let Some(at) = rest.find('$') {
                rest = &rest[at + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                found.get_mut(id).unwrap().insert(name);
            }
        }
        found
    }

    fn coded(text: UserText) -> MessageRef {
        match text {
            UserText::Message(message) => message,
            UserText::Verbatim(text) => panic!("expected a coded message, got {text:?}"),
        }
    }

    fn every_subscription_failure() -> Vec<(SubscriptionFailure, MessageCode, Option<MessageArg>)> {
        vec![
            (
                SubscriptionFailure::Unauthorized,
                SUBSCRIPTION_UNAUTHORIZED,
                None,
            ),
            (
                SubscriptionFailure::MissingScope,
                SUBSCRIPTION_MISSING_SCOPE,
                None,
            ),
            (
                SubscriptionFailure::AlreadyExists,
                SUBSCRIPTION_ALREADY_EXISTS,
                None,
            ),
            (
                SubscriptionFailure::Refused(503),
                SUBSCRIPTION_REFUSED,
                Some(MessageArg::from(503_u32)),
            ),
            (
                SubscriptionFailure::UnreadableResponse,
                SUBSCRIPTION_UNREADABLE,
                None,
            ),
            (
                SubscriptionFailure::RateLimited,
                SUBSCRIPTION_RATE_LIMITED,
                None,
            ),
            (SubscriptionFailure::Transport, SUBSCRIPTION_TRANSPORT, None),
            (
                SubscriptionFailure::Credentials,
                SUBSCRIPTION_CREDENTIALS,
                None,
            ),
            (
                SubscriptionFailure::Revoked("user_removed".to_owned()),
                SUBSCRIPTION_REVOKED,
                Some(MessageArg::Verbatim(VerbatimText::new("user_removed"))),
            ),
        ]
    }

    #[rstest]
    #[case::unauthorized(SubscriptionFailure::Unauthorized, SUBSCRIPTION_UNAUTHORIZED, None)]
    #[case::missing_scope(SubscriptionFailure::MissingScope, SUBSCRIPTION_MISSING_SCOPE, None)]
    #[case::already_exists(SubscriptionFailure::AlreadyExists, SUBSCRIPTION_ALREADY_EXISTS, None)]
    #[case::refused(
        SubscriptionFailure::Refused(503),
        SUBSCRIPTION_REFUSED,
        Some(MessageArg::from(503_u32))
    )]
    #[case::unreadable(SubscriptionFailure::UnreadableResponse, SUBSCRIPTION_UNREADABLE, None)]
    #[case::rate_limited(SubscriptionFailure::RateLimited, SUBSCRIPTION_RATE_LIMITED, None)]
    #[case::transport(SubscriptionFailure::Transport, SUBSCRIPTION_TRANSPORT, None)]
    #[case::credentials(SubscriptionFailure::Credentials, SUBSCRIPTION_CREDENTIALS, None)]
    #[case::revoked(
        SubscriptionFailure::Revoked("user_removed".to_owned()),
        SUBSCRIPTION_REVOKED,
        Some(MessageArg::Verbatim(VerbatimText::new("user_removed")))
    )]
    fn subscription_failure_maps_to_own_code_with_only_its_status(
        #[case] failure: SubscriptionFailure,
        #[case] code: MessageCode,
        #[case] status: Option<MessageArg>,
    ) {
        let message = subscription_failure(&failure);

        assert_eq!(
            (message.code(), message.arg(STATUS_ARG)),
            (&code, status.as_ref())
        );
    }

    mod subscription_label {
        use super::*;

        #[test]
        fn leaves_non_raid_topic_verbatim() {
            assert_eq!(
                subscription_label("channel.follow", None),
                UserText::from(VerbatimText::new("channel.follow"))
            );
        }

        #[rstest]
        #[case::received(RaidDirection::Received, SUBSCRIPTION_INCOMING)]
        #[case::sent(RaidDirection::Sent, SUBSCRIPTION_OUTGOING)]
        fn codes_raid_direction_naming_topic(
            #[case] direction: RaidDirection,
            #[case] code: MessageCode,
        ) {
            let label = coded(subscription_label("channel.raid", Some(direction)));

            assert_eq!(
                (label.code(), label.arg("kind")),
                (
                    &code,
                    Some(&MessageArg::Verbatim(VerbatimText::new("channel.raid")))
                )
            );
        }
    }

    fn every_constructor() -> Vec<MessageRef> {
        let mut all = vec![
            MessageRef::new(ENDPOINT_SUMMARY),
            bot_fallback_active("streamer"),
            user_id_badge("1"),
            coded(subscription_label("k", Some(RaidDirection::Received))),
            coded(subscription_label("k", Some(RaidDirection::Sent))),
            MessageRef::new(REWARD_TITLE_REQUIRED),
            MessageRef::new(REWARD_COLOR_FORMAT),
            MessageRef::new(REWARD_ZERO_OR_MORE),
            MessageRef::new(REWARD_DUPLICATE_TITLE),
            MessageRef::new(REWARD_AUTOMOD_REJECTED),
            MessageRef::new(REWARD_SETTINGS_REJECTED),
            MessageRef::new(REWARD_GONE),
            MessageRef::new(REWARD_REJECTED_PER_VIEWER),
            MessageRef::new(REWARD_REJECTED_PER_STREAM),
            MessageRef::new(REWARD_REJECTED_COOLDOWN),
            MessageRef::new(REWARD_REJECTED_COLOR),
            MessageRef::new(REWARD_REJECTED_PROMPT),
            MessageRef::new(REWARD_REJECTED_COST),
            MessageRef::new(REWARD_REJECTED_TITLE),
            MessageRef::new(REWARD_UNKNOWN_COLLECTION),
            MessageRef::new(REWARD_UNKNOWN_TOGGLE),
            reward_title_max(45),
            reward_prompt_max(200),
            reward_cost_min(1),
            unknown_option_list("l"),
        ];
        all.extend(
            every_subscription_failure()
                .iter()
                .map(|(failure, ..)| subscription_failure(failure)),
        );
        all.extend(constructors_before_the_typed_failures());
        all
    }

    fn constructors_before_the_typed_failures() -> Vec<MessageRef> {
        vec![
            rate_limited(),
            reauth_required(),
            credentials_unavailable("d"),
            user_not_found("ghost"),
            request_refused(403),
            request_failed("d"),
            response_unreadable("d"),
            field_required("f"),
            unresolved_reference(),
            invalid_hex_color(),
            target_empty("l", "i"),
            category_empty(),
            category_not_found("c"),
            empty_response(),
            response_field_missing("f"),
            message_empty(),
            message_too_long(500),
            chat_not_connected(),
            bot_not_signed_in(),
            bot_reauth_required(),
            bot_credentials_unreadable(),
            bot_phone_unverified(),
            bot_not_moderator(),
            sign_in_denied(),
            sign_in_link_unsafe(),
            bot_sign_in_same_account(),
            bot_sign_in_denied(),
            bot_sign_in_expired(),
            bot_sign_in_failed(request_failed("d")),
            bot_sign_out_failed(request_failed("d")),
            moderator_change_no_bot(),
            moderator_change_streamer_reauth(),
            moderator_change_bot_banned(),
            moderator_change_bot_vip(),
            moderator_change_refused("r"),
            moderator_change_unavailable(VerbatimText::new("r").into()),
            permission_denied("d"),
            message_forbidden("d"),
            message_dropped("c", "d"),
            recipient_empty(),
            recipient_rejects_whispers(),
            whisper_pattern_invalid("d"),
            shoutout_cooldown(std::time::Duration::from_secs(30)),
            health_chat_joined(),
            health_eventsub_subs(3),
            health_viewers_live(),
            health_viewers_offline(),
            MessageRef::new(CONDITION_ANY_SHARED_CHAT_MESSAGE),
            MessageRef::new(CONDITION_ANY_PROFILE_CHANGE),
            MessageRef::new(CONDITION_ANY_REWARD),
            MessageRef::new(CONDITION_ANY_AMOUNT),
            MessageRef::new(CONDITION_ANY_STATE),
            MessageRef::new(CONDITION_ANY_WHISPER),
            MessageRef::new(CONDITION_ANY_STATUS),
            condition_reward_id("r"),
            condition_reward("r"),
            condition_state("s"),
            condition_status("fulfilled"),
            condition_whisper_from("u"),
            condition_whisper_text("t"),
            condition_amount_at_least(1),
            condition_bits_between(1, 2),
            condition_bits_at_least(1),
            condition_level_at_least(1),
        ]
    }

    #[test]
    fn constructor_codes_are_catalogued_with_localized_variables() {
        let en = entries(TWITCH_MESSAGES.en_ftl);
        let uk = entries(TWITCH_MESSAGES.uk_ftl);
        for message in every_constructor() {
            let code = message.code();
            assert!(
                TWITCH_MESSAGES.codes.contains(code),
                "{code} not catalogued"
            );
            let passed: BTreeSet<String> = message.args().map(|(n, _)| n.to_owned()).collect();
            for (language, ftl) in [("en", &en), ("uk", &uk)] {
                let used = ftl
                    .get(&code.ftl_key())
                    .unwrap_or_else(|| panic!("{code} missing in {language}"));
                assert_eq!(used, &passed, "{code} variables in {language}");
            }
        }
    }

    #[test]
    fn catalogued_codes_come_from_constructor_or_label() {
        let produced: Vec<MessageCode> = every_constructor()
            .iter()
            .map(|m| m.code().clone())
            .collect();
        let unconstructed = [
            HEALTH_CHAT,
            HEALTH_EVENTSUB,
            HEALTH_API_CALLS,
            STORED_SIGN_IN_UNREADABLE,
            SIGN_IN_DESCRIPTION,
            CREDENTIALS_MISSING,
        ];
        for code in TWITCH_MESSAGES.codes {
            assert!(
                produced.contains(code)
                    || unconstructed.contains(code)
                    || code.name().starts_with("label_"),
                "{code} has no constructor in the table"
            );
        }
    }

    #[test]
    fn ukrainian_mirrors_english_messages_with_variables() {
        assert_eq!(
            entries(TWITCH_MESSAGES.en_ftl),
            entries(TWITCH_MESSAGES.uk_ftl)
        );
    }

    #[test]
    fn request_refused_carries_status_without_detail() {
        let refused = request_refused(429);

        assert_eq!(
            refused.arg("status"),
            Some(&forge_types::MessageArg::Int(429))
        );
        assert!(refused.detail().is_none());
    }
}
