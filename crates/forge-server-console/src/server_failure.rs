use forge_server::ServerError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, VerbatimText};

use forge_ui_base::{OPERATION_FAILED, RepoFailure};

const NAMESPACE: &str = "server_console";

const ADDRESS_ARG: &str = "address";

const ADDRESS_BUSY: MessageCode = MessageCode::from_static(NAMESPACE, "address_busy");
const ADDRESS_INVALID: MessageCode = MessageCode::from_static(NAMESPACE, "address_invalid");
const LAN_DISABLED: MessageCode = MessageCode::from_static(NAMESPACE, "lan_disabled");
const SWITCHED_OFF: MessageCode = MessageCode::from_static(NAMESPACE, "switched_off");

pub const SERVER_CONSOLE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[ADDRESS_BUSY, ADDRESS_INVALID, LAN_DISABLED, SWITCHED_OFF],
    en_ftl: include_str!("../locales/en/server_console_messages.ftl"),
    uk_ftl: include_str!("../locales/uk/server_console_messages.ftl"),
};

pub fn server_failure(error: ServerError) -> RepoFailure {
    let message =
        match &error {
            ServerError::Storage(storage) => return RepoFailure::from_storage_ref(storage),
            ServerError::Bind { addr, .. } => MessageRef::new(ADDRESS_BUSY)
                .with_arg(ADDRESS_ARG, VerbatimText::new(addr.as_str())),
            ServerError::InvalidBindAddress { addr } => MessageRef::new(ADDRESS_INVALID)
                .with_arg(ADDRESS_ARG, VerbatimText::new(addr.as_str())),
            ServerError::LanBindNotEnabled { .. } => MessageRef::new(LAN_DISABLED),
            ServerError::Disabled => MessageRef::new(SWITCHED_OFF),
            _ => MessageRef::new(OPERATION_FAILED),
        };
    RepoFailure::shown(message, error)
}

#[cfg(test)]
mod tests {
    use forge_server::ServerError;
    use forge_storage::{Language, StorageError};
    use rstest::rstest;

    use super::server_failure;
    use crate::test_support::{FORMAT_ISOLATES, install_language};

    #[rstest]
    #[case::storage(
        || ServerError::Storage(StorageError::Connection {
            reason: "database is locked".to_owned(),
        }),
        "forge could not read or write its data. Details are in the log."
    )]
    #[case::bind(
        || ServerError::Bind {
            addr: "127.0.0.1:7474".to_owned(),
            source: std::io::ErrorKind::AddrInUse.into(),
        },
        "The server could not listen on 127.0.0.1:7474. Another program may be using that port."
    )]
    #[case::invalid_bind_address(
        || ServerError::InvalidBindAddress {
            addr: "not-an-ip".to_owned(),
        },
        "not-an-ip is not a valid server address."
    )]
    #[case::lan_bind_not_enabled(
        || ServerError::LanBindNotEnabled {
            addr: "0.0.0.0:7474".to_owned(),
        },
        "This address needs LAN access, which is turned off in the server settings."
    )]
    #[case::disabled(|| ServerError::Disabled, "The server is switched off in settings.")]
    #[case::io(
        || ServerError::Io(std::io::Error::other("disk gone")),
        "The operation failed. Details are in the log."
    )]
    fn shows_fixed_message_keeping_cause_for_log(
        #[case] error: fn() -> ServerError,
        #[case] expected: &str,
    ) {
        install_language(Language::En);
        let cause = error().to_string();

        let failure = server_failure(error());

        assert_eq!(
            (
                failure.text().replace(FORMAT_ISOLATES, ""),
                cause.contains(&failure.to_string())
            ),
            (expected.to_owned(), true),
            "{cause}"
        );
    }

    mod overlay_token_rotation_failure {
        use super::*;

        const TOKEN: &str = "fresh-overlay-token";

        fn rotation_incomplete() -> ServerError {
            ServerError::OverlayRotationIncomplete {
                token: forge_types::Secret::new(TOKEN.to_owned()),
                reason: "pages locked".to_owned(),
            }
        }

        fn restore_failed() -> ServerError {
            ServerError::OverlayTokenRestoreFailed {
                token: forge_types::Secret::new(TOKEN.to_owned()),
                reason: "pages locked".to_owned(),
            }
        }

        #[rstest]
        #[case::rotation_incomplete(rotation_incomplete())]
        #[case::restore_failed(restore_failed())]
        fn keeps_token_out_of_text(#[case] error: ServerError) {
            install_language(Language::En);

            let failure = server_failure(error);

            assert!(!failure.text().contains(TOKEN), "{}", failure.text());
        }
    }
}
