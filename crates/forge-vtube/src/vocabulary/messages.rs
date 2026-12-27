use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail, VerbatimText};

use crate::vocabulary::labels;
use crate::vocabulary::{INTEGRATION_ID, VTubeDisconnectReason};

const CONNECT_REFUSED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "connect_refused");
const UNREACHABLE: MessageCode = MessageCode::from_static(INTEGRATION_ID, "unreachable");
const CONNECT_FAILED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "connect_failed");
const TOKEN_REJECTED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "token_rejected");
const ACCESS_DENIED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "access_denied");
const APPROVAL_TIMEOUT: MessageCode = MessageCode::from_static(INTEGRATION_ID, "approval_timeout");
const AUTH_FAILED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "auth_failed");
const SUBSCRIBE_FAILED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "subscribe_failed");
const CONNECTION_LOST: MessageCode = MessageCode::from_static(INTEGRATION_ID, "connection_lost");
const ATTEMPT_TIMED_OUT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "attempt_timed_out");
const UNRESPONSIVE: MessageCode = MessageCode::from_static(INTEGRATION_ID, "unresponsive");
const NOT_CONNECTED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "not_connected");
const API_DISABLED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "api_disabled");
const REQUEST_FAILED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "request_failed");
const REQUEST_REJECTED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "request_rejected");
const REQUEST_TIMED_OUT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "request_timed_out");
const PAYLOAD_INVALID: MessageCode = MessageCode::from_static(INTEGRATION_ID, "payload_invalid");
const ITEM_INSTANCE_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "item_instance_missing");

const HEALTH_MODEL_NOT_LOADED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_model_not_loaded");
const HEALTH_MODEL_PARAMETERS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_model_parameters");
const HEALTH_EXPRESSIONS_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_expressions_hint");
const HEALTH_ITEMS_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_items_hint");
const HEALTH_TRACKING_FACE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_tracking_face");
const HEALTH_TRACKING_OFF: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_tracking_off");

const ERROR_ID_ARG: &str = "error_id";
const COUNT_ARG: &str = "count";
const PORT_ARG: &str = "port";

pub const HEALTH_MODEL: MessageCode = MessageCode::from_static(INTEGRATION_ID, "health_model");
pub const HEALTH_EXPRESSIONS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_expressions");
pub const HEALTH_ITEMS: MessageCode = MessageCode::from_static(INTEGRATION_ID, "health_items");
pub const HEALTH_TRACKING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_tracking");

pub(crate) const CONDITION_ANY_MODEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_any_model");
pub(crate) const CONDITION_ANY_ITEM: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_any_item");
pub(crate) const CONDITION_ANY_EXPRESSION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_any_expression");
pub(crate) const CONDITION_FACE_FOUND: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_face_found");
pub(crate) const CONDITION_FACE_LOST: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_face_lost");
pub(crate) const CONDITION_ANY_HOTKEY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_any_hotkey");
pub(crate) const SETUP_FORGET_ACTION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_action");
pub(crate) const SETUP_FORGET_TITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_title");
pub(crate) const SETUP_FORGET_BODY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_body");
pub(crate) const SETUP_FORGET_DONE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_done");
pub(crate) const SETUP_FORGET_FAILED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_forget_failed");
pub(crate) const SETUP_SUBTITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_subtitle");
pub(crate) const SETUP_GUIDE_INTRO: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_guide_intro");
pub(crate) const SETUP_STEP_OPEN_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_open_prefix");
pub(crate) const SETUP_STEP_OPEN_PATH: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_open_path");
pub(crate) const SETUP_STEP_ENABLE_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_enable_prefix");
pub(crate) const SETUP_STEP_ENABLE_OPTION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_enable_option");
pub(crate) const SETUP_STEP_PORT_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_port_prefix");
pub(crate) const SETUP_STEP_PORT_FIELD: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_port_field");
pub(crate) const SETUP_STEP_PORT_DEFAULT_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_port_default_prefix");
const SETUP_STEP_PORT_DEFAULT_VALUE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_port_default_value");
pub(crate) const SETUP_STEP_APPROVE_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_approve_prefix");
pub(crate) const SETUP_STEP_APPROVE_BUTTON: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_approve_button");
pub(crate) const SETUP_STEP_APPROVE_SUFFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_step_approve_suffix");
pub(crate) const SETUP_PLUGIN_NAME_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_plugin_name_label");
pub(crate) const SETUP_FIRST_ATTEMPT_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_first_attempt_hint");
pub(crate) const SETUP_HOST_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_host_label");
pub(crate) const SETUP_PORT_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_port_label");
pub(crate) const SETUP_AUTO_RECONNECT_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_auto_reconnect_label");
pub(crate) const SETUP_AUTO_RECONNECT_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_auto_reconnect_hint");
pub(crate) const SETUP_CONNECT_ON_LAUNCH_LABEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_connect_on_launch_label");
pub(crate) const SETUP_CONNECT_ON_LAUNCH_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_connect_on_launch_hint");
const SETUP_PROBE_DETAIL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_probe_detail");
pub(crate) const SETUP_PROBE_AUTHORIZED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_probe_authorized");
pub(crate) const SETUP_PROBE_APPROVAL_NEEDED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_probe_approval_needed");
pub(crate) const SETUP_AWAITING_APPROVAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_awaiting_approval");
pub(crate) const SETUP_INVALID_HOST: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_invalid_host");
pub(crate) const SETUP_INVALID_PORT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_invalid_port");
pub(crate) const SETUP_PROBLEM_STORAGE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_storage");
pub(crate) const SETUP_PROBLEM_LOCAL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "setup_problem_local");
const VERSION_ARG: &str = "version";
const RTT_ARG: &str = "rtt";

