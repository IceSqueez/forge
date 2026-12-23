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
            VTubeError::Connect(_) => Self::Unreachable,
            VTubeError::TokenRejected => Self::TokenRejected,
            VTubeError::TokenDenied => Self::Denied,
            VTubeError::TokenTimeout => Self::TimedOut,
            VTubeError::Timeout => Self::NoAnswer,
            _ => Self::Unknown,
        }
    }
}
