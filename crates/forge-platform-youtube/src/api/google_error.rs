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

    #[test]
    fn summary_joins_the_message_and_the_reason_of_a_google_error() {
        assert_eq!(
            summary(PRECONDITION_FAILED).as_deref(),
            Some("Precondition check failed. - INSERT_FAILED")
        );
    }

    #[test]
    fn summary_keeps_whichever_part_carries_text() {
        for (label, body, expected) in [
            (
                "message only",
                google_error(Some("Live chat ended."), &[]),
                "Live chat ended.",
            ),
            (
                "reason only",
                google_error(None, &[Some("liveChatEnded")]),
                "liveChatEnded",
            ),
            (
                "blank message",
                google_error(Some(" \t\n"), &[Some("liveChatEnded")]),
                "liveChatEnded",
            ),
            (
                "blank reason",
                google_error(Some("Live chat ended."), &[Some("  ")]),
                "Live chat ended.",
            ),
        ] {
            assert_eq!(summary(&body).as_deref(), Some(expected), "{label}");
        }
    }

    #[test]
    fn summary_takes_the_first_reason_that_carries_text() {
        let body = google_error(
            Some("Forbidden"),
            &[None, Some(""), Some(" "), Some("forbidden"), Some("second")],
        );

        assert_eq!(summary(&body).as_deref(), Some("Forbidden - forbidden"));
    }

    #[test]
    fn summary_is_none_for_bodies_that_are_not_a_google_error_with_text() {
        let truncated = &PRECONDITION_FAILED[..PRECONDITION_FAILED.len() / 2];
        let both_blank = google_error(Some(" "), &[Some(""), None]);
        for (label, body) in [
            ("empty", ""),
            ("html", "<html><body>502 Bad Gateway</body></html>"),
            ("truncated", truncated),
            ("other json", r#"{"message":"not google","reason":"x"}"#),
            (
                "oauth error",
                r#"{"error":"invalid_grant","error_description":"Bad Request"}"#,
            ),
            ("empty error", r#"{"error":{}}"#),
            ("blank parts", both_blank.as_str()),
        ] {
            assert_eq!(summary(body), None, "{label}");
        }
    }
}
