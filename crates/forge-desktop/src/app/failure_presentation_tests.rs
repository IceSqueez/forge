use std::fmt;

use forge_audio::AudioError;
use forge_engine::EngineError;
use forge_hotkey::HotkeyError;
use forge_overlay::OverlayError;
use forge_script::ScriptError;
use forge_server::ServerError;
use forge_speak_queue::SpeakError;
use forge_storage::{Language, StorageError};
use forge_transfer::TransferError;
use forge_tts_core::TtsError;
use forge_types::{MessageRef, UpstreamDetail};
use forge_ui_base::{DesktopError, OPERATION_FAILED, RepoFailure};
use forge_update::UpdateError;

use crate::app::i18n::install_language;
use forge_audio_screens::audio_failure;
use forge_audio_screens::test_support::{speak_failure, tts_failure};
use forge_automation_data::test_support::{script_catalog_failure, script_failure};
use forge_maintenance::{transfer_failure, update_failure};
use forge_overlay_designer::test_support::overlay_failure;
use forge_run_kit::engine_failure;
use forge_server_console::server_failure;
use forge_triggers::test_support::hotkey_failure;
use rstest::rstest;

const STORAGE_FAILED_EN: &str = "forge could not read or write its data. Details are in the log.";
const OPERATION: &str = "The operation failed. Details are in the log.";
const FILE: &str = "The file could not be read or written. Details are in the log.";
const GONE: &str = "This item no longer exists. Reload the screen and try again.";
const REJECTED: &str = "This value was not accepted. Check it and try again.";

fn plain(failure: &RepoFailure) -> String {
    failure
        .text()
        .replace(crate::test_support::FORMAT_ISOLATES, "")
}

fn connection_lost() -> StorageError {
    StorageError::Connection {
        reason: "database is locked".to_owned(),
    }
}

fn disk() -> std::io::Error {
    std::io::Error::other("disk gone")
}

struct Conversion {
    cause: String,
    failure: RepoFailure,
}

fn convert<E: fmt::Display>(error: E, present: impl FnOnce(E) -> RepoFailure) -> Conversion {
    install_language(Language::En);
    let cause = error.to_string();
    Conversion {
        cause,
        failure: present(error),
    }
}

mod conversion {
    use super::*;

    #[rstest]
    #[case::io(|| convert(disk(), RepoFailure::from), FILE)]
    #[case::engine_channel_closed(|| convert(EngineError::EngineChannelClosed, engine_failure), OPERATION)]
    #[case::update_rate_limited(|| convert(UpdateError::RateLimited, update_failure), OPERATION)]
    #[case::awake_stopped(|| convert(forge_awake::AwakeError::Stopped, RepoFailure::from), OPERATION)]
    #[case::desktop_storage(
        || convert(DesktopError::Storage(connection_lost()), RepoFailure::from),
        STORAGE_FAILED_EN
    )]
    #[case::desktop_io(|| convert(DesktopError::Io(disk()), RepoFailure::from), FILE)]
    #[case::sign_in_cancelled(
        || convert(DesktopError::SignInCancelled, RepoFailure::from),
        "The sign-in was cancelled."
    )]
    #[case::transfer_non_bundle(
        || convert(TransferError::NotABundle, transfer_failure),
        "This file is not a forge backup."
    )]
    #[case::audio_no_default_device(
        || convert(AudioError::NoDefaultDevice, audio_failure),
        "No audio output device is available."
    )]
    #[case::speak_actor_gone(
        || convert(SpeakError::ActorGone, speak_failure),
        "The speech queue has stopped."
    )]
    #[case::server_storage(
        || convert(ServerError::Storage(connection_lost()), server_failure),
        STORAGE_FAILED_EN
    )]
    #[case::server_bind(
        || convert(
            ServerError::Bind {
                addr: "127.0.0.1:7474".to_owned(),
                source: std::io::ErrorKind::AddrInUse.into(),
            },
            server_failure,
        ),
        "The server could not listen on 127.0.0.1:7474. Another program may be using that port."
    )]
    #[case::server_invalid_bind_address(
        || convert(
            ServerError::InvalidBindAddress {
                addr: "not-an-ip".to_owned(),
            },
            server_failure,
        ),
        "not-an-ip is not a valid server address."
    )]
    #[case::server_lan_bind_not_enabled(
        || convert(
            ServerError::LanBindNotEnabled {
                addr: "0.0.0.0:7474".to_owned(),
            },
            server_failure,
        ),
        "This address needs LAN access, which is turned off in the server settings."
    )]
    #[case::server_disabled(
        || convert(ServerError::Disabled, server_failure),
        "The server is switched off in settings."
    )]
    #[case::server_io(|| convert(ServerError::Io(disk()), server_failure), OPERATION)]
    #[case::engine_storage(
        || convert(EngineError::Storage(connection_lost()), engine_failure),
        STORAGE_FAILED_EN
    )]
    #[case::engine_queue_not_found(
        || convert(EngineError::QueueNotFound(forge_types::QueueId::new()), engine_failure),
        GONE
    )]
    #[case::engine_scheduler_channel_closed(
        || convert(EngineError::SchedulerChannelClosed, engine_failure),
        OPERATION
    )]
    #[case::engine_delay_too_short(|| convert(EngineError::DelayTooShort, engine_failure), REJECTED)]
    fn shows_fixed_message_keeping_cause_for_log(
        #[case] conversion: fn() -> Conversion,
        #[case] expected: &str,
    ) {
        let Conversion { cause, failure } = conversion();

        assert_eq!(
            (plain(&failure), cause.contains(&failure.to_string())),
            (expected.to_owned(), true),
            "{cause}"
        );
    }
}

