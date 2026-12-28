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

        #[test]
        fn round_trips_every_reason_through_wire_word() {
            let table = [
                (VTubeDisconnectReason::AwaitingApproval, "awaiting_approval"),
                (VTubeDisconnectReason::ConnectFailed, "connect_failed"),
                (VTubeDisconnectReason::AuthRequired, "auth_required"),
                (VTubeDisconnectReason::AuthDenied, "auth_denied"),
                (VTubeDisconnectReason::AuthTimeout, "auth_timeout"),
                (VTubeDisconnectReason::AuthFailed, "auth_failed"),
                (VTubeDisconnectReason::SubscribeFailed, "subscribe_failed"),
                (VTubeDisconnectReason::SocketClosed, "socket_closed"),
                (VTubeDisconnectReason::Unresponsive, "unresponsive"),
            ];

            let actual: Vec<(serde_json::Value, Option<VTubeDisconnectReason>)> = table
                .iter()
                .map(|(reason, word)| {
                    (
                        serde_json::to_value(reason).unwrap(),
                        serde_json::from_value::<VTubeDisconnectReason>(json!(word)).ok(),
                    )
                })
                .collect();
            let expected: Vec<(serde_json::Value, Option<VTubeDisconnectReason>)> = table
                .iter()
                .map(|(reason, word)| (json!(word), Some(*reason)))
                .collect();

            assert_eq!(actual, expected);
        }

        #[rstest]
        #[case::unknown_word(json!("something_new"))]
        #[case::number(json!(7))]
        fn rejects_word_outside_vocabulary(#[case] raw: serde_json::Value) {
            assert!(serde_json::from_value::<VTubeDisconnectReason>(raw).is_err());
        }
    }
}
