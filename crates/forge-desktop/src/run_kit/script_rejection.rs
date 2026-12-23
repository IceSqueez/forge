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

pub(crate) fn script_rejected(detail: impl Into<String>) -> MessageRef {
    MessageRef::new(REJECTED).with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn script_rejection(
    classified: Option<MessageRef>,
    error: &impl ToString,
) -> RepoFailure {
    let diagnostic = error.to_string();
    let message = classified.unwrap_or_else(|| script_rejected(diagnostic.as_str()));
    RepoFailure::shown(message, diagnostic)
}
