use std::fmt;

use forge_audio::AudioError;
use forge_discord::DiscordError;
use forge_engine::EngineError;
use forge_hotkey::HotkeyError;
use forge_overlay::OverlayError;
use forge_overlay_delivery::OverlayDeliveryError;
use forge_script::ScriptError;
use forge_server::ServerError;
use forge_speak_queue::{FilterMappingError, SpeakError};
use forge_storage::{Language, StorageError};
use forge_transfer::TransferError;
use forge_tts_core::TtsError;
use forge_types::{MessageRef, UpstreamDetail};
use forge_ui_base::{DesktopError, OPERATION_FAILED, RepoFailure};
use forge_update::UpdateError;

use crate::app::i18n::install_language;
use crate::automation::hotkey_failure::hotkey_failure;
use crate::integrations::discord_failure::discord_failure;
use crate::tools::overlays_screen::delivery_failure::{delivery_failure, overlay_failure};
use forge_audio_screens::audio_failure;
use forge_audio_screens::test_support::{filter_mapping_failure, speak_failure, tts_failure};
use forge_automation_data::test_support::{script_catalog_failure, script_failure};
use forge_maintenance::{transfer_failure, update_failure};
use forge_run_kit::engine_failure;
use forge_server_console::server_failure;

const STORAGE_FAILED_EN: &str = "forge could not read or write its data. Details are in the log.";

#[test]
fn a_hotkey_failure_shows_the_localized_message_and_keeps_the_cause_for_the_log() {
    install_language(Language::En);
    let error = HotkeyError::Storage(StorageError::Connection {
        reason: "disk full".to_owned(),
    });

    let failure = hotkey_failure(&error);

    assert_eq!(failure.to_string(), error.to_string());
    assert_eq!(
        failure.text(),
        "The hotkey binding could not be read or saved"
    );
}

fn plain(failure: &RepoFailure) -> String {
    failure
        .text()
        .replace(crate::test_support::FORMAT_ISOLATES, "")
}

fn converted<E>(
    error: E,
    present: impl FnOnce(E) -> RepoFailure,
    expected: &str,
) -> (String, String, String)
where
    E: fmt::Display,
{
    let full_cause = error.to_string();
    let failure = present(error);
    assert!(
        full_cause.contains(&failure.to_string()),
        "{full_cause} lost its cause: {failure}"
    );
    (plain(&failure), expected.to_owned(), full_cause)
}

fn connection_lost() -> StorageError {
    StorageError::Connection {
        reason: "database is locked".to_owned(),
    }
}

fn overlay_id() -> forge_storage::OverlayId {
    forge_storage::OverlayId::new("overlay-1")
}

fn regex_error(pattern: &str) -> forge_tts_pipeline::PatternError {
    forge_tts_pipeline::CompiledPattern::new(pattern).unwrap_err()
}

#[test]
fn each_conversion_shows_its_fixed_message_and_keeps_the_cause_for_the_log() {
    install_language(Language::En);
    const OPERATION: &str = "The operation failed. Details are in the log.";
    const FILE: &str = "The file could not be read or written. Details are in the log.";
    const GONE: &str = "This item no longer exists. Reload the screen and try again.";
    const REJECTED: &str = "This value was not accepted. Check it and try again.";
    let disk = || std::io::Error::other("disk gone");
    let cases = [
        converted(disk(), RepoFailure::from, FILE),
        converted(EngineError::EngineChannelClosed, engine_failure, OPERATION),
        converted(UpdateError::RateLimited, update_failure, OPERATION),
        converted(
            forge_awake::AwakeError::Stopped,
            RepoFailure::from,
            OPERATION,
        ),
        converted(
            DesktopError::Storage(connection_lost()),
            RepoFailure::from,
            STORAGE_FAILED_EN,
        ),
        converted(DesktopError::Io(disk()), RepoFailure::from, FILE),
        converted(
            DesktopError::SignInCancelled,
            RepoFailure::from,
            "The sign-in was cancelled.",
        ),
        converted(
            TransferError::NotABundle,
            transfer_failure,
            "This file is not a forge backup.",
        ),
        converted(
            AudioError::NoDefaultDevice,
            audio_failure,
            "No audio output device is available.",
        ),
        converted(
            SpeakError::ActorGone,
            speak_failure,
            "The speech queue has stopped.",
        ),
        converted(
            ServerError::Storage(connection_lost()),
            server_failure,
            STORAGE_FAILED_EN,
        ),
        converted(
            ServerError::Bind {
                addr: "127.0.0.1:7474".to_owned(),
                source: std::io::ErrorKind::AddrInUse.into(),
            },
            server_failure,
            "The server could not listen on 127.0.0.1:7474. Another program may be using that port.",
        ),
        converted(
            ServerError::InvalidBindAddress {
                addr: "not-an-ip".to_owned(),
            },
            server_failure,
            "not-an-ip is not a valid server address.",
        ),
        converted(
            ServerError::LanBindNotEnabled {
                addr: "0.0.0.0:7474".to_owned(),
            },
            server_failure,
            "This address needs LAN access, which is turned off in the server settings.",
        ),
        converted(
            ServerError::Disabled,
            server_failure,
            "The server is switched off in settings.",
        ),
        converted(ServerError::Io(disk()), server_failure, OPERATION),
        converted(
            EngineError::Storage(connection_lost()),
            engine_failure,
            STORAGE_FAILED_EN,
        ),
        converted(
            EngineError::QueueNotFound(forge_types::QueueId::new()),
            engine_failure,
            GONE,
        ),
        converted(
            EngineError::SchedulerChannelClosed,
            engine_failure,
            OPERATION,
        ),
        converted(EngineError::DelayTooShort, engine_failure, REJECTED),
        converted(
            OverlayDeliveryError::Storage(connection_lost()),
            delivery_failure,
            STORAGE_FAILED_EN,
        ),
        converted(
            OverlayDeliveryError::UnknownLatestSlot("follower".to_owned()),
            delivery_failure,
            GONE,
        ),
        converted(
            OverlayDeliveryError::Storage(connection_lost()),
            delivery_failure,
            STORAGE_FAILED_EN,
        ),
        converted(
            OverlayDeliveryError::UnknownOverlay(overlay_id()),
            delivery_failure,
            GONE,
        ),
        converted(
            OverlayDeliveryError::UnavailableOverlayKind {
                id: overlay_id(),
                kind_id: "alert".to_owned(),
            },
            delivery_failure,
            "This overlay needs the type alert, which this version of forge does not have.",
        ),
        converted(
            OverlayDeliveryError::Overlay(OverlayError::UnknownKind("alert".to_owned())),
            delivery_failure,
            REJECTED,
        ),
        converted(
            OverlayDeliveryError::FileWorkInterrupted,
            delivery_failure,
            OPERATION,
        ),
        converted(
            OverlayDeliveryError::ShowQueueFull {
                id: overlay_id(),
                capacity: 8,
            },
            delivery_failure,
            "This overlay already has 8 shows waiting, so this one was not queued.",
        ),
        converted(
            OverlayDeliveryError::SlotBound(overlay_id()),
            delivery_failure,
            "This overlay shows a latest value and takes no content from actions.",
        ),
    ];

    for (shown, expected, cause) in cases {
        assert_eq!(shown, expected, "{cause}");
    }
}