pub const VTUBE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: INTEGRATION_ID,
    codes: &[
        HEALTH_MODEL,
        HEALTH_EXPRESSIONS,
        HEALTH_ITEMS,
        HEALTH_TRACKING,
        HEALTH_MODEL_NOT_LOADED,
        HEALTH_MODEL_PARAMETERS,
        HEALTH_EXPRESSIONS_HINT,
        HEALTH_ITEMS_HINT,
        HEALTH_TRACKING_FACE,
        HEALTH_TRACKING_OFF,
        CONNECT_REFUSED,
        UNREACHABLE,
        CONNECT_FAILED,
        TOKEN_REJECTED,
        ACCESS_DENIED,
        APPROVAL_TIMEOUT,
        AUTH_FAILED,
        SUBSCRIBE_FAILED,
        CONNECTION_LOST,
        UNRESPONSIVE,
        ATTEMPT_TIMED_OUT,
        NOT_CONNECTED,
        API_DISABLED,
        REQUEST_FAILED,
        REQUEST_REJECTED,
        REQUEST_TIMED_OUT,
        PAYLOAD_INVALID,
        ITEM_INSTANCE_MISSING,
        CONDITION_ANY_MODEL,
        CONDITION_ANY_ITEM,
        CONDITION_ANY_EXPRESSION,
        CONDITION_FACE_FOUND,
        CONDITION_FACE_LOST,
        CONDITION_ANY_HOTKEY,
        SETUP_SUBTITLE,
        SETUP_GUIDE_INTRO,
        SETUP_STEP_OPEN_PREFIX,
        SETUP_STEP_OPEN_PATH,
        SETUP_STEP_ENABLE_PREFIX,
        SETUP_STEP_ENABLE_OPTION,
        SETUP_STEP_PORT_PREFIX,
        SETUP_STEP_PORT_FIELD,
        SETUP_STEP_PORT_DEFAULT_PREFIX,
        SETUP_STEP_PORT_DEFAULT_VALUE,
        SETUP_STEP_APPROVE_PREFIX,
        SETUP_STEP_APPROVE_BUTTON,
        SETUP_STEP_APPROVE_SUFFIX,
        SETUP_PLUGIN_NAME_LABEL,
        SETUP_FIRST_ATTEMPT_HINT,
        SETUP_HOST_LABEL,
        SETUP_PORT_LABEL,
        SETUP_AUTO_RECONNECT_LABEL,
        SETUP_AUTO_RECONNECT_HINT,
        SETUP_CONNECT_ON_LAUNCH_LABEL,
        SETUP_CONNECT_ON_LAUNCH_HINT,
        SETUP_PROBE_DETAIL,
        SETUP_PROBE_AUTHORIZED,
        SETUP_PROBE_APPROVAL_NEEDED,
        SETUP_AWAITING_APPROVAL,
        SETUP_INVALID_HOST,
        SETUP_INVALID_PORT,
        SETUP_PROBLEM_STORAGE,
        SETUP_PROBLEM_LOCAL,
        SETUP_FORGET_ACTION,
        SETUP_FORGET_TITLE,
        SETUP_FORGET_BODY,
        SETUP_FORGET_DONE,
        SETUP_FORGET_FAILED,
        labels::AVAILABLE_EXPRESSIONS,
        labels::COLOR_TINT_OVERLAY,
        labels::ENABLED,
        labels::EXPRESSION,
        labels::EXPRESSIONS,
        labels::HOTKEY,
        labels::HOTKEYS_ANIMATION,
        labels::ITEM,
        labels::ITEM_FILE,
        labels::ITEMS,
        labels::LOAD_ITEM,
        labels::LOAD_MODEL,
        labels::MODEL,
        labels::MODEL_SCENE,
        labels::MOVE_SCALE_MODEL,
        labels::PIN_ITEM_TO_MODEL,
        labels::PLAY_ANIMATION,
        labels::REMOVE_ALL_ITEMS,
        labels::RESET_TO_IDLE,
        labels::SET_EXPRESSION,
        labels::THROW_ITEM,
        labels::TOGGLE_EXPRESSION,
        labels::TOGGLE_PHYSICS,
        labels::TRIGGER_HOTKEY,
    ],
    en_ftl: include_str!("../../locales/en/messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/messages.ftl"),
};

