use crate::error::TwitchError;
use forge_types::{MessageRef, SubActionOutcome};

use crate::bot_account::BotUnavailable;
use crate::chat::{MAX_MESSAGE_LEN, MAX_WHISPER_CHARS};
use crate::vocabulary::messages;

pub(crate) fn helix_message(error: &TwitchError) -> MessageRef {
    match error {
        TwitchError::RateLimited | TwitchError::ModerationThrottled => messages::rate_limited(),
        TwitchError::ReauthRequired => messages::reauth_required(),
        TwitchError::Credentials(detail) => messages::credentials_unavailable(detail),
        TwitchError::Http { status, .. } => messages::request_refused(*status),
        TwitchError::Transport(detail)
        | TwitchError::SendFailed(detail)
        | TwitchError::SendUnconfirmed(detail)
        | TwitchError::SendRefused(detail) => messages::request_failed(detail),
        TwitchError::UndecodableResponse(detail) => messages::response_unreadable(detail),
        TwitchError::UserNotFound { login } => messages::user_not_found(login),
        TwitchError::MessageTooLong => messages::message_too_long(MAX_MESSAGE_LEN),
        TwitchError::NotConnected => messages::chat_not_connected(),
        TwitchError::MessageDropped { code, message } => messages::message_dropped(code, message),
        TwitchError::MessageForbidden(detail) => messages::message_forbidden(detail),
        TwitchError::WhisperRecipientEmpty => messages::recipient_empty(),
        TwitchError::WhisperMessageEmpty => messages::message_empty(),
        TwitchError::WhisperTooLong => messages::message_too_long(MAX_WHISPER_CHARS),
        TwitchError::RecipientRejectsWhispers => messages::recipient_rejects_whispers(),
        TwitchError::BotNotConnected(reason) => bot_unavailable_message(*reason),
        TwitchError::BotPhoneUnverified => messages::bot_phone_unverified(),
        TwitchError::BotNotModerator => messages::bot_not_moderator(),
        TwitchError::PermissionDenied(detail) => messages::permission_denied(detail),
        TwitchError::ShoutoutCooldown { retry_after } => messages::shoutout_cooldown(*retry_after),
        TwitchError::NotSignedIn => messages::credentials_unavailable(&error.to_string()),
        other => messages::request_failed(&other.to_string()),
    }
}

pub(crate) fn failed(error: &TwitchError) -> SubActionOutcome {
    SubActionOutcome::Failed(helix_message(error).into())
}

pub(crate) fn outcome<T>(result: &Result<T, TwitchError>) -> SubActionOutcome {
    match result {
        Ok(_) => SubActionOutcome::Success,
        Err(error) => failed(error),
    }
}

