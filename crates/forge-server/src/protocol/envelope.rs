use crate::access::policy::RequestAccess;
use forge_types::{OverlayCredential, Secret};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct WireEventFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "request", rename_all = "camelCase")]
pub enum WsRequest {
    Auth {
        #[serde(default)]
        token: Option<Secret>,
        #[serde(rename = "overlayCredential", default)]
        overlay_credential: Option<OverlayCredential>,
        #[serde(rename = "previewConnection", default)]
        preview_connection: bool,
    },
    Subscribe {
        events: Vec<WireEventFilter>,
    },
    Unsubscribe {
        events: Vec<WireEventFilter>,
    },
    GetInfo,
    GetActions,
    DoAction {
        #[serde(rename = "actionId")]
        action_id: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    GetGlobals,
    GetGlobal {
        name: String,
    },
    SetGlobal {
        name: String,
        value: serde_json::Value,
        #[serde(default)]
        persisted: bool,
    },
    GetUserGlobals {
        #[serde(rename = "broadcasterId")]
        broadcaster_id: String,
        #[serde(rename = "userId", default)]
        user_id: Option<String>,
    },
    TriggerCodeEvent {
        name: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    GetEvents {
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        since: Option<String>,
    },
    ReplayEvent {
        #[serde(rename = "eventId")]
        event_id: String,
    },
    GetActiveViewers,
    GetOverlayFiles {
        #[serde(default)]
        recursive: bool,
    },
}

impl WsRequest {
    pub(crate) const fn access(&self) -> RequestAccess {
        match self {
            Self::Auth { .. } => RequestAccess::Open,
            Self::Subscribe { .. }
            | Self::Unsubscribe { .. }
            | Self::GetInfo
            | Self::GetActions
            | Self::GetGlobals
            | Self::GetGlobal { .. }
            | Self::GetUserGlobals { .. }
            | Self::GetEvents { .. }
            | Self::GetActiveViewers
            | Self::GetOverlayFiles { .. } => RequestAccess::Read,
            Self::DoAction { .. }
            | Self::SetGlobal { .. }
            | Self::TriggerCodeEvent { .. }
            | Self::ReplayEvent { .. } => RequestAccess::Write,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsErrorCode {
    Unauthenticated,
    AuthFailed,
    NotFound,
    InvalidPayload,
    RuntimeError,
    TooManySubscriptions,
}

impl WsErrorCode {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Unauthenticated => "UNAUTHENTICATED",
            Self::AuthFailed => "AUTH_FAILED",
            Self::NotFound => "NOT_FOUND",
            Self::InvalidPayload => "INVALID_PAYLOAD",
            Self::RuntimeError => "RUNTIME_ERROR",
            Self::TooManySubscriptions => "TOO_MANY_SUBSCRIPTIONS",
        }
    }
}

#[derive(Debug)]
pub(crate) enum WsResponse {
    Ok(serde_json::Value),
    Error { code: WsErrorCode, message: String },
}

impl WsResponse {
    pub(crate) fn error(code: WsErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub struct WsEnvelope<T> {
    pub(crate) id: Option<serde_json::Value>,
    pub inner: T,
}

impl<'de> Deserialize<'de> for WsEnvelope<WsRequest> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        let mut map: serde_json::Map<String, serde_json::Value> =
            Deserialize::deserialize(deserializer)?;
        let id = match map.remove("id") {
            Some(scalar @ (serde_json::Value::String(_) | serde_json::Value::Number(_))) => {
                Some(scalar)
            }
            _ => None,
        };
        let inner =
            WsRequest::deserialize(serde_json::Value::Object(map)).map_err(D::Error::custom)?;
        Ok(Self { id, inner })
    }
}

const ENVELOPE_KEYS: [&str; 3] = ["id", "status", "error"];

pub(crate) fn merge_payload(
    frame: &mut serde_json::Map<String, serde_json::Value>,
    data: &serde_json::Value,
) {
    if let serde_json::Value::Object(fields) = data {
        for (key, value) in fields {
            if !ENVELOPE_KEYS.contains(&key.as_str()) {
                frame.insert(key.clone(), value.clone());
            }
        }
    }
}

pub(crate) fn serialize_response_frame(envelope: &WsEnvelope<WsResponse>) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "id".into(),
        envelope.id.clone().unwrap_or(serde_json::Value::Null),
    );
    match &envelope.inner {
        WsResponse::Ok(data) => {
            map.insert("status".into(), "ok".into());
            merge_payload(&mut map, data);
        }
        WsResponse::Error { code, message } => {
            map.insert("status".into(), "error".into());
            let mut err = serde_json::Map::new();
            err.insert("code".into(), code.as_str().into());
            err.insert("message".into(), message.clone().into());
            map.insert("error".into(), serde_json::Value::Object(err));
        }
    }
    serde_json::Value::Object(map)
}

#[cfg(test)]
mod tests {
    use forge_overlay::PREVIEW_CONNECTION_FIELD;
    use rstest::rstest;

