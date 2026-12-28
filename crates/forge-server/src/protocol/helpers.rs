use std::collections::HashSet;
use std::str::FromStr;

use forge_types::{ArgStack, Variant};

use crate::delivery::bus_adapter::EventFilter;

use super::envelope::{WireEventFilter, WsErrorCode, WsResponse};

const RUNTIME_FAILURE_MESSAGE: &str = "the request could not be completed";

#[derive(Debug, thiserror::Error)]
#[error("unknown event source: {0}")]
pub(crate) struct UnknownEventSource(String);

pub(crate) fn parse_wire_filters(
    filters: &[WireEventFilter],
) -> Result<HashSet<EventFilter>, UnknownEventSource> {
    filters.iter().map(parse_wire_filter).collect()
}

fn parse_wire_filter(wf: &WireEventFilter) -> Result<EventFilter, UnknownEventSource> {
    let source = match wf.source.as_deref() {
        None | Some("*") => None,
        Some(s) => Some(
            serde_json::from_value(serde_json::Value::String(s.to_owned()))
                .map_err(|_| UnknownEventSource(s.to_owned()))?,
        ),
    };
    let kind = match wf.kind.as_deref() {
        None | Some("*") => None,
        Some(k) => Some(k.to_owned()),
    };
    Ok(EventFilter::new(source, kind))
}

pub(super) const MAX_CODE_EVENT_NAME_LEN: usize = 64;

pub(crate) fn valid_code_event_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_CODE_EVENT_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn json_kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

pub(crate) fn build_arg_stack(args: serde_json::Value) -> ArgStack {
    let obj = match args {
        serde_json::Value::Object(m) => m,
        serde_json::Value::Null => return ArgStack::new(),
        other => {
            tracing::warn!(
                shape = json_kind(&other),
                "action args ignored: not a JSON object"
            );
            return ArgStack::new();
        }
    };
    let received = obj.len();
    let accepted: Vec<(String, Variant)> = obj
        .into_iter()
        .filter_map(|(key, value)| {
            Variant::from_plain_json(value)
                .ok()
                .map(|variant| (key, variant))
        })
        .collect();
    let dropped = received - accepted.len();
    if dropped > 0 {
        tracing::warn!(dropped, "action args dropped: not representable");
    }
    accepted
        .into_iter()
        .fold(ArgStack::new(), |stack, (k, v)| stack.set(k, v))
}

pub(super) fn runtime_failure(error: &impl std::fmt::Display) -> WsResponse {
    tracing::warn!(%error, "websocket request failed");
    WsResponse::error(
        WsErrorCode::RuntimeError,
        RUNTIME_FAILURE_MESSAGE.to_owned(),
    )
}

pub(super) fn parse_id<T: FromStr>(raw: &str, refusal: &str) -> Result<T, WsResponse> {
    raw.parse()
        .map_err(|_| WsResponse::error(WsErrorCode::InvalidPayload, refusal.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod runtime_failure {
        use super::*;

        #[test]
        fn hides_cause_from_client() {
            let response = runtime_failure(&"/home/streamer/forge/forge.db is locked");

            assert!(matches!(
                response,
                WsResponse::Error { code: WsErrorCode::RuntimeError, ref message }
                    if message == RUNTIME_FAILURE_MESSAGE
            ));
        }
    }

    mod code_event_name {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::one_under_the_cap(MAX_CODE_EVENT_NAME_LEN - 1, true)]
        #[case::at_the_cap(MAX_CODE_EVENT_NAME_LEN, true)]
        #[case::one_over_the_cap(MAX_CODE_EVENT_NAME_LEN + 1, false)]
        fn length_is_capped(#[case] len: usize, #[case] accepted: bool) {
            assert_eq!(valid_code_event_name(&"a".repeat(len)), accepted);
        }
    }
}
