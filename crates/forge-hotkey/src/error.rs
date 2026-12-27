use forge_storage::StorageError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HotkeyError {
    #[error("combo already registered: {combo:?}")]
    AlreadyRegistered { combo: String },

    #[error("invalid combo string: {0:?}")]
    InvalidCombo(String),

    #[error("portal unavailable: {reason}")]
    PortalUnavailable { reason: String },

    #[error("permission denied reading the keyboard")]
    PermissionDenied,

    #[error("the desktop did not bind {combo:?}: {reason}")]
    BindRejected { combo: String, reason: String },

    #[error("{method} was cancelled on the desktop")]
    PortalCancelled { method: &'static str },

    #[error("{method} was ended by the desktop (response {code})")]
    PortalEnded { method: &'static str, code: u32 },

    #[error("{0}")]
    PortalCall(String),

    #[error("CreateSession returned no usable session_handle")]
    PortalSessionMissing,

    #[error("CreateSession failed: {0}")]
    PortalSessionNotRecreated(Box<HotkeyError>),

    #[error("backend error: {0}")]
    Backend(String),

    #[error("hotkey supervisor task is not running")]
    SupervisorUnavailable,

    #[error("the main-thread hotkey host is not running")]
    MainThreadUnavailable,

    #[error("no global shortcut backend is available")]
    BackendUnavailable,

    #[error("hotkey storage failed: {0}")]
    Storage(#[from] StorageError),

    #[error("the hotkey binding no longer exists")]
    BindingNotFound,

    #[error("{combo} already has a binding on that edge")]
    EdgeTaken { combo: String },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod display {
        use super::*;

        #[rstest]
        #[case::already_registered(
            HotkeyError::AlreadyRegistered { combo: "Ctrl+A".to_owned() },
            &["Ctrl+A"]
        )]
        #[case::invalid_combo(HotkeyError::InvalidCombo("bad+".to_owned()), &["bad+"])]
        #[case::portal_unavailable(
            HotkeyError::PortalUnavailable { reason: "no D-Bus".to_owned() },
            &["no D-Bus"]
        )]
        #[case::bind_rejected(
            HotkeyError::BindRejected {
                combo: "Ctrl+F1".to_owned(),
                reason: "BindShortcuts was cancelled on the desktop".to_owned(),
            },
            &["Ctrl+F1", "BindShortcuts was cancelled on the desktop"]
        )]
        #[case::backend(HotkeyError::Backend("channel closed".to_owned()), &["channel closed"])]
        #[case::storage(
            HotkeyError::Storage(StorageError::Connection { reason: "disk full".to_owned() }),
            &["disk full"]
        )]
        #[case::edge_taken(
            HotkeyError::EdgeTaken { combo: "Ctrl+F2".to_owned() },
            &["Ctrl+F2"]
        )]
        fn carries_variant_fields(#[case] error: HotkeyError, #[case] fields: &[&str]) {
            let shown = error.to_string();

            for field in fields {
                assert!(shown.contains(field), "{shown:?} lacks {field:?}");
            }
        }
    }
}
