use std::time::Duration;

use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail, VerbatimText};

use crate::vocabulary::INTEGRATION_ID;
use crate::vocabulary::labels;

pub const ENDPOINT_SUMMARY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "endpoint_summary");
const CHANNEL_ID_BADGE: MessageCode = MessageCode::from_static(INTEGRATION_ID, "channel_id_badge");
pub const STORED_SIGN_IN_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "stored_sign_in_unreadable");
pub(crate) const SIGN_IN_DESCRIPTION: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "sign_in_description");
pub(crate) const SIGN_IN_CREDENTIALS_MISSING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "sign_in_credentials_missing");
pub(crate) const CONSENT_PREFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "consent_prefix");
pub(crate) const CONSENT_TERMS_LINK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "consent_terms_link");
pub(crate) const CONSENT_JOINER: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "consent_joiner");
pub(crate) const CONSENT_PRIVACY_LINK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "consent_privacy_link");
pub(crate) const CONSENT_SUFFIX: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "consent_suffix");

pub const HEALTH_LIVE_CHAT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_live_chat");
pub const HEALTH_EVENTS: MessageCode = MessageCode::from_static(INTEGRATION_ID, "health_events");
pub const HEALTH_API_CALLS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_api_calls");

const HEALTH_SHARED_CHAT_FEED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_shared_chat_feed");
const HEALTH_CHAT_TRANSPORT_STREAMING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_chat_transport_streaming");
const HEALTH_CHAT_TRANSPORT_POLLING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_chat_transport_polling");
pub const HEALTH_VIEWERS_LIVE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "health_viewers_live");

const RATE_LIMITED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "rate_limited");
const RATE_BUDGET_EXHAUSTED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "rate_budget_exhausted");
const QUOTA_EXHAUSTED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "quota_exhausted");
const REAUTH_REQUIRED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "reauth_required");
const AUTH_REFUSED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "auth_refused");
const REQUEST_REFUSED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "request_refused");
const REQUEST_FAILED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "request_failed");
const RESPONSE_UNREADABLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "response_unreadable");
const UNRESOLVED_REFERENCE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "unresolved_reference");

pub(crate) const CONDITION_PERMANENT_BAN_ONLY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_permanent_ban_only");
pub(crate) const CONDITION_TEMPORARY_TIMEOUT_ONLY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_temporary_timeout_only");
pub(crate) const CONDITION_ANY_BAN_TYPE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "condition_any_ban_type");

pub const YOUTUBE_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: INTEGRATION_ID,
    codes: &[
        ENDPOINT_SUMMARY,
        CHANNEL_ID_BADGE,
        HEALTH_LIVE_CHAT,
        HEALTH_EVENTS,
        HEALTH_API_CALLS,
        HEALTH_SHARED_CHAT_FEED,
        HEALTH_VIEWERS_LIVE,
        HEALTH_CHAT_TRANSPORT_STREAMING,
        HEALTH_CHAT_TRANSPORT_POLLING,
        STORED_SIGN_IN_UNREADABLE,
        SIGN_IN_DESCRIPTION,
        SIGN_IN_CREDENTIALS_MISSING,
        CONSENT_PREFIX,
        CONSENT_TERMS_LINK,
        CONSENT_JOINER,
        CONSENT_PRIVACY_LINK,
        CONSENT_SUFFIX,
        RATE_LIMITED,
        RATE_BUDGET_EXHAUSTED,
        QUOTA_EXHAUSTED,
        REAUTH_REQUIRED,
        AUTH_REFUSED,
        REQUEST_REFUSED,
        REQUEST_FAILED,
        RESPONSE_UNREADABLE,
        UNRESOLVED_REFERENCE,
        CONDITION_PERMANENT_BAN_ONLY,
        CONDITION_TEMPORARY_TIMEOUT_ONLY,
        CONDITION_ANY_BAN_TYPE,
        labels::BAN_USER,
        labels::BROADCAST,
        labels::CATEGORY_ID,
        labels::CATEGORY_ID_EXAMPLES,
        labels::CHANGE_PRIVACY,
        labels::CHANNEL_ID_PLACEHOLDER,
        labels::CHAT,
        labels::CHOICES_ONE_PER_LINE,
        labels::CONTENT,
        labels::CREATE_LIVE_POLL,
        labels::DELETE_MESSAGE,
        labels::DESCRIPTION,
        labels::IMAGE_PATH,
        labels::INSERT_AD_BREAK,
        labels::LOOKUP_VIEWER,
        labels::MESSAGE,
        labels::MESSAGE_ID_FIELD,
        labels::MESSAGE_ID_HINT,
        labels::NEW_STREAM_TITLE,
        labels::ONE_CHOICE_PER_LINE,
        labels::POLL_QUESTION,
        labels::POLLS,
        labels::PRIVATE,
        labels::PUBLIC,
        labels::QUESTION,
        labels::SEND_MESSAGE,
        labels::SET_CATEGORY,
        labels::SET_THUMBNAIL,
        labels::STREAM_DESCRIPTION,
        labels::STREAM_STATS,
        labels::TIMEOUT_USER,
        labels::TITLE,
        labels::UNLISTED,
        labels::UPDATE_DESCRIPTION,
        labels::UPDATE_TITLE,
        labels::USER,
        labels::USERNAME,
        labels::VIEWER_IDENTIFIER_EXAMPLE,
        labels::VISIBILITY,
    ],
    en_ftl: include_str!("../../locales/en/messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/messages.ftl"),
};