pub(crate) fn health_model_not_loaded() -> MessageRef {
    MessageRef::new(HEALTH_MODEL_NOT_LOADED)
}

pub(crate) fn health_model_parameters(count: u64) -> MessageRef {
    MessageRef::new(HEALTH_MODEL_PARAMETERS).with_arg(COUNT_ARG, count)
}

pub(crate) fn health_expressions_hint() -> MessageRef {
    MessageRef::new(HEALTH_EXPRESSIONS_HINT)
}

pub(crate) fn health_items_hint() -> MessageRef {
    MessageRef::new(HEALTH_ITEMS_HINT)
}

pub(crate) fn health_tracking(face_found: bool) -> MessageRef {
    MessageRef::new(if face_found {
        HEALTH_TRACKING_FACE
    } else {
        HEALTH_TRACKING_OFF
    })
}

pub(crate) fn connect_refused() -> MessageRef {
    MessageRef::new(CONNECT_REFUSED)
}

pub(crate) fn unreachable() -> MessageRef {
    MessageRef::new(UNREACHABLE)
}

pub(crate) fn connect_failed() -> MessageRef {
    MessageRef::new(CONNECT_FAILED)
}

pub(crate) fn connection_lost() -> MessageRef {
    MessageRef::new(CONNECTION_LOST)
}

pub(crate) fn attempt_timed_out() -> MessageRef {
    MessageRef::new(ATTEMPT_TIMED_OUT)
}

pub(crate) fn token_rejected() -> MessageRef {
    MessageRef::new(TOKEN_REJECTED)
}

pub(crate) fn access_denied() -> MessageRef {
    MessageRef::new(ACCESS_DENIED)
}

pub(crate) fn approval_timeout() -> MessageRef {
    MessageRef::new(APPROVAL_TIMEOUT)
}

pub(crate) fn not_connected() -> MessageRef {
    MessageRef::new(NOT_CONNECTED)
}

pub(crate) fn api_disabled() -> MessageRef {
    MessageRef::new(API_DISABLED)
}

