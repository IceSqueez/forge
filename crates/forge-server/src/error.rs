use forge_types::Secret;

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("could not bind to {addr}: {source}")]
    Bind {
        addr: String,
        #[source]
        source: std::io::Error,
    },

    #[error("{addr} is not a valid bind address")]
    InvalidBindAddress { addr: String },

    #[error("storage error: {0}")]
    Storage(#[from] forge_storage::StorageError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("refusing to bind to {addr}: LAN access is turned off in the server settings")]
    LanBindNotEnabled { addr: String },

    #[error("the overlay token was regenerated but its pages could not be rewritten: {reason}")]
    OverlayRotationIncomplete { token: Secret, reason: String },

    #[error(
        "the previous overlay token could not be restored after a failed regenerate, so the new token is now the active one: {reason}"
    )]
    OverlayTokenRestoreFailed { token: Secret, reason: String },

    #[error("the server is switched off in settings")]
    Disabled,

    #[error("audio clip of {bytes} bytes is over the {ceiling} byte per-clip ceiling")]
    ClipTooLarge { bytes: usize, ceiling: usize },

    #[error("audio clip of {bytes} bytes does not fit the {budget} byte clip budget")]
    ClipBudgetExhausted { bytes: usize, budget: usize },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const LIVE_TOKEN: &str = "fgo_q8Vn2LxR0tYb7WcZ4sKe";

    mod debug {
        use super::*;

        #[rstest]
        #[case::rotation_incomplete(ServerError::OverlayRotationIncomplete {
            token: Secret::new(LIVE_TOKEN),
            reason: "2 overlay pages failed to rewrite".into(),
        })]
        #[case::restore_failed(ServerError::OverlayTokenRestoreFailed {
            token: Secret::new(LIVE_TOKEN),
            reason: "database is locked; disk is full".into(),
        })]
        fn omits_overlay_token(#[case] error: ServerError) {
            assert!(!format!("{error:?}").contains(LIVE_TOKEN));
        }
    }

    mod display {
        use super::*;

        #[rstest]
        #[case::rotation_incomplete(ServerError::OverlayRotationIncomplete {
            token: Secret::new(LIVE_TOKEN),
            reason: "2 overlay pages failed to rewrite".into(),
        })]
        #[case::restore_failed(ServerError::OverlayTokenRestoreFailed {
            token: Secret::new(LIVE_TOKEN),
            reason: "database is locked; disk is full".into(),
        })]
        fn omits_overlay_token(#[case] error: ServerError) {
            assert!(!error.to_string().contains(LIVE_TOKEN));
        }
    }
}