const STATUS_ARG: &str = "status";
const SECONDS_ARG: &str = "seconds";
const FIELD_ARG: &str = "field";

fn detailed(code: MessageCode, detail: &str) -> MessageRef {
    MessageRef::new(code).with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn health_shared_chat_feed() -> MessageRef {
    MessageRef::new(HEALTH_SHARED_CHAT_FEED)
}

pub(crate) fn health_chat_transport_streaming() -> MessageRef {
    MessageRef::new(HEALTH_CHAT_TRANSPORT_STREAMING)
}

pub(crate) fn health_chat_transport_polling() -> MessageRef {
    MessageRef::new(HEALTH_CHAT_TRANSPORT_POLLING)
}

pub(crate) fn health_viewers_live() -> MessageRef {
    MessageRef::new(HEALTH_VIEWERS_LIVE)
}

pub(crate) fn rate_limited(retry_after: Duration) -> MessageRef {
    MessageRef::new(RATE_LIMITED).with_arg(
        SECONDS_ARG,
        i64::try_from(retry_after.as_secs()).unwrap_or(i64::MAX),
    )
}

pub(crate) fn rate_budget_exhausted() -> MessageRef {
    MessageRef::new(RATE_BUDGET_EXHAUSTED)
}

pub(crate) fn quota_exhausted() -> MessageRef {
    MessageRef::new(QUOTA_EXHAUSTED)
}

pub(crate) fn reauth_required() -> MessageRef {
    MessageRef::new(REAUTH_REQUIRED)
}

pub(crate) fn auth_refused(detail: &str) -> MessageRef {
    detailed(AUTH_REFUSED, detail)
}

pub(crate) fn request_refused(status: u16, upstream_summary: Option<&str>) -> MessageRef {
    let message = MessageRef::new(REQUEST_REFUSED).with_arg(STATUS_ARG, i64::from(status));
    match upstream_summary {
        Some(summary) => message.with_detail(UpstreamDetail::from_redacted(summary)),
        None => message,
    }
}

pub(crate) fn request_failed(detail: &str) -> MessageRef {
    detailed(REQUEST_FAILED, detail)
}

pub(crate) fn response_unreadable(detail: &str) -> MessageRef {
    detailed(RESPONSE_UNREADABLE, detail)
}

pub(crate) fn unresolved_reference(name: &str) -> MessageRef {
    MessageRef::new(UNRESOLVED_REFERENCE).with_arg(FIELD_ARG, VerbatimText::new(name))
}

pub(crate) fn channel_id_badge(channel_id: &str) -> MessageRef {
    MessageRef::new(CHANNEL_ID_BADGE).with_arg("id", VerbatimText::new(channel_id))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use rstest::rstest;

    use super::*;

    fn ftl_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut current = None;
        for line in source.lines() {
            if let Some((id, _)) = line.split_once(" = ").filter(|_| line.starts_with("msg-")) {
                current = Some(id.trim().to_owned());
                found.entry(id.trim().to_owned()).or_default();
            }
            let Some(id) = &current else { continue };
            let mut rest = line;
            while let Some(at) = rest.find('$') {
                rest = &rest[at + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                found.get_mut(id).unwrap().insert(name);
            }
        }
        found
    }

    fn every_constructor() -> Vec<MessageRef> {
        vec![
            MessageRef::new(ENDPOINT_SUMMARY),
            channel_id_badge("UC"),
            MessageRef::new(HEALTH_LIVE_CHAT),
            MessageRef::new(HEALTH_EVENTS),
            MessageRef::new(HEALTH_API_CALLS),
            health_shared_chat_feed(),
            health_viewers_live(),
            health_chat_transport_streaming(),
            health_chat_transport_polling(),
            MessageRef::new(STORED_SIGN_IN_UNREADABLE),
            MessageRef::new(SIGN_IN_DESCRIPTION),
            MessageRef::new(SIGN_IN_CREDENTIALS_MISSING),
            MessageRef::new(CONSENT_PREFIX),
            MessageRef::new(CONSENT_TERMS_LINK),
            MessageRef::new(CONSENT_JOINER),
            MessageRef::new(CONSENT_PRIVACY_LINK),
            MessageRef::new(CONSENT_SUFFIX),
            rate_limited(Duration::from_secs(7)),
            rate_budget_exhausted(),
            quota_exhausted(),
            reauth_required(),
            auth_refused("c"),
            request_refused(500, None),
            request_failed("c"),
            response_unreadable("c"),
            unresolved_reference("title"),
            MessageRef::new(CONDITION_PERMANENT_BAN_ONLY),
            MessageRef::new(CONDITION_TEMPORARY_TIMEOUT_ONLY),
            MessageRef::new(CONDITION_ANY_BAN_TYPE),
        ]
    }

    mod constructors {
        use super::*;

        #[test]
        fn are_catalogued() {
            for message in every_constructor() {
                let code = message.code();
                assert!(
                    YOUTUBE_MESSAGES.codes.contains(code),
                    "{code} not catalogued"
                );
            }
        }

        #[rstest]
        #[case::en(YOUTUBE_MESSAGES.en_ftl)]
        #[case::uk(YOUTUBE_MESSAGES.uk_ftl)]
        fn use_ftl_variables_they_pass(#[case] ftl_source: &str) {
            let ftl = ftl_variables(ftl_source);
            for message in every_constructor() {
                let code = message.code();
                let passed: BTreeSet<String> = message.args().map(|(n, _)| n.to_owned()).collect();
                let used = ftl
                    .get(&code.ftl_key())
                    .unwrap_or_else(|| panic!("{code} missing"));
                assert_eq!(used, &passed, "{code} variables");
            }
        }

        #[test]
        fn carry_upstream_cause_as_detail_never_as_argument() {
            let failure = request_failed("quotaExceeded: daily limit");

            assert_eq!(
                (
                    failure.detail().map(|d| d.as_str()),
                    failure
                        .args()
                        .any(|(_, v)| format!("{v:?}").contains("daily limit")),
                ),
                (Some("quotaExceeded: daily limit"), false)
            );
        }
    }

    mod catalog {
        use super::*;

        #[test]
        fn has_constructor_for_every_code() {
            let produced: BTreeSet<MessageCode> = every_constructor()
                .iter()
                .map(|m| m.code().clone())
                .collect();
            let catalogued: BTreeSet<MessageCode> = YOUTUBE_MESSAGES
                .codes
                .iter()
                .filter(|code| !code.name().starts_with("label_"))
                .cloned()
                .collect();
            assert_eq!(produced, catalogued);
        }

        #[test]
        fn en_and_uk_declare_same_variables() {
            assert_eq!(
                ftl_variables(YOUTUBE_MESSAGES.en_ftl),
                ftl_variables(YOUTUBE_MESSAGES.uk_ftl)
            );
        }
    }
}
