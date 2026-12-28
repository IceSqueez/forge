use forge_hotkey::HotkeyError;
use forge_hotkey::vocabulary::messages as hotkey_messages;
use forge_integration_lifecycle::{IntegrationStartError, StartFailureCategory};
use forge_midi::MidiError;
use forge_platform_core::PlatformError;
use forge_storage::StorageError;
use forge_types::{MessageCode, MessageRef, UpstreamDetail};

pub(crate) fn youtube_start_error(error: &PlatformError) -> IntegrationStartError {
    stored_sign_in_unreadable(
        forge_platform_youtube::vocabulary::messages::STORED_SIGN_IN_UNREADABLE,
        error,
    )
}

pub(crate) fn twitch_start_error(error: &StorageError) -> IntegrationStartError {
    stored_sign_in_unreadable(
        forge_platform_twitch::vocabulary::messages::STORED_SIGN_IN_UNREADABLE,
        error,
    )
}

pub(crate) fn kick_start_error(error: &PlatformError) -> IntegrationStartError {
    stored_sign_in_unreadable(
        forge_platform_kick::vocabulary::messages::STORED_SIGN_IN_UNREADABLE,
        error,
    )
}

fn stored_sign_in_unreadable(
    code: MessageCode,
    error: &dyn std::error::Error,
) -> IntegrationStartError {
    tracing::warn!(code = %code, error = %error, "stored sign-in could not be loaded");
    IntegrationStartError::new(StartFailureCategory::Credentials, MessageRef::new(code))
}

pub(crate) fn midi_start_error(error: &MidiError) -> IntegrationStartError {
    tracing::warn!(error = %error, "midi engine could not start");
    let message = MessageRef::new(forge_midi::vocabulary::messages::BACKEND_UNAVAILABLE);
    let message = match error {
        MidiError::MidirInit(cause) => message.with_detail(UpstreamDetail::from_redacted(cause)),
        _ => message,
    };
    IntegrationStartError::new(StartFailureCategory::Unreachable, message)
}