    use super::{WsEnvelope, WsRequest, WsResponse, serialize_response_frame};

    fn envelope_of(id: serde_json::Value) -> WsEnvelope<WsRequest> {
        serde_json::from_value(serde_json::json!({ "id": id, "request": "getInfo" }))
            .expect("a getInfo frame")
    }

    fn auth_frame() -> serde_json::Value {
        serde_json::json!({
            "id": "1",
            "request": "auth",
            "token": BEARER,
            "overlayCredential": CREDENTIAL,
        })
    }

    const BEARER: &str = "fg_bearer-frame-sentinel";
    const CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";

    mod response {
        use super::*;

        #[rstest]
        #[case::string(serde_json::json!("abc"), serde_json::json!("abc"))]
        #[case::integer(serde_json::json!(7), serde_json::json!(7))]
        #[case::float(serde_json::json!(1.5), serde_json::json!(1.5))]
        #[case::bool(serde_json::json!(true), serde_json::Value::Null)]
        #[case::object(serde_json::json!({ "a": 1 }), serde_json::Value::Null)]
        #[case::null(serde_json::Value::Null, serde_json::Value::Null)]
        fn echoes_only_string_or_numeric_id(
            #[case] sent: serde_json::Value,
            #[case] echoed: serde_json::Value,
        ) {
            let frame = serialize_response_frame(&WsEnvelope {
                id: envelope_of(sent).id,
                inner: WsResponse::Ok(serde_json::json!({})),
            });

            assert_eq!(frame["id"], echoed);
        }

        #[test]
        fn envelope_fields_win_over_payload_keys() {
            let frame = serialize_response_frame(&WsEnvelope {
                id: Some(serde_json::json!(7)),
                inner: WsResponse::Ok(serde_json::json!({
                    "id": "from-the-payload",
                    "status": "error",
                    "error": "from-the-payload",
                    "value": 1,
                })),
            });

            assert_eq!(
                frame,
                serde_json::json!({ "id": 7, "status": "ok", "value": 1 })
            );
        }
    }

    mod auth_frame {
        use super::*;

        #[rstest]
        #[case::absent(None, false)]
        #[case::declined(Some(false), false)]
        #[case::claimed(Some(true), true)]
        fn reads_preview_claim(#[case] claimed: Option<bool>, #[case] expected: bool) {
            let mut frame = auth_frame();
            if let Some(value) = claimed {
                frame[PREVIEW_CONNECTION_FIELD] = serde_json::Value::Bool(value);
            }

            let parsed: WsEnvelope<WsRequest> =
                serde_json::from_value(frame).expect("an auth frame an overlay page can send");

            assert!(matches!(
                parsed.inner,
                WsRequest::Auth { preview_connection, .. } if preview_connection == expected
            ));
        }

        #[rstest]
        #[case::bearer(BEARER)]
        #[case::overlay_credential(CREDENTIAL)]
        fn debug_omits_secret(#[case] secret: &str) {
            let parsed: WsEnvelope<WsRequest> =
                serde_json::from_value(auth_frame()).expect("an auth frame");

            let rendered = format!("{:?} {:#?}", parsed.inner, parsed.inner);

            assert!(!rendered.contains(secret), "leaked: {rendered}");
        }

        #[test]
        fn hands_over_exact_token_and_credential() {
            let parsed: WsEnvelope<WsRequest> = serde_json::from_value(serde_json::json!({
                "id": "1",
                "request": "auth",
                "token": "fg_sent",
                "overlayCredential": "page-sent",
            }))
            .expect("an auth frame");

            let WsRequest::Auth {
                token,
                overlay_credential,
                ..
            } = parsed.inner
            else {
                panic!("a frame requesting auth parsed as something else");
            };
            assert_eq!(
                (
                    token.as_ref().map(forge_types::Secret::expose),
                    overlay_credential
                        .as_ref()
                        .map(forge_types::OverlayCredential::expose)
                ),
                (Some("fg_sent"), Some("page-sent"))
            );
        }
    }
}
