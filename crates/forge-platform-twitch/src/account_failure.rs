use forge_types::{MessageRef, VerbatimText};

use crate::error::TwitchError;
use crate::step_failure::helix_message;
use crate::vocabulary::messages;

impl TwitchError {
    pub fn bot_sign_in_failure(&self) -> Option<MessageRef> {
        match self {
            Self::BotLoginCancelled => None,
            Self::SameAsBroadcaster => Some(messages::bot_sign_in_same_account()),
            Self::BotLoginDenied => Some(messages::bot_sign_in_denied()),
            Self::BotLoginExpired => Some(messages::bot_sign_in_expired()),
            other => Some(messages::bot_sign_in_failed(helix_message(other))),
        }
    }

    pub fn bot_sign_out_failure(&self) -> MessageRef {
        messages::bot_sign_out_failed(helix_message(self))
    }

    pub fn moderator_change_failure(&self) -> MessageRef {
        match self {
            Self::BotNotSignedIn => messages::moderator_change_no_bot(),
            Self::BroadcasterReauthRequired => messages::moderator_change_streamer_reauth(),
            Self::BotBanned => messages::moderator_change_bot_banned(),
            Self::BotIsVip => messages::moderator_change_bot_vip(),
            Self::ModeratorRefused(reason) => messages::moderator_change_refused(reason),
            Self::ModeratorUnavailable(reason) => {
                messages::moderator_change_unavailable(VerbatimText::new(reason.as_str()).into())
            }
            other => messages::moderator_change_unavailable(helix_message(other).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod bot_sign_in_failure {
        use super::*;

        #[test]
        fn stays_silent_when_login_cancelled() {
            assert_eq!(TwitchError::BotLoginCancelled.bot_sign_in_failure(), None);
        }

        #[rstest]
        #[case::same_account(TwitchError::SameAsBroadcaster, messages::bot_sign_in_same_account())]
        #[case::denied(TwitchError::BotLoginDenied, messages::bot_sign_in_denied())]
        #[case::expired(TwitchError::BotLoginExpired, messages::bot_sign_in_expired())]
        #[case::other_cause_wrapped(
            TwitchError::ReauthRequired,
            messages::bot_sign_in_failed(messages::reauth_required())
        )]
        fn names_refusal(#[case] error: TwitchError, #[case] expected: MessageRef) {
            assert_eq!(error.bot_sign_in_failure(), Some(expected));
        }
    }

    mod bot_sign_out_failure {
        use super::*;

        #[test]
        fn carries_cause() {
            let error = TwitchError::Transport("connection reset".to_owned());

            assert_eq!(
                error.bot_sign_out_failure(),
                messages::bot_sign_out_failed(messages::request_failed("connection reset"))
            );
        }
    }

    mod moderator_change_failure {
        use super::*;

        #[rstest]
        #[case::no_bot(TwitchError::BotNotSignedIn, messages::moderator_change_no_bot())]
        #[case::streamer_reauth(
            TwitchError::BroadcasterReauthRequired,
            messages::moderator_change_streamer_reauth()
        )]
        #[case::bot_banned(TwitchError::BotBanned, messages::moderator_change_bot_banned())]
        #[case::bot_vip(TwitchError::BotIsVip, messages::moderator_change_bot_vip())]
        #[case::refused(
            TwitchError::ModeratorRefused("already a moderator".to_owned()),
            messages::moderator_change_refused("already a moderator")
        )]
        #[case::unavailable(
            TwitchError::ModeratorUnavailable("service down".to_owned()),
            messages::moderator_change_unavailable(VerbatimText::new("service down").into())
        )]
        #[case::rate_limited(
            TwitchError::RateLimited,
            messages::moderator_change_unavailable(messages::rate_limited().into())
        )]
        fn names_blocker(#[case] error: TwitchError, #[case] expected: MessageRef) {
            assert_eq!(error.moderator_change_failure(), expected);
        }
    }
}