pub(crate) fn hotkey_start_error(error: &HotkeyError) -> IntegrationStartError {
    tracing::warn!(error = %error, "hotkey engine could not start");
    let category = match error {
        HotkeyError::PortalUnavailable { .. }
        | HotkeyError::PortalCancelled { .. }
        | HotkeyError::PortalEnded { .. }
        | HotkeyError::PortalCall(_)
        | HotkeyError::PortalSessionMissing
        | HotkeyError::PortalSessionNotRecreated(_)
        | HotkeyError::BackendUnavailable => StartFailureCategory::Unreachable,
        HotkeyError::PermissionDenied
        | HotkeyError::AlreadyRegistered { .. }
        | HotkeyError::InvalidCombo(_)
        | HotkeyError::BindRejected { .. }
        | HotkeyError::EdgeTaken { .. }
        | HotkeyError::BindingNotFound => StartFailureCategory::Refused,
        HotkeyError::SupervisorUnavailable
        | HotkeyError::MainThreadUnavailable
        | HotkeyError::Storage(_)
        | HotkeyError::Backend(_) => StartFailureCategory::Internal,
    };
    IntegrationStartError::new(category, hotkey_messages::failure(error))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const UPSTREAM: &str = "org.freedesktop.portal.Error.NotAllowed";

    mod unreadable_sign_in {
        use super::*;

        #[rstest]
        #[case::youtube(
            youtube_start_error,
            forge_platform_youtube::vocabulary::messages::STORED_SIGN_IN_UNREADABLE
        )]
        #[case::kick(
            kick_start_error,
            forge_platform_kick::vocabulary::messages::STORED_SIGN_IN_UNREADABLE
        )]
        fn asks_for_credentials_under_platform_code_without_its_text(
            #[case] start_error: fn(&PlatformError) -> IntegrationStartError,
            #[case] code: MessageCode,
        ) {
            let secret = PlatformError::Network {
                reason: "refresh failed for access_token=s3cr3t".to_owned(),
            };

            let error = start_error(&secret);

            assert_eq!(
                (error.category(), error.message()),
                (StartFailureCategory::Credentials, &MessageRef::new(code))
            );
        }
    }

    mod midi_start_error {
        use super::*;

        fn backend_unavailable() -> MessageRef {
            MessageRef::new(forge_midi::vocabulary::messages::BACKEND_UNAVAILABLE)
        }

        #[rstest]
        #[case::init_failure(
            MidiError::MidirInit("ALSA sequencer missing".to_owned()),
            backend_unavailable()
                .with_detail(UpstreamDetail::from_redacted("ALSA sequencer missing"))
        )]
        #[case::connect_failure(
            MidiError::MidirConnect("port busy".to_owned()),
            backend_unavailable()
        )]
        fn is_unreachable_carrying_only_init_text(
            #[case] error: MidiError,
            #[case] message: MessageRef,
        ) {
            let started = super::super::midi_start_error(&error);

            assert_eq!(
                (started.category(), started.message()),
                (StartFailureCategory::Unreachable, &message)
            );
        }
    }

    mod hotkey_start_error {
        use super::*;

        #[test]
        fn maps_every_error_to_its_category() {
            use StartFailureCategory::{Internal, Refused, Unreachable};
            let expected = [
                (
                    "portal_unavailable",
                    HotkeyError::PortalUnavailable {
                        reason: UPSTREAM.to_owned(),
                    },
                    Unreachable,
                ),
                (
                    "portal_cancelled",
                    HotkeyError::PortalCancelled {
                        method: "BindShortcuts",
                    },
                    Unreachable,
                ),
                (
                    "portal_ended",
                    HotkeyError::PortalEnded {
                        method: "BindShortcuts",
                        code: 2,
                    },
                    Unreachable,
                ),
                (
                    "portal_call",
                    HotkeyError::PortalCall(UPSTREAM.to_owned()),
                    Unreachable,
                ),
                (
                    "portal_session_missing",
                    HotkeyError::PortalSessionMissing,
                    Unreachable,
                ),
                (
                    "portal_session_not_recreated",
                    HotkeyError::PortalSessionNotRecreated(Box::new(
                        HotkeyError::PortalSessionMissing,
                    )),
                    Unreachable,
                ),
                (
                    "backend_unavailable",
                    HotkeyError::BackendUnavailable,
                    Unreachable,
                ),
                ("permission_denied", HotkeyError::PermissionDenied, Refused),
                (
                    "already_registered",
                    HotkeyError::AlreadyRegistered {
                        combo: "Ctrl+F1".to_owned(),
                    },
                    Refused,
                ),
                (
                    "invalid_combo",
                    HotkeyError::InvalidCombo("Ctrl++".to_owned()),
                    Refused,
                ),
                (
                    "bind_rejected",
                    HotkeyError::BindRejected {
                        combo: "Super+K".to_owned(),
                        reason: UPSTREAM.to_owned(),
                    },
                    Refused,
                ),
                ("binding_not_found", HotkeyError::BindingNotFound, Refused),
                (
                    "edge_taken",
                    HotkeyError::EdgeTaken {
                        combo: "Ctrl+E".to_owned(),
                    },
                    Refused,
                ),
                (
                    "supervisor_unavailable",
                    HotkeyError::SupervisorUnavailable,
                    Internal,
                ),
                (
                    "main_thread_unavailable",
                    HotkeyError::MainThreadUnavailable,
                    Internal,
                ),
                (
                    "backend",
                    HotkeyError::Backend("evdev read failed".to_owned()),
                    Internal,
                ),
                (
                    "storage",
                    HotkeyError::Storage(forge_storage::StorageError::Connection {
                        reason: "disk full".to_owned(),
                    }),
                    Internal,
                ),
            ];

            let mapped: Vec<(&str, StartFailureCategory)> = expected
                .iter()
                .map(|(name, error, _)| (*name, super::super::hotkey_start_error(error).category()))
                .collect();

            assert_eq!(
                mapped,
                expected
                    .iter()
                    .map(|(name, _, category)| (*name, *category))
                    .collect::<Vec<_>>()
            );
        }
    }
}
