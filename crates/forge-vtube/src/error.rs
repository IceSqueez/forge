use forge_types::{MessageRef, UpstreamDetail};

use crate::vocabulary::messages;

#[derive(Debug, thiserror::Error)]
pub enum VTubeError {
    #[error("connection failed: {detail}")]
    Connect { message: MessageRef, detail: String },

    #[error("VTube Studio API is disabled in VTS settings")]
    ApiDisabled,

    #[error("authentication popup was denied by the user")]
    TokenDenied,

    #[error("token request timed out waiting for popup acceptance")]
    TokenTimeout,

    #[error("stored token was rejected; re-authorization required")]
    TokenRejected,

    #[error("request failed: {message}")]
    Request { message: String },

    #[error("VTube Studio rejected the request: {message} (errorID={error_id})")]
    Rejected { error_id: i64, message: String },

    #[error("not connected")]
    NotConnected,

    #[error("VTube Studio did not answer in time")]
    Timeout,

    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("stored VTube Studio credential could not be read: {0}")]
    Credentials(#[from] forge_storage::StorageError),

    #[error("VTube Studio credentials not stored")]
    NotStored,
}

impl VTubeError {
    pub fn user_message(&self) -> MessageRef {
        match self {
            Self::Connect { message, detail } => message
                .clone()
                .with_detail(UpstreamDetail::from_redacted(detail.as_str())),
            Self::ApiDisabled => messages::api_disabled(),
            Self::TokenDenied => messages::access_denied(),
            Self::TokenTimeout => messages::approval_timeout(),
            Self::TokenRejected => messages::token_rejected(),
            Self::Request { message } => messages::request_failed(message),
            Self::Rejected { error_id, message } => messages::request_rejected(*error_id, message),
            Self::NotConnected | Self::NotStored => messages::not_connected(),
            Self::Timeout => messages::request_timed_out(),
            Self::Json(source) => messages::payload_invalid(&source.to_string()),
            Self::Credentials(source) => messages::request_failed(&source.to_string()),
        }
    }
}
