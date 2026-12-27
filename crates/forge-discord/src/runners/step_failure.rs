use forge_types::{MessageRef, SubActionOutcome};

use crate::error::{DiscordError, ValidationFault};
use crate::vocabulary::messages;

pub(crate) fn message(error: &DiscordError) -> MessageRef {
    match error {
        DiscordError::Connect(text) => messages::network_failed(text),
        DiscordError::RateLimited { retry_after } => messages::rate_limited(*retry_after),
        DiscordError::WebhookNotFound { name } => messages::webhook_not_found(name),
        DiscordError::Validation(fault) => validation_message(fault),
        DiscordError::Serde(source) => messages::serialization_failed(&source.to_string()),
        DiscordError::Credential(text) => messages::credential_failed(text),
        DiscordError::BadResponse { status, .. } => messages::http_rejected(*status),
    }
}

fn validation_message(fault: &ValidationFault) -> MessageRef {
    match fault {
        ValidationFault::ColorOutOfRange { color } => messages::embed_color_out_of_range(*color),
        ValidationFault::TooManyFields { count, max } => {
            messages::embed_too_many_fields(*count, *max)
        }
        ValidationFault::PartTooLong { part, length, max } => {
            messages::embed_part_too_long(part, *length, *max)
        }
        ValidationFault::TotalTooLong { total, max } => {
            messages::embed_total_too_long(*total, *max)
        }
        ValidationFault::ControlCharacter { part } => messages::embed_control_character(part),
        ValidationFault::ImageUrlScheme { part } => messages::embed_image_url_scheme(part),
        ValidationFault::MessageIdNotSnowflake => messages::message_id_invalid(),
        ValidationFault::NotWebhookEndpoint => messages::not_webhook_endpoint(),
        ValidationFault::WebhookNameEmpty => messages::webhook_name_empty(),
        ValidationFault::WebhookNameTaken { name } => messages::webhook_name_taken(name),
        ValidationFault::ContentTooLong { length, max } => {
            messages::content_too_long(*length, *max)
        }
        ValidationFault::NothingToEdit => messages::nothing_to_edit(),
        ValidationFault::BodyEncoding(text) => messages::body_encoding_failed(text),
    }
}

impl DiscordError {
    pub fn user_message(&self) -> MessageRef {
        message(self)
    }
}

pub(crate) fn failed(error: &DiscordError) -> SubActionOutcome {
    SubActionOutcome::Failed(message(error).into())
}

