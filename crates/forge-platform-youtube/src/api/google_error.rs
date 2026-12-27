use serde::Deserialize;

const PART_SEPARATOR: &str = " - ";

#[derive(Deserialize)]
struct Envelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    message: Option<String>,
    #[serde(default)]
    errors: Vec<ErrorItem>,
}

#[derive(Deserialize)]
struct ErrorItem {
    reason: Option<String>,
}

pub(crate) fn summary(body: &str) -> Option<String> {
    let envelope: Envelope = serde_json::from_str(body).ok()?;
    let message = envelope
        .error
        .message
        .filter(|text| !text.trim().is_empty());
    let reason = envelope
        .error
        .errors
        .into_iter()
        .find_map(|item| item.reason.filter(|text| !text.trim().is_empty()));
    match (message, reason) {
        (Some(message), Some(reason)) => Some(format!("{message}{PART_SEPARATOR}{reason}")),
        (Some(text), None) | (None, Some(text)) => Some(text),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    const PRECONDITION_FAILED: &str = r#"{"error":{"code":400,"message":"Precondition check failed.","errors":[{"message":"Precondition check failed.","domain":"youtube.api.v3.LiveChatModeratorInsertResponse.Error","reason":"INSERT_FAILED"}],"status":"FAILED_PRECONDITION"}}"#;

    fn google_error(message: Option<&str>, reasons: &[Option<&str>]) -> String {
        let errors: Vec<serde_json::Value> = reasons
            .iter()
            .map(|reason| match reason {
                Some(reason) => json!({ "domain": "youtube.api", "reason": reason }),
                None => json!({ "domain": "youtube.api" }),
            })
            .collect();
        let mut error = json!({ "code": 400, "errors": errors });
        if let Some(message) = message {
            error["message"] = json!(message);
        }
        json!({ "error": error }).to_string()
    }

    mod summary {
        use super::*;

        #[test]
        fn joins_message_with_reason() {
            assert_eq!(
                summary(PRECONDITION_FAILED).as_deref(),
                Some("Precondition check failed. - INSERT_FAILED")
            );
        }

        #[rstest]
        #[case::message_only(google_error(Some("Live chat ended."), &[]), "Live chat ended.")]
        #[case::reason_only(google_error(None, &[Some("liveChatEnded")]), "liveChatEnded")]
        #[case::blank_message(google_error(Some(" \t\n"), &[Some("liveChatEnded")]), "liveChatEnded")]
        #[case::blank_reason(google_error(Some("Live chat ended."), &[Some("  ")]), "Live chat ended.")]
        fn keeps_part_with_text(#[case] body: String, #[case] expected: &str) {
            assert_eq!(summary(&body).as_deref(), Some(expected));
        }

        #[test]
        fn takes_first_non_blank_reason() {
            let body = google_error(
                Some("Forbidden"),
                &[None, Some(""), Some(" "), Some("forbidden"), Some("second")],
            );

            assert_eq!(summary(&body).as_deref(), Some("Forbidden - forbidden"));
        }

        #[rstest]
        #[case::empty(String::new())]
        #[case::html("<html><body>502 Bad Gateway</body></html>".to_owned())]
        #[case::truncated(PRECONDITION_FAILED[..PRECONDITION_FAILED.len() / 2].to_owned())]
        #[case::other_json(r#"{"message":"not google","reason":"x"}"#.to_owned())]
        #[case::oauth_error(r#"{"error":"invalid_grant","error_description":"Bad Request"}"#.to_owned())]
        #[case::empty_error(r#"{"error":{}}"#.to_owned())]
        #[case::blank_parts(google_error(Some(" "), &[Some(""), None]))]
        fn is_none_when_body_is_not_google_error_with_text(#[case] body: String) {
            assert_eq!(summary(&body), None);
        }
    }
}
