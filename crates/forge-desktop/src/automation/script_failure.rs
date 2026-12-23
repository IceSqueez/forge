use forge_runtime::{ScriptCatalogError, script_input_failure};
use forge_script::ScriptError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail};

use crate::shared::repo_failure::RepoFailure;

const NAMESPACE: &str = "scripts";

const REJECTED: MessageCode = MessageCode::from_static(NAMESPACE, "rejected");

pub(crate) const SCRIPT_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[REJECTED],
    en_ftl: include_str!("../../locales/en/script_messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/script_messages.ftl"),
};

pub(crate) fn script_failure(error: &ScriptError) -> RepoFailure {
    let message = script_input_failure(error).unwrap_or_else(|| {
        MessageRef::new(REJECTED).with_detail(UpstreamDetail::from_redacted(error.to_string()))
    });
    RepoFailure::shown(message, error)
}

pub(crate) fn script_catalog_failure(error: ScriptCatalogError) -> RepoFailure {
    match &error {
        ScriptCatalogError::Storage(storage) => RepoFailure::from_storage_ref(storage),
        ScriptCatalogError::Compile(detail) => RepoFailure::shown(
            MessageRef::new(REJECTED).with_detail(UpstreamDetail::from_redacted(detail.as_str())),
            error,
        ),
    }
}
