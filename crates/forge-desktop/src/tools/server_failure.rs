use forge_host::server_boot::ServerUnavailable;
use forge_server::ServerError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, VerbatimText};

use crate::shared::repo_failure::{OPERATION_FAILED, RepoFailure};

const NAMESPACE: &str = "server_console";

const ADDRESS_ARG: &str = "address";

const ADDRESS_BUSY: MessageCode = MessageCode::from_static(NAMESPACE, "address_busy");
const ADDRESS_INVALID: MessageCode = MessageCode::from_static(NAMESPACE, "address_invalid");
const LAN_DISABLED: MessageCode = MessageCode::from_static(NAMESPACE, "lan_disabled");
const SWITCHED_OFF: MessageCode = MessageCode::from_static(NAMESPACE, "switched_off");

pub(crate) const SERVER_CONSOLE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[ADDRESS_BUSY, ADDRESS_INVALID, LAN_DISABLED, SWITCHED_OFF],
    en_ftl: include_str!("../../locales/en/server_console_messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/server_console_messages.ftl"),
};

pub(crate) fn server_failure(error: ServerError) -> RepoFailure {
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

pub(crate) fn server_unavailable_failure(reason: ServerUnavailable) -> RepoFailure {
    match reason {
        ServerUnavailable::Settings(error) => RepoFailure::from(error),
        ServerUnavailable::State(error) => server_failure(error),
    }
}
