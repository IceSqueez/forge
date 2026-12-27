use forge_events::TypedEvent;
use serde::{Deserialize, Serialize};

use super::event_kinds;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VTubeDisconnectReason {
    AwaitingApproval,
    ConnectFailed,
    AuthRequired,
    AuthDenied,
    AuthTimeout,
    AuthFailed,
    SubscribeFailed,
    SocketClosed,
    Unresponsive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VTubeConnectionChanged {
    pub is_connected: bool,
    pub endpoint: String,
    pub reason: Option<VTubeDisconnectReason>,
    pub detail: Option<String>,
}

impl TypedEvent for VTubeConnectionChanged {
    const KIND: &'static str = event_kinds::CONNECTION_CHANGED;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::VTubeDisconnectReason;

    mod disconnect_reason {
        use super::*;

        #[rstest]
        #[case::awaiting_approval(VTubeDisconnectReason::AwaitingApproval, "awaiting_approval")]
        #[case::connect_failed(VTubeDisconnectReason::ConnectFailed, "connect_failed")]
        #[case::auth_required(VTubeDisconnectReason::AuthRequired, "auth_required")]
        #[case::auth_denied(VTubeDisconnectReason::AuthDenied, "auth_denied")]
        #[case::auth_timeout(VTubeDisconnectReason::AuthTimeout, "auth_timeout")]
        #[case::auth_failed(VTubeDisconnectReason::AuthFailed, "auth_failed")]
        #[case::subscribe_failed(VTubeDisconnectReason::SubscribeFailed, "subscribe_failed")]
        #[case::socket_closed(VTubeDisconnectReason::SocketClosed, "socket_closed")]
        #[case::unresponsive(VTubeDisconnectReason::Unresponsive, "unresponsive")]
        fn round_trips_through_wire_word(
            #[case] reason: VTubeDisconnectReason,
            #[case] word: &str,
        ) {
            assert_eq!(
                (
                    serde_json::to_value(reason).unwrap(),
                    serde_json::from_value::<VTubeDisconnectReason>(json!(word)).ok(),
                ),
                (json!(word), Some(reason))
            );
        }

        #[rstest]
        #[case::empty(json!(""))]
        #[case::upper_case(json!("AUTH_DENIED"))]
        #[case::camel_case(json!("authDenied"))]
        #[case::pascal_case(json!("AuthDenied"))]
        #[case::kebab_case(json!("auth-denied"))]
        #[case::leading_space(json!(" auth_denied"))]
        #[case::unknown_word(json!("something_new"))]
        #[case::number(json!(7))]
        #[case::null(json!(null))]
        fn rejects_word_outside_vocabulary(#[case] raw: serde_json::Value) {
            assert!(serde_json::from_value::<VTubeDisconnectReason>(raw).is_err());
        }
    }
}