pub(crate) fn request_failed(detail: &str) -> MessageRef {
    MessageRef::new(REQUEST_FAILED).with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn request_rejected(error_id: i64, detail: &str) -> MessageRef {
    MessageRef::new(REQUEST_REJECTED)
        .with_arg(ERROR_ID_ARG, error_id)
        .with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn request_timed_out() -> MessageRef {
    MessageRef::new(REQUEST_TIMED_OUT)
}

pub(crate) fn payload_invalid(detail: &str) -> MessageRef {
    MessageRef::new(PAYLOAD_INVALID).with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn item_instance_missing() -> MessageRef {
    MessageRef::new(ITEM_INSTANCE_MISSING)
}

pub(crate) fn setup_step_port_default_value(port: u16) -> MessageRef {
    MessageRef::new(SETUP_STEP_PORT_DEFAULT_VALUE)
        .with_arg(PORT_ARG, VerbatimText::new(port.to_string()))
}

pub(crate) fn setup_probe_detail(version: &str, round_trip_ms: u64) -> MessageRef {
    MessageRef::new(SETUP_PROBE_DETAIL)
        .with_arg(VERSION_ARG, VerbatimText::new(version))
        .with_arg(RTT_ARG, round_trip_ms)
}

pub(crate) fn for_disconnect_reason(reason: VTubeDisconnectReason) -> Option<MessageRef> {
    let code = match reason {
        VTubeDisconnectReason::AwaitingApproval => return None,
        VTubeDisconnectReason::ConnectFailed => CONNECT_FAILED,
        VTubeDisconnectReason::AuthRequired => TOKEN_REJECTED,
        VTubeDisconnectReason::AuthDenied => ACCESS_DENIED,
        VTubeDisconnectReason::AuthTimeout => APPROVAL_TIMEOUT,
        VTubeDisconnectReason::AuthFailed => AUTH_FAILED,
        VTubeDisconnectReason::SubscribeFailed => SUBSCRIBE_FAILED,
        VTubeDisconnectReason::SocketClosed => CONNECTION_LOST,
        VTubeDisconnectReason::Unresponsive => UNRESPONSIVE,
    };
    Some(MessageRef::new(code))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use rstest::rstest;

    use super::*;

    const DISCONNECT_REASONS: [VTubeDisconnectReason; 9] = [
        VTubeDisconnectReason::AwaitingApproval,
        VTubeDisconnectReason::ConnectFailed,
        VTubeDisconnectReason::AuthRequired,
        VTubeDisconnectReason::AuthDenied,
        VTubeDisconnectReason::AuthTimeout,
        VTubeDisconnectReason::AuthFailed,
        VTubeDisconnectReason::SubscribeFailed,
        VTubeDisconnectReason::SocketClosed,
        VTubeDisconnectReason::Unresponsive,
    ];

    fn ftl_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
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

    fn every_constructor() -> Vec<MessageRef> {
        let mut all = vec![
            MessageRef::new(SETUP_SUBTITLE),
            MessageRef::new(SETUP_GUIDE_INTRO),
            MessageRef::new(SETUP_STEP_OPEN_PREFIX),
            MessageRef::new(SETUP_STEP_OPEN_PATH),
            MessageRef::new(SETUP_STEP_ENABLE_PREFIX),
            MessageRef::new(SETUP_STEP_ENABLE_OPTION),
            MessageRef::new(SETUP_STEP_PORT_PREFIX),
            MessageRef::new(SETUP_STEP_PORT_FIELD),
            MessageRef::new(SETUP_STEP_PORT_DEFAULT_PREFIX),
            MessageRef::new(SETUP_STEP_APPROVE_PREFIX),
            MessageRef::new(SETUP_STEP_APPROVE_BUTTON),
            MessageRef::new(SETUP_STEP_APPROVE_SUFFIX),
            MessageRef::new(SETUP_PLUGIN_NAME_LABEL),
            MessageRef::new(SETUP_FIRST_ATTEMPT_HINT),
            setup_step_port_default_value(8001),
            connect_refused(),
            unreachable(),
            connect_failed(),
            connection_lost(),
            attempt_timed_out(),
            token_rejected(),
            access_denied(),
            approval_timeout(),
            not_connected(),
            api_disabled(),
            request_failed("c"),
            request_rejected(7, "c"),
            request_timed_out(),
            payload_invalid("c"),
            item_instance_missing(),
            health_model_not_loaded(),
            health_model_parameters(2),
            health_expressions_hint(),
            health_items_hint(),
            health_tracking(true),
            health_tracking(false),
            MessageRef::new(HEALTH_MODEL),
            MessageRef::new(HEALTH_EXPRESSIONS),
            MessageRef::new(HEALTH_ITEMS),
            MessageRef::new(HEALTH_TRACKING),
            MessageRef::new(CONDITION_ANY_MODEL),
            MessageRef::new(CONDITION_ANY_ITEM),
            MessageRef::new(CONDITION_ANY_EXPRESSION),
            MessageRef::new(CONDITION_FACE_FOUND),
            MessageRef::new(CONDITION_FACE_LOST),
            MessageRef::new(CONDITION_ANY_HOTKEY),
            MessageRef::new(SETUP_HOST_LABEL),
            MessageRef::new(SETUP_PORT_LABEL),
            MessageRef::new(SETUP_AUTO_RECONNECT_LABEL),
            MessageRef::new(SETUP_AUTO_RECONNECT_HINT),
            MessageRef::new(SETUP_CONNECT_ON_LAUNCH_LABEL),
            MessageRef::new(SETUP_CONNECT_ON_LAUNCH_HINT),
            setup_probe_detail("1.30.1", 4),
            MessageRef::new(SETUP_PROBE_AUTHORIZED),
            MessageRef::new(SETUP_PROBE_APPROVAL_NEEDED),
            MessageRef::new(SETUP_AWAITING_APPROVAL),
            MessageRef::new(SETUP_INVALID_HOST),
            MessageRef::new(SETUP_INVALID_PORT),
            MessageRef::new(SETUP_PROBLEM_STORAGE),
            MessageRef::new(SETUP_PROBLEM_LOCAL),
            MessageRef::new(SETUP_FORGET_ACTION),
            MessageRef::new(SETUP_FORGET_TITLE),
            MessageRef::new(SETUP_FORGET_BODY),
            MessageRef::new(SETUP_FORGET_DONE),
            MessageRef::new(SETUP_FORGET_FAILED),
        ];
        all.extend(
            DISCONNECT_REASONS
                .into_iter()
                .filter_map(for_disconnect_reason),
        );
        all
    }

    mod for_disconnect_reason {
        use super::*;

        #[rstest]
        #[case::awaiting_approval(VTubeDisconnectReason::AwaitingApproval, None)]
        #[case::connect_failed(VTubeDisconnectReason::ConnectFailed, Some("connect_failed"))]
        #[case::auth_required(VTubeDisconnectReason::AuthRequired, Some("token_rejected"))]
        #[case::auth_denied(VTubeDisconnectReason::AuthDenied, Some("access_denied"))]
        #[case::auth_timeout(VTubeDisconnectReason::AuthTimeout, Some("approval_timeout"))]
        #[case::auth_failed(VTubeDisconnectReason::AuthFailed, Some("auth_failed"))]
        #[case::subscribe_failed(VTubeDisconnectReason::SubscribeFailed, Some("subscribe_failed"))]
        #[case::socket_closed(VTubeDisconnectReason::SocketClosed, Some("connection_lost"))]
        #[case::unresponsive(VTubeDisconnectReason::Unresponsive, Some("unresponsive"))]
        fn maps_to_code(#[case] reason: VTubeDisconnectReason, #[case] expected: Option<&str>) {
            assert_eq!(
                for_disconnect_reason(reason)
                    .as_ref()
                    .map(|message| message.code().name()),
                expected
            );
        }
    }

    mod constructors {
        use super::*;

        #[test]
        fn codes_are_catalogued() {
            for message in every_constructor() {
                let code = message.code();
                assert!(VTUBE_MESSAGES.codes.contains(code), "{code} not catalogued");
            }
        }

        #[rstest]
        #[case::en(VTUBE_MESSAGES.en_ftl)]
        #[case::uk(VTUBE_MESSAGES.uk_ftl)]
        fn ftl_variables_match_args(#[case] ftl: &str) {
            let declared = ftl_variables(ftl);
            for message in every_constructor() {
                let code = message.code();
                let passed: BTreeSet<String> = message.args().map(|(n, _)| n.to_owned()).collect();
                let used = declared
                    .get(&code.ftl_key())
                    .unwrap_or_else(|| panic!("{code} missing"));
                assert_eq!(used, &passed, "{code} variables");
            }
        }
    }

    mod catalog {
        use super::*;

        #[test]
        fn every_code_has_constructor() {
            let produced: BTreeSet<MessageCode> = every_constructor()
                .iter()
                .map(|m| m.code().clone())
                .collect();
            let catalogued: BTreeSet<MessageCode> = VTUBE_MESSAGES
                .codes
                .iter()
                .filter(|code| !code.name().starts_with("label_"))
                .cloned()
                .collect();
            assert_eq!(produced, catalogued);
        }

        #[test]
        fn uk_declares_en_messages_with_en_variables() {
            assert_eq!(
                ftl_variables(VTUBE_MESSAGES.uk_ftl),
                ftl_variables(VTUBE_MESSAGES.en_ftl)
            );
        }
    }

    mod request_rejected {
        use super::*;

        #[test]
        fn carries_upstream_cause_as_detail() {
            let failure = request_rejected(3, "No such hotkey: secret-name");

            assert_eq!(
                failure.detail().map(|d| d.as_str()),
                Some("No such hotkey: secret-name")
            );
        }

        #[test]
        fn keeps_upstream_cause_out_of_args() {
            let failure = request_rejected(3, "No such hotkey: secret-name");

            assert!(
                failure
                    .args()
                    .all(|(_, v)| !format!("{v:?}").contains("secret-name"))
            );
        }
    }
}