#[test]
fn a_schedule_for_a_vanished_action_names_the_action() {
    install_language(Language::En);

    let failure = engine_failure(EngineError::ScheduleUnknownAction);

    assert_eq!(failure, RepoFailure::action_gone());
}

#[test]
fn a_script_that_does_not_compile_reads_as_a_rejected_script_with_its_detail() {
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
fn a_borrowed_overlay_error_reads_as_a_rejected_value() {
    install_language(Language::En);
    let error = OverlayError::OutOfRange {
        key: "size".to_owned(),
        min: 1,
        max: 9,
    };

    let failure = overlay_failure(&error);

    assert_eq!(
        (failure.text(), failure.to_string()),
        (
            "This value was not accepted. Check it and try again.".to_owned(),
            error.to_string()
        )
    );
}

#[test]
fn a_failure_the_user_can_act_on_shows_its_detail_beside_the_message() {
    install_language(Language::En);
    let cases: [(RepoFailure, &str); 7] = [
        (
            script_failure(&ScriptError::Compile {
                reason: "unexpected token".to_owned(),
            }),
            "unexpected token",
        ),
        (
            script_catalog_failure(EngineError::ScriptCompile("missing brace".to_owned())),
            "missing brace",
        ),
        (
            filter_mapping_failure(FilterMappingError::InvalidSkipRegex {
                index: 3,
                pattern: "broken(".to_owned(),
                source: regex_error("broken("),
            }),
            "broken(",
        ),
        (
            tts_failure(TtsError::AuthFailed {
                reason: "key expired".to_owned(),
            }),
            "key expired",
        ),
        (
            audio_failure(AudioError::Host("alsa busy".to_owned())),
            "alsa busy",
        ),
        (
            discord_failure(DiscordError::WebhookNotFound {
                name: "alerts".to_owned(),
            }),
            "alerts",
        ),
        (
            RepoFailure::shown(
                MessageRef::new(OPERATION_FAILED)
                    .with_detail(UpstreamDetail::from_redacted("upstream said no")),
                "logged",
            ),
            "upstream said no",
        ),
    ];

    for (failure, detail) in cases {
        assert!(failure.text().contains(detail), "{}", failure.text());
    }
}

#[test]
fn a_failure_that_hides_its_detail_leaves_it_to_the_log() {
    install_language(Language::En);
    let error = HotkeyError::Backend("portal socket refused".to_owned());

    let failure = hotkey_failure(&error);

    assert_eq!(
        (
            failure.text().contains("portal socket refused"),
            failure.to_string()
        ),
        (false, error.to_string())
    );
}

#[test]
fn a_failed_overlay_token_rotation_keeps_the_token_out_of_the_text_and_the_log() {
    install_language(Language::En);
    const TOKEN: &str = "fresh-overlay-token";
    for error in [
        ServerError::OverlayRotationIncomplete {
            token: forge_types::Secret::new(TOKEN.to_owned()),
            reason: "pages locked".to_owned(),
        },
        ServerError::OverlayTokenRestoreFailed {
            token: forge_types::Secret::new(TOKEN.to_owned()),
            reason: "pages locked".to_owned(),
        },
    ] {
        let failure = server_failure(error);

        assert!(
            !failure.text().contains(TOKEN) && !failure.to_string().contains(TOKEN),
            "{failure}"
        );
    }
}