pub(crate) fn outcome<T>(result: &Result<T, DiscordError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => failed(error),
    }
}
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use forge_types::{MessageArg, UserText, VerbatimText};
    use rstest::rstest;

    use super::*;

    fn verbatim(text: &str) -> MessageArg {
        MessageArg::Verbatim(VerbatimText::new(text))
    }

    fn serde_error() -> serde_json::Error {
        serde_json::from_str::<serde_json::Value>("{").unwrap_err()
    }

    mod message {
        use super::*;

        #[rstest]
        #[case::connect(
            DiscordError::Connect("dns failure".to_owned()),
            "msg-discord-network_failed",
            Some("dns failure".to_owned())
        )]
        #[case::rate_limited(
            DiscordError::RateLimited { retry_after: Duration::from_secs_f64(2.5) },
            "msg-discord-rate_limited",
            None
        )]
        #[case::webhook_not_found(
            DiscordError::WebhookNotFound { name: "alerts".to_owned() },
            "msg-discord-webhook_not_found",
            None
        )]
        #[case::validation(
            DiscordError::Validation(ValidationFault::WebhookNameEmpty),
            "msg-discord-webhook_name_empty",
            None
        )]
        #[case::serde(
            DiscordError::Serde(serde_error()),
            "msg-discord-serialization_failed",
            Some(serde_error().to_string())
        )]
        #[case::credential(
            DiscordError::Credential("keystore locked".to_owned()),
            "msg-discord-credential_failed",
            Some("keystore locked".to_owned())
        )]
        #[case::bad_response(
            DiscordError::BadResponse { status: 400 },
            "msg-discord-http_rejected",
            None
        )]
        fn maps_error_to_code_with_upstream_detail(
            #[case] error: DiscordError,
            #[case] expected_key: &str,
            #[case] expected_detail: Option<String>,
        ) {
            let mapped = message(&error);

            assert_eq!(
                (
                    mapped.code().ftl_key(),
                    mapped.detail().map(|d| d.as_str().to_owned())
                ),
                (expected_key.to_owned(), expected_detail)
            );
        }

        #[rstest]
        #[case::color_out_of_range(
            ValidationFault::ColorOutOfRange { color: 0x1000000 },
            "msg-discord-embed_color_out_of_range",
            vec![("color", verbatim("0x1000000"))]
        )]
        #[case::too_many_fields(
            ValidationFault::TooManyFields { count: 26, max: 25 },
            "msg-discord-embed_too_many_fields",
            vec![("count", MessageArg::Int(26)), ("max", MessageArg::Int(25))]
        )]
        #[case::part_too_long(
            ValidationFault::PartTooLong { part: "title", length: 300, max: 256 },
            "msg-discord-embed_part_too_long",
            vec![("part", verbatim("title")), ("length", MessageArg::Int(300)), ("max", MessageArg::Int(256))]
        )]
        #[case::total_too_long(
            ValidationFault::TotalTooLong { total: 7000, max: 6000 },
            "msg-discord-embed_total_too_long",
            vec![("total", MessageArg::Int(7000)), ("max", MessageArg::Int(6000))]
        )]
        #[case::control_character(
            ValidationFault::ControlCharacter { part: "footer" },
            "msg-discord-embed_control_character",
            vec![("part", verbatim("footer"))]
        )]
        #[case::image_url_scheme(
            ValidationFault::ImageUrlScheme { part: "image_url" },
            "msg-discord-embed_image_url_scheme",
            vec![("part", verbatim("image_url"))]
        )]
        #[case::message_id_not_snowflake(
            ValidationFault::MessageIdNotSnowflake,
            "msg-discord-message_id_invalid",
            vec![]
        )]
        #[case::not_webhook_endpoint(
            ValidationFault::NotWebhookEndpoint,
            "msg-discord-not_webhook_endpoint",
            vec![]
        )]
        #[case::webhook_name_empty(
            ValidationFault::WebhookNameEmpty,
            "msg-discord-webhook_name_empty",
            vec![]
        )]
        #[case::webhook_name_taken(
            ValidationFault::WebhookNameTaken { name: "alerts".to_owned() },
            "msg-discord-webhook_name_taken",
            vec![("webhook", verbatim("alerts"))]
        )]
        #[case::content_too_long(
            ValidationFault::ContentTooLong { length: 2001, max: 2000 },
            "msg-discord-content_too_long",
            vec![("length", MessageArg::Int(2001)), ("max", MessageArg::Int(2000))]
        )]
        #[case::nothing_to_edit(
            ValidationFault::NothingToEdit,
            "msg-discord-nothing_to_edit",
            vec![]
        )]
        fn maps_fault_to_code_with_typed_args(
            #[case] fault: ValidationFault,
            #[case] expected_key: &str,
            #[case] expected_args: Vec<(&'static str, MessageArg)>,
        ) {
            let mapped = message(&DiscordError::Validation(fault));
            let args: BTreeMap<&str, MessageArg> = mapped
                .args()
                .map(|(name, value)| (name, value.clone()))
                .collect();

            assert_eq!(
                (mapped.code().ftl_key(), args, mapped.detail().is_none()),
                (
                    expected_key.to_owned(),
                    expected_args.into_iter().collect(),
                    true
                )
            );
        }

        #[test]
        fn body_encoding_fault_carries_text_as_detail() {
            let mapped = message(&DiscordError::Validation(ValidationFault::BodyEncoding(
                "invalid utf-8".to_owned(),
            )));

            assert_eq!(
                (
                    mapped.code().ftl_key(),
                    mapped.detail().map(|d| d.as_str().to_owned())
                ),
                (
                    "msg-discord-body_encoding_failed".to_owned(),
                    Some("invalid utf-8".to_owned())
                )
            );
        }

        #[test]
        fn rate_limit_carries_wait_as_numeric_arg() {
            let mapped = message(&DiscordError::RateLimited {
                retry_after: Duration::from_secs_f64(2.5),
            });

            assert!(matches!(mapped.arg("seconds"), Some(MessageArg::Float(_))));
        }

        #[test]
        fn bad_response_carries_status_without_detail() {
            let mapped = message(&DiscordError::BadResponse { status: 502 });

            assert_eq!(
                (mapped.arg("status"), mapped.detail().is_none()),
                (Some(&MessageArg::Int(502)), true)
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn failed_result_becomes_catalogued_failure() {
            let failed_outcome = outcome::<()>(&Err(DiscordError::Connect("x".to_owned())));

            assert!(matches!(
                failed_outcome,
                SubActionOutcome::Failed(UserText::Message(ref m))
                    if m.code().ftl_key() == "msg-discord-network_failed"
            ));
        }

        #[test]
        fn ok_result_succeeds() {
            assert_eq!(outcome(&Ok(())), SubActionOutcome::Success);
        }
    }
}
