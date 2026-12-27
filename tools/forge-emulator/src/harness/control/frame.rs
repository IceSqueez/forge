use forge_events::Event;
use serde_json::{Map, Value};

use super::event::decode_push;

#[derive(Debug, Clone)]
pub enum Observation {
    Event(Event),
    Dropped(u64),
    Undecodable { frame: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) code: Option<String>,
    pub(crate) message: String,
}

pub(crate) type ResponseOutcome = Result<Map<String, Value>, Refusal>;

#[derive(Debug)]
pub(crate) enum InboundFrame {
    Response {
        id: Option<String>,
        outcome: ResponseOutcome,
    },
    Observation(Observation),
}

pub(crate) fn classify(text: &str) -> InboundFrame {
    let undecodable = |reason: String| {
        InboundFrame::Observation(Observation::Undecodable {
            frame: text.to_owned(),
            reason,
        })
    };
    let mut fields = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(fields)) => fields,
        Ok(_) => return undecodable("frame is not a JSON object".to_owned()),
        Err(e) => return undecodable(e.to_string()),
    };
    if let Some(status) = fields.remove("status") {
        return decode_response(fields, &status)
            .unwrap_or_else(|UndecodableFrame(reason)| undecodable(reason));
    }
    if let Some(dropped) = fields.get("dropped") {
        return match dropped.as_u64() {
            Some(count) => InboundFrame::Observation(Observation::Dropped(count)),
            None => undecodable(format!("dropped count is not a count: {dropped}")),
        };
    }
    if fields.contains_key("event") {
        return match decode_push(Value::Object(fields)) {
            Ok(event) => InboundFrame::Observation(Observation::Event(event)),
            Err(e) => undecodable(e.to_string()),
        };
    }
    undecodable("frame matches no known shape".to_owned())
}

struct UndecodableFrame(String);

fn decode_response(
    mut fields: Map<String, Value>,
    status: &Value,
) -> Result<InboundFrame, UndecodableFrame> {
    let id = match fields.remove("id") {
        Some(Value::String(id)) => Some(id),
        Some(Value::Null) | None => None,
        Some(other) => {
            return Err(UndecodableFrame(format!(
                "response id is not a string: {other}"
            )));
        }
    };
    let outcome = match status.as_str() {
        Some("ok") => Ok(fields),
        Some("error") => Err(refusal(fields.remove("error"))),
        _ => {
            return Err(UndecodableFrame(format!(
                "unknown response status: {status}"
            )));
        }
    };
    Ok(InboundFrame::Response { id, outcome })
}

fn refusal(error: Option<Value>) -> Refusal {
    let error = error.unwrap_or(Value::Null);
    let code = error.get("code").and_then(Value::as_str).map(str::to_owned);
    let message = match error.get("message").and_then(Value::as_str) {
        Some(message) => message.to_owned(),
        None => error.to_string(),
    };
    Refusal { code, message }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use rstest::rstest;

    fn response(text: &str) -> (Option<String>, ResponseOutcome) {
        match classify(text) {
            InboundFrame::Response { id, outcome } => (id, outcome),
            InboundFrame::Observation(observation) => {
                panic!("{text} classified as observation {observation:?}")
            }
        }
    }

    fn fields(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    mod response {
        use super::*;

        #[rstest]
        #[case::ok_with_fields(
            r#"{"id":"emu-1","status":"ok","authenticated":true}"#,
            Some("emu-1"),
            Ok(fields(json!({ "authenticated": true })))
        )]
        #[case::ok_without_fields(r#"{"id":"emu-2","status":"ok"}"#, Some("emu-2"), Ok(Map::new()))]
        #[case::error_with_null_id(
            r#"{"id":null,"status":"error","error":{"code":"INVALID_PAYLOAD","message":"unknown variant"}}"#,
            None,
            Err(Refusal {
                code: Some("INVALID_PAYLOAD".to_owned()),
                message: "unknown variant".to_owned(),
            })
        )]
        #[case::error_without_code(
            r#"{"status":"error","error":{"message":"no code"}}"#,
            None,
            Err(Refusal { code: None, message: "no code".to_owned() })
        )]
        #[case::error_without_message(
            r#"{"id":"emu-3","status":"error","error":{"code":"X"}}"#,
            Some("emu-3"),
            Err(Refusal { code: Some("X".to_owned()), message: r#"{"code":"X"}"#.to_owned() })
        )]
        fn yields_correlation_id_with_outcome(
            #[case] text: &str,
            #[case] expected_id: Option<&str>,
            #[case] expected_outcome: ResponseOutcome,
        ) {
            let (id, outcome) = response(text);
            assert_eq!((id.as_deref(), outcome), (expected_id, expected_outcome));
        }
    }

    mod drop_notice {
        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::one(1)]
        #[case::max(u64::MAX)]
        fn carries_lost_count(#[case] count: u64) {
            let text = json!({ "dropped": count }).to_string();
            assert!(
                matches!(classify(&text), InboundFrame::Observation(Observation::Dropped(n)) if n == count),
                "{text}"
            );
        }
    }

    mod decode {
        use super::*;

        #[rstest]
        #[case::not_json("not json")]
        #[case::array("[1,2]")]
        #[case::string(r#""ok""#)]
        #[case::unknown_status(r#"{"id":"emu-1","status":"maybe"}"#)]
        #[case::numeric_id(r#"{"id":5,"status":"ok"}"#)]
        #[case::negative_drop_count(r#"{"dropped":-1}"#)]
        #[case::text_drop_count(r#"{"dropped":"3"}"#)]
        #[case::unknown_frame(r#"{"frame":"reload"}"#)]
        #[case::push_without_type(
            r#"{"timeStamp":"2026-09-13T12:00:00Z","event":{"source":"twitch"},"data":{}}"#
        )]
        #[case::empty_object("{}")]
        fn marks_undecodable(#[case] text: &str) {
            assert!(
                matches!(
                    classify(text),
                    InboundFrame::Observation(Observation::Undecodable { ref frame, .. }) if frame == text
                ),
                "{text}"
            );
        }
    }
}