fn bot_unavailable_message(reason: BotUnavailable) -> MessageRef {
    match reason {
        BotUnavailable::NotConnected => messages::bot_not_signed_in(),
        BotUnavailable::ReauthRequired => messages::bot_reauth_required(),
        BotUnavailable::StorageFailure => messages::bot_credentials_unreadable(),
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{MessageArg, UserText, VerbatimText};
    use rstest::rstest;

    use super::*;

    fn code(message: &MessageRef) -> String {
        message.code().to_string()
    }

    fn detail(message: &MessageRef) -> Option<&str> {
        message.detail().map(|d| d.as_str())
    }

    mod helix_message {
        use super::*;

        #[rstest]
        #[case::rate_limited(TwitchError::RateLimited, "twitch.rate_limited", None)]
        #[case::moderation_throttled(TwitchError::ModerationThrottled, "twitch.rate_limited", None)]
        #[case::reauth_required(TwitchError::ReauthRequired, "twitch.reauth_required", None)]
        #[case::credentials(
            TwitchError::Credentials("keyring locked".into()),
            "twitch.credentials_unavailable",
            Some("keyring locked")
        )]
        #[case::transport(
            TwitchError::Transport("connection reset".into()),
            "twitch.request_failed",
            Some("connection reset")
        )]
        #[case::send_failed(
            TwitchError::SendFailed("socket closed".into()),
            "twitch.request_failed",
            Some("socket closed")
        )]
        #[case::send_refused(
            TwitchError::SendRefused("HTTP 400: offline".into()),
            "twitch.request_failed",
            Some("HTTP 400: offline")
        )]
        #[case::undecodable_response(
            TwitchError::UndecodableResponse("expected object".into()),
            "twitch.response_unreadable",
            Some("expected object")
        )]
        #[case::chat_not_connected(TwitchError::NotConnected, "twitch.chat_not_connected", None)]
        #[case::message_forbidden(
            TwitchError::MessageForbidden("followers only".into()),
            "twitch.message_forbidden",
            Some("followers only")
        )]
        #[case::recipient_empty(TwitchError::WhisperRecipientEmpty, "twitch.recipient_empty", None)]
        #[case::message_empty(TwitchError::WhisperMessageEmpty, "twitch.message_empty", None)]
        #[case::recipient_rejects_whispers(
            TwitchError::RecipientRejectsWhispers,
            "twitch.recipient_rejects_whispers",
            None
        )]
        #[case::bot_not_signed_in(
            TwitchError::BotNotConnected(BotUnavailable::NotConnected),
            "twitch.bot_not_signed_in",
            None
        )]
        #[case::bot_reauth_required(
            TwitchError::BotNotConnected(BotUnavailable::ReauthRequired),
            "twitch.bot_reauth_required",
            None
        )]
        #[case::bot_credentials_unreadable(
            TwitchError::BotNotConnected(BotUnavailable::StorageFailure),
            "twitch.bot_credentials_unreadable",
            None
        )]
        #[case::bot_phone_unverified(
            TwitchError::BotPhoneUnverified,
            "twitch.bot_phone_unverified",
            None
        )]
        #[case::bot_not_moderator(TwitchError::BotNotModerator, "twitch.bot_not_moderator", None)]
        #[case::permission_denied(
            TwitchError::PermissionDenied("HTTP 403: no".into()),
            "twitch.permission_denied",
            Some("HTTP 403: no")
        )]
        fn maps_error_to_code_with_detail(
            #[case] error: TwitchError,
            #[case] expected_code: &str,
            #[case] expected_detail: Option<&str>,
        ) {
            let message = helix_message(&error);

            assert_eq!(
                (code(&message), detail(&message)),
                (expected_code.to_owned(), expected_detail)
            );
        }

        #[test]
        fn refused_request_carries_status_without_detail() {
            let message = helix_message(&TwitchError::Http {
                status: 418,
                body: "teapot".into(),
            });

            assert_eq!(
                (code(&message), message.arg("status"), detail(&message)),
                (
                    "twitch.request_refused".to_owned(),
                    Some(&MessageArg::Int(418)),
                    None
                )
            );
        }

        #[test]
        fn unknown_login_carries_login() {
            let message = helix_message(&TwitchError::UserNotFound {
                login: "ghost_viewer".to_owned(),
            });

            assert_eq!(
                (code(&message), message.arg("login")),
                (
                    "twitch.user_not_found".to_owned(),
                    Some(&MessageArg::Verbatim(VerbatimText::new("ghost_viewer")))
                )
            );
        }

        #[rstest]
        #[case::chat_message(TwitchError::MessageTooLong, MAX_MESSAGE_LEN)]
        #[case::whisper(TwitchError::WhisperTooLong, MAX_WHISPER_CHARS)]
        fn over_long_text_carries_its_limit(#[case] error: TwitchError, #[case] limit: usize) {
            let message = helix_message(&error);

            assert_eq!(
                (code(&message), message.arg("limit")),
                (
                    "twitch.message_too_long".to_owned(),
                    Some(&MessageArg::Int(limit as i64))
                )
            );
        }

        #[test]
        fn dropped_message_carries_drop_code_with_detail() {
            let message = helix_message(&TwitchError::MessageDropped {
                code: "msg_duplicate".into(),
                message: "duplicate".into(),
            });

            assert_eq!(
                (code(&message), message.arg("code"), detail(&message)),
                (
                    "twitch.message_dropped".to_owned(),
                    Some(&MessageArg::Verbatim(VerbatimText::new("msg_duplicate"))),
                    Some("duplicate")
                )
            );
        }

        #[test]
        fn shoutout_cooldown_carries_seconds() {
            let message = helix_message(&TwitchError::ShoutoutCooldown {
                retry_after: std::time::Duration::from_secs(90),
            });

            assert_eq!(
                (code(&message), message.arg("seconds")),
                (
                    "twitch.shoutout_cooldown".to_owned(),
                    Some(&MessageArg::Int(90))
                )
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn failure_wraps_mapped_message() {
            let error = || TwitchError::Http {
                status: reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                body: "boom".into(),
            };

            assert_eq!(
                outcome::<()>(&Err(error())),
                SubActionOutcome::Failed(UserText::Message(helix_message(&error())))
            );
        }

        #[test]
        fn ok_is_success() {
            assert_eq!(outcome(&Ok(())), SubActionOutcome::Success);
        }
    }
}
