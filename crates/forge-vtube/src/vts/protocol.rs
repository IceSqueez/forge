use serde::{Deserialize, Serialize};
use ulid::Ulid;

use crate::error::VTubeError;

pub(crate) const API_NAME: &str = "VTubeStudioPublicAPI";
pub(crate) const API_VERSION: &str = "1.0";
pub(crate) const API_ERROR_MESSAGE_TYPE: &str = "APIError";
pub(crate) const TOKEN_REQUEST_DENIED_ERROR_ID: i64 = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct VTubeRequest<T> {
    #[serde(rename = "apiName")]
    pub(crate) api_name: String,
    #[serde(rename = "apiVersion")]
    pub(crate) api_version: String,
    #[serde(rename = "requestID")]
    pub(crate) request_id: String,
    #[serde(rename = "messageType")]
    pub(crate) message_type: String,
    pub(crate) data: T,
}

pub(crate) fn new_request<T>(msg_type: &str, data: T) -> VTubeRequest<T> {
    VTubeRequest {
        api_name: API_NAME.to_owned(),
        api_version: API_VERSION.to_owned(),
        request_id: Ulid::generate().to_string(),
        message_type: msg_type.to_owned(),
        data,
    }
}

pub(crate) fn is_reply(message_type: &str) -> bool {
    message_type == API_ERROR_MESSAGE_TYPE || message_type.ends_with("Response")
}

pub(crate) fn check_response(data: &serde_json::Value) -> Result<(), VTubeError> {
    match data.get("errorID").and_then(serde_json::Value::as_i64) {
        Some(error_id) => Err(VTubeError::Rejected {
            error_id,
            message: data["message"]
                .as_str()
                .unwrap_or("no reason given")
                .to_owned(),
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod new_request {
        use super::*;

        #[test]
        fn serializes_vts_wire_fields() {
            let req = new_request(
                "AuthenticationTokenRequest",
                serde_json::json!({ "pluginName": "forge" }),
            );

            let wire = serde_json::to_value(&req).unwrap();

            assert_eq!(
                (
                    &wire["apiName"],
                    &wire["apiVersion"],
                    &wire["requestID"],
                    &wire["messageType"],
                    &wire["data"],
                ),
                (
                    &serde_json::json!("VTubeStudioPublicAPI"),
                    &serde_json::json!("1.0"),
                    &serde_json::json!(req.request_id),
                    &serde_json::json!("AuthenticationTokenRequest"),
                    &serde_json::json!({ "pluginName": "forge" }),
                )
            );
        }

        #[test]
        fn assigns_distinct_request_ids() {
            let a = new_request::<serde_json::Value>("A", serde_json::json!(null));
            let b = new_request::<serde_json::Value>("B", serde_json::json!(null));

            assert_ne!(a.request_id, b.request_id);
        }
    }

    mod check_response {
        use rstest::rstest;

        use super::*;

        fn rejection(data: &serde_json::Value) -> Option<(i64, String)> {
            match check_response(data) {
                Ok(()) => None,
                Err(VTubeError::Rejected { error_id, message }) => Some((error_id, message)),
                Err(other) => Some((i64::MIN, other.to_string())),
            }
        }

        #[rstest]
        #[case::empty_data(serde_json::json!({}))]
        #[case::data_without_error(serde_json::json!({ "hotkeyID": "abc" }))]
        fn accepts_reply_without_error_id(#[case] data: serde_json::Value) {
            assert_eq!(rejection(&data), None);
        }

        #[rstest]
        #[case::with_message(
            serde_json::json!({ "errorID": 100, "message": "no such hotkey" }),
            100,
            "no such hotkey"
        )]
        #[case::without_message(serde_json::json!({ "errorID": 8 }), 8, "no reason given")]
        fn rejects_reply_with_error_id(
            #[case] data: serde_json::Value,
            #[case] error_id: i64,
            #[case] message: &str,
        ) {
            assert_eq!(rejection(&data), Some((error_id, message.to_owned())));
        }
    }
}
