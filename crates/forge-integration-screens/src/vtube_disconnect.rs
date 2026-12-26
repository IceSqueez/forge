use forge_vtube::VTubeError;
use forge_vtube::vocabulary::VTubeDisconnectReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VTubeDisconnect {
    AwaitingApproval,
    Unreachable,
    TokenRejected,
    Denied,
    TimedOut,
    AuthFailed,
    SubscribeFailed,
    SocketClosed,
    Unresponsive,
    NoAnswer,
    Unknown,
}

impl From<VTubeDisconnectReason> for VTubeDisconnect {
    fn from(reason: VTubeDisconnectReason) -> Self {
        match reason {
            VTubeDisconnectReason::AwaitingApproval => Self::AwaitingApproval,
            VTubeDisconnectReason::ConnectFailed => Self::Unreachable,
            VTubeDisconnectReason::AuthRequired => Self::TokenRejected,
            VTubeDisconnectReason::AuthDenied => Self::Denied,
            VTubeDisconnectReason::AuthTimeout => Self::TimedOut,
            VTubeDisconnectReason::AuthFailed => Self::AuthFailed,
            VTubeDisconnectReason::SubscribeFailed => Self::SubscribeFailed,
            VTubeDisconnectReason::SocketClosed => Self::SocketClosed,
            VTubeDisconnectReason::Unresponsive => Self::Unresponsive,
        }
    }
}

impl From<&VTubeError> for VTubeDisconnect {
    fn from(error: &VTubeError) -> Self {
        match error {
            VTubeError::Connect { .. } => Self::Unreachable,
            VTubeError::TokenRejected => Self::TokenRejected,
            VTubeError::TokenDenied => Self::Denied,
            VTubeError::TokenTimeout => Self::TimedOut,
            VTubeError::Timeout => Self::NoAnswer,
            _ => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vtube_disconnect_reason_maps_to_its_own_disconnect() {
        for (reason, expected) in [
            (
                VTubeDisconnectReason::AwaitingApproval,
                VTubeDisconnect::AwaitingApproval,
            ),
            (
                VTubeDisconnectReason::ConnectFailed,
                VTubeDisconnect::Unreachable,
            ),
            (
                VTubeDisconnectReason::AuthRequired,
                VTubeDisconnect::TokenRejected,
            ),
            (VTubeDisconnectReason::AuthDenied, VTubeDisconnect::Denied),
            (
                VTubeDisconnectReason::AuthTimeout,
                VTubeDisconnect::TimedOut,
            ),
            (
                VTubeDisconnectReason::AuthFailed,
                VTubeDisconnect::AuthFailed,
            ),
            (
                VTubeDisconnectReason::SubscribeFailed,
                VTubeDisconnect::SubscribeFailed,
            ),
            (
                VTubeDisconnectReason::SocketClosed,
                VTubeDisconnect::SocketClosed,
            ),
            (
                VTubeDisconnectReason::Unresponsive,
                VTubeDisconnect::Unresponsive,
            ),
        ] {
            assert_eq!(VTubeDisconnect::from(reason), expected, "{reason:?}");
        }
    }
}
