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
