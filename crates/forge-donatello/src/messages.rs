use forge_platform_core::{PollPhaseCodes, PollVocabulary};
use forge_types::{MessageCatalog, MessageCode};

const INTEGRATION_ID: &str = "donatello";

pub(crate) const HEALTH_LAST_POLL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_poll");
pub(crate) const HEALTH_LAST_ERROR: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_error");
pub(crate) const HEALTH_LAST_DONATION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_donation");
pub(crate) const HEALTH_POLL_INTERVAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_poll_interval");
pub(crate) const HEALTH_TIME: MessageCode = MessageCode::from_static(INTEGRATION_ID, "health_time");
pub(crate) const PHASE_PAUSED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_paused");
pub(crate) const PHASE_AWAITING_TOKEN: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_awaiting_token");
pub(crate) const PHASE_STARTING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_starting");
pub(crate) const PHASE_POLLING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_polling");
pub(crate) const PHASE_RETRYING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_retrying");
pub(crate) const PHASE_ACTION_REQUIRED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "phase_action_required");
pub(crate) const FAILURE_NONE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_none");
pub(crate) const FAILURE_MISSING_TOKEN: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_missing_token");
pub(crate) const FAILURE_TOKEN_REJECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_token_rejected");
pub(crate) const FAILURE_TOKEN_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_token_unreadable");
pub(crate) const FAILURE_RATE_LIMITED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_rate_limited");
pub(crate) const FAILURE_NETWORK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_network");
pub(crate) const FAILURE_SERVER_ERROR: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_server_error");
pub(crate) const FAILURE_MALFORMED_RESPONSE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_malformed_response");
pub(crate) const FAILURE_INVALID_DONATION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_invalid_donation");
pub(crate) const FAILURE_LOCAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_local");
pub(crate) const FAILURE_PROFILE_INCOMPLETE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_profile_incomplete");

pub(crate) const LABEL_ACCOUNT_TITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_account_title");
pub(crate) const LABEL_NICKNAME: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_nickname");
pub(crate) const LABEL_PAGE: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_page");
pub(crate) const LABEL_STATUS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_status");
pub(crate) const LABEL_POLL_INTERVAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_poll_interval");
pub(crate) const LABEL_POLL_INTERVAL_VALUE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_poll_interval_value");
pub(crate) const LABEL_BANNER_PROFILE_INCOMPLETE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_profile_incomplete");
pub(crate) const LABEL_BANNER_TOKEN_REJECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_rejected");
pub(crate) const LABEL_BANNER_TOKEN_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_unreadable");
pub(crate) const LABEL_BANNER_TOKEN_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_missing");

pub(crate) const SETUP_TOKEN_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_label");
pub(crate) const SETUP_TOKEN_PLACEHOLDER: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_placeholder");
pub(crate) const SETUP_TOKEN_PAGE_LINK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_page_link");
pub(crate) const SETUP_POLL_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_poll_label");
pub(crate) const SETUP_POLL_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_poll_hint");
pub(crate) const SETUP_SUBTITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_subtitle");
pub(crate) const SETUP_TOKEN_WORKS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_works");
pub(crate) const SETUP_TOKEN_WORKS_AS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_works_as");
pub(crate) const SETUP_TOKEN_SAVED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_saved");
pub(crate) const SETUP_TOKEN_SAVED_AS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_saved_as");
pub(crate) const SETUP_PROBLEM_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_missing");
pub(crate) const SETUP_PROBLEM_MALFORMED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_malformed");
pub(crate) const SETUP_PROBLEM_REJECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_rejected");
pub(crate) const SETUP_PROBLEM_PROFILE_INCOMPLETE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_profile_incomplete");
pub(crate) const SETUP_PROBLEM_COOLING_DOWN: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_cooling_down");
pub(crate) const SETUP_PROBLEM_COOLING_DOWN_SOON: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_cooling_down_soon");
pub(crate) const SETUP_PROBLEM_UNREACHABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_unreachable");
pub(crate) const SETUP_PROBLEM_SERVICE_ERROR: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_service_error");
pub(crate) const SETUP_PROBLEM_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_unreadable");
pub(crate) const SETUP_PROBLEM_STORAGE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_storage");
pub(crate) const SETUP_PROBLEM_LOCAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_local");

pub(crate) const POLL_VOCABULARY: PollVocabulary = PollVocabulary {
    health_last_poll: HEALTH_LAST_POLL,
    health_last_error: HEALTH_LAST_ERROR,
    health_last_donation: HEALTH_LAST_DONATION,
    health_time: HEALTH_TIME,
    failure_none: FAILURE_NONE,
    phases: PollPhaseCodes {
        paused: PHASE_PAUSED,
        awaiting_token: PHASE_AWAITING_TOKEN,
        starting: PHASE_STARTING,
        polling: PHASE_POLLING,
        retrying: PHASE_RETRYING,
        action_required: PHASE_ACTION_REQUIRED,
    },
};

pub const DONATELLO_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: INTEGRATION_ID,
    codes: &[
        HEALTH_LAST_POLL,
        HEALTH_LAST_ERROR,
        HEALTH_LAST_DONATION,
        HEALTH_POLL_INTERVAL,
        HEALTH_TIME,
        PHASE_PAUSED,
        PHASE_AWAITING_TOKEN,
        PHASE_STARTING,
        PHASE_POLLING,
        PHASE_RETRYING,
        PHASE_ACTION_REQUIRED,
        FAILURE_NONE,
        FAILURE_MISSING_TOKEN,
        FAILURE_TOKEN_REJECTED,
        FAILURE_TOKEN_UNREADABLE,
        FAILURE_RATE_LIMITED,
        FAILURE_NETWORK,
        FAILURE_SERVER_ERROR,
        FAILURE_MALFORMED_RESPONSE,
        FAILURE_INVALID_DONATION,
        FAILURE_LOCAL,
        FAILURE_PROFILE_INCOMPLETE,
        LABEL_ACCOUNT_TITLE,
        LABEL_NICKNAME,
        LABEL_PAGE,
        LABEL_STATUS,
        LABEL_POLL_INTERVAL,
        LABEL_POLL_INTERVAL_VALUE,
        LABEL_BANNER_PROFILE_INCOMPLETE,
        LABEL_BANNER_TOKEN_REJECTED,
        LABEL_BANNER_TOKEN_UNREADABLE,
        LABEL_BANNER_TOKEN_MISSING,
        SETUP_TOKEN_LABEL,
        SETUP_TOKEN_PLACEHOLDER,
        SETUP_TOKEN_PAGE_LINK,
        SETUP_POLL_LABEL,
        SETUP_POLL_HINT,
        SETUP_SUBTITLE,
        SETUP_TOKEN_WORKS,
        SETUP_TOKEN_WORKS_AS,
        SETUP_TOKEN_SAVED,
        SETUP_TOKEN_SAVED_AS,
        SETUP_PROBLEM_MISSING,
        SETUP_PROBLEM_MALFORMED,
        SETUP_PROBLEM_REJECTED,
        SETUP_PROBLEM_PROFILE_INCOMPLETE,
        SETUP_PROBLEM_COOLING_DOWN,
        SETUP_PROBLEM_COOLING_DOWN_SOON,
        SETUP_PROBLEM_UNREACHABLE,
        SETUP_PROBLEM_SERVICE_ERROR,
        SETUP_PROBLEM_UNREADABLE,
        SETUP_PROBLEM_STORAGE,
        SETUP_PROBLEM_LOCAL,
    ],
    en_ftl: include_str!("../locales/en/messages.ftl"),
    uk_ftl: include_str!("../locales/uk/messages.ftl"),
};
