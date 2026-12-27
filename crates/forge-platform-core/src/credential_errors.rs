use crate::PlatformError;

pub fn reauth_required(platform: &str) -> PlatformError {
    PlatformError::ReauthRequired {
        platform: platform.to_owned(),
    }
}

pub fn credential_storage_error<E>(
    platform: &str,
    stored_secret_unrecoverable: bool,
    source: E,
) -> PlatformError
where
    E: std::error::Error + Send + Sync + 'static,
{
    if stored_secret_unrecoverable {
        reauth_required(platform)
    } else {
        PlatformError::Storage {
            reason: source.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("database is locked")]
    struct LockedStore;

    mod credential_storage_error {
        use super::*;

        #[test]
        fn unrecoverable_secret_asks_named_platform_for_reauth() {
            let mapped = super::super::credential_storage_error("kick", true, LockedStore);

            assert!(
                matches!(&mapped, PlatformError::ReauthRequired { platform } if platform == "kick"),
                "got {mapped:?}"
            );
        }

        #[test]
        fn recoverable_failure_becomes_storage_carrying_source_message() {
            let mapped = super::super::credential_storage_error("twitch", false, LockedStore);

            assert!(
                matches!(&mapped, PlatformError::Storage { reason } if *reason == LockedStore.to_string()),
                "got {mapped:?}"
            );
        }
    }
}