mod hotkey_failure {
    use super::*;

    fn storage_error() -> HotkeyError {
        HotkeyError::Storage(StorageError::Connection {
            reason: "disk full".to_owned(),
        })
    }

    #[test]
    fn shows_localized_message() {
        install_language(Language::En);

        let failure = super::hotkey_failure(&storage_error());

        assert_eq!(
            failure.text(),
            "The hotkey binding could not be read or saved"
        );
    }

    #[test]
    fn keeps_cause_for_log() {
        install_language(Language::En);
        let error = storage_error();

        let failure = super::hotkey_failure(&error);

        assert_eq!(failure.to_string(), error.to_string());
    }

    #[test]
    fn leaves_hidden_backend_detail_to_log() {
        install_language(Language::En);
        let error = HotkeyError::Backend("portal socket refused".to_owned());

        let failure = super::hotkey_failure(&error);

        assert_eq!(
            (
                failure.text().contains("portal socket refused"),
                failure.to_string()
            ),
            (false, error.to_string())
        );
    }
}

#[test]
fn schedule_for_vanished_action_reads_as_action_gone() {
    install_language(Language::En);

    let failure = engine_failure(EngineError::ScheduleUnknownAction);

    assert_eq!(failure, RepoFailure::action_gone());
}

#[test]
fn script_compile_failure_reads_as_rejected_script_with_its_detail() {
    install_language(Language::En);
    let error = EngineError::ScriptCompile("missing brace".to_owned());
    let cause = error.to_string();

    let failure = engine_failure(error);

    let text = plain(&failure);
    assert_eq!(
        (
            text.starts_with("The script could not be used."),
            text.contains("missing brace"),
            failure.to_string()
        ),
        (true, true, cause)
    );
}

#[test]
fn borrowed_overlay_error_reads_as_rejected_value() {
    install_language(Language::En);
    let error = OverlayError::OutOfRange {
        key: "size".to_owned(),
        min: 1,
        max: 9,
    };

    let failure = overlay_failure(&error);

    assert_eq!(
        (failure.text(), failure.to_string()),
        (REJECTED.to_owned(), error.to_string())
    );
}

#[rstest]
#[case::script(
    || script_failure(&ScriptError::Compile {
        reason: "unexpected token".to_owned(),
    }),
    "unexpected token"
)]
#[case::script_catalog(
    || script_catalog_failure(EngineError::ScriptCompile("missing brace".to_owned())),
    "missing brace"
)]
#[case::tts(
    || tts_failure(TtsError::AuthFailed {
        reason: "key expired".to_owned(),
    }),
    "key expired"
)]
#[case::audio(|| audio_failure(AudioError::Host("alsa busy".to_owned())), "alsa busy")]
#[case::shown_upstream_detail(
    || RepoFailure::shown(
        MessageRef::new(OPERATION_FAILED)
            .with_detail(UpstreamDetail::from_redacted("upstream said no")),
        "logged",
    ),
    "upstream said no"
)]
fn actionable_failure_shows_its_detail_beside_message(
    #[case] failure: fn() -> RepoFailure,
    #[case] detail: &str,
) {
    install_language(Language::En);

    let text = failure().text();

    assert!(text.contains(detail), "{text}");
}

mod overlay_token_rotation_failure {
    use super::*;

    const TOKEN: &str = "fresh-overlay-token";

    fn rotation_incomplete() -> ServerError {
        ServerError::OverlayRotationIncomplete {
            token: forge_types::Secret::new(TOKEN.to_owned()),
            reason: "pages locked".to_owned(),
        }
    }

    fn restore_failed() -> ServerError {
        ServerError::OverlayTokenRestoreFailed {
            token: forge_types::Secret::new(TOKEN.to_owned()),
            reason: "pages locked".to_owned(),
        }
    }

    #[rstest]
    #[case::rotation_incomplete(rotation_incomplete())]
    #[case::restore_failed(restore_failed())]
    fn keeps_token_out_of_text(#[case] error: ServerError) {
        install_language(Language::En);

        let failure = server_failure(error);

        assert!(!failure.text().contains(TOKEN), "{}", failure.text());
    }

    #[rstest]
    #[case::rotation_incomplete(rotation_incomplete())]
    #[case::restore_failed(restore_failed())]
    fn keeps_token_out_of_log(#[case] error: ServerError) {
        install_language(Language::En);

        let failure = server_failure(error);

        assert!(!failure.to_string().contains(TOKEN), "{failure}");
    }
}
