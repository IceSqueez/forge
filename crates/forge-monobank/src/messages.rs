use forge_platform_core::{PollPhaseCodes, PollVocabulary};
use forge_types::{MessageCatalog, MessageCode};

const INTEGRATION_ID: &str = "monobank";

pub(crate) const HEALTH_LAST_POLL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_poll");
pub(crate) const HEALTH_LAST_ERROR: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_error");
pub(crate) const HEALTH_LAST_DONATION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_last_donation");
pub(crate) const HEALTH_JAR: MessageCode = MessageCode::from_static(INTEGRATION_ID, "health_jar");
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
pub(crate) const FAILURE_JAR_NOT_SELECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_jar_not_selected");
pub(crate) const FAILURE_JAR_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "failure_jar_missing");

pub(crate) const LABEL_JAR_TITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_jar_title");
pub(crate) const LABEL_JAR: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_jar");
pub(crate) const LABEL_CURRENCY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_currency");
pub(crate) const LABEL_GOAL: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_goal");
pub(crate) const LABEL_STATUS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_status");
pub(crate) const LABEL_TOKEN_ACCESS_TITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_token_access_title");
pub(crate) const LABEL_TOKEN_ACCESS_BODY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_token_access_body");
pub(crate) const LABEL_BANNER_TOKEN_REJECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_rejected");
pub(crate) const LABEL_BANNER_TOKEN_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_unreadable");
pub(crate) const LABEL_BANNER_JAR_NOT_SELECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_jar_not_selected");
pub(crate) const LABEL_BANNER_JAR_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_jar_missing");
pub(crate) const LABEL_BANNER_TOKEN_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_banner_token_missing");

pub(crate) const SETUP_TOKEN_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_label");
pub(crate) const SETUP_TOKEN_PLACEHOLDER: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_placeholder");
pub(crate) const SETUP_TOKEN_PAGE_LINK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_token_page_link");
pub(crate) const SETUP_JAR_SAVED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_saved");
pub(crate) const SETUP_JAR_NONE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_none");
pub(crate) const SETUP_JAR_UNTITLED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_untitled");
pub(crate) const SETUP_JAR_GOAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_goal");
pub(crate) const SETUP_SUBTITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_subtitle");
pub(crate) const SETUP_JAR_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_label");
pub(crate) const SETUP_JAR_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_hint");
pub(crate) const SETUP_JAR_LOAD: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_load");
pub(crate) const SETUP_JAR_LOADING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_loading");
pub(crate) const SETUP_JAR_USE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_jar_use");
pub(crate) const SETUP_FORGET_BODY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_body");
pub(crate) const SETUP_PROBLEM_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_missing");
pub(crate) const SETUP_PROBLEM_MALFORMED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_malformed");
pub(crate) const SETUP_PROBLEM_REJECTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_rejected");
pub(crate) const SETUP_PROBLEM_NO_JAR: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_no_jar");
pub(crate) const SETUP_PROBLEM_JAR_NOT_FOUND: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_jar_not_found");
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

pub const MONOBANK_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: INTEGRATION_ID,
    codes: &[
        HEALTH_LAST_POLL,
        HEALTH_LAST_ERROR,
        HEALTH_LAST_DONATION,
        HEALTH_JAR,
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
        FAILURE_JAR_NOT_SELECTED,
        FAILURE_JAR_MISSING,
        LABEL_JAR_TITLE,
        LABEL_JAR,
        LABEL_CURRENCY,
        LABEL_GOAL,
        LABEL_STATUS,
        LABEL_TOKEN_ACCESS_TITLE,
        LABEL_TOKEN_ACCESS_BODY,
        LABEL_BANNER_TOKEN_REJECTED,
        LABEL_BANNER_TOKEN_UNREADABLE,
        LABEL_BANNER_JAR_NOT_SELECTED,
        LABEL_BANNER_JAR_MISSING,
        LABEL_BANNER_TOKEN_MISSING,
        SETUP_TOKEN_LABEL,
        SETUP_TOKEN_PLACEHOLDER,
        SETUP_TOKEN_PAGE_LINK,
        SETUP_JAR_SAVED,
        SETUP_JAR_NONE,
        SETUP_JAR_UNTITLED,
        SETUP_JAR_GOAL,
        SETUP_SUBTITLE,
        SETUP_JAR_LABEL,
        SETUP_JAR_HINT,
        SETUP_JAR_LOAD,
        SETUP_JAR_LOADING,
        SETUP_JAR_USE,
        SETUP_FORGET_BODY,
        SETUP_PROBLEM_MISSING,
        SETUP_PROBLEM_MALFORMED,
        SETUP_PROBLEM_REJECTED,
        SETUP_PROBLEM_NO_JAR,
        SETUP_PROBLEM_JAR_NOT_FOUND,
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
