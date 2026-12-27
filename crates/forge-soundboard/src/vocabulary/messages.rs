use forge_audio::AudioError;
use forge_types::{MessageCatalog, MessageCode, MessageRef, UpstreamDetail, VerbatimText};

use crate::error::SoundboardError;

const NAMESPACE: &str = "soundboard";

const CLIP_ARG: &str = "clip";
const ROUTE_ARG: &str = "route";
const DESTINATION_ARG: &str = "destination";

const CLIP_NOT_FOUND: MessageCode = MessageCode::from_static(NAMESPACE, "clip_not_found");
const SOURCE_MISSING: MessageCode = MessageCode::from_static(NAMESPACE, "source_missing");
const SOURCE_NOT_LOCAL: MessageCode = MessageCode::from_static(NAMESPACE, "source_not_local");
const IMPORT_REFUSED: MessageCode = MessageCode::from_static(NAMESPACE, "import_refused");
const MASTER_VOLUME_NOT_SAVED: MessageCode =
    MessageCode::from_static(NAMESPACE, "master_volume_not_saved");
const STORAGE_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "storage_failed");
const PLAYBACK_TASK_FAILED: MessageCode =
    MessageCode::from_static(NAMESPACE, "playback_task_failed");
const NO_OUTPUT_DEVICE: MessageCode = MessageCode::from_static(NAMESPACE, "no_output_device");
const AUDIO_HOST_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "audio_host_failed");
const AUDIO_DEVICE_LOST: MessageCode = MessageCode::from_static(NAMESPACE, "audio_device_lost");
const AUDIO_CONVERSION_FAILED: MessageCode =
    MessageCode::from_static(NAMESPACE, "audio_conversion_failed");
const AUDIO_DECODE_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "audio_decode_failed");
const CLIP_TOO_LONG: MessageCode = MessageCode::from_static(NAMESPACE, "clip_too_long");
const AUDIO_IO_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "audio_io_failed");
const NO_AUDIO_ROUTE: MessageCode = MessageCode::from_static(NAMESPACE, "no_audio_route");
const AUDIO_ROUTE_UNKNOWN: MessageCode = MessageCode::from_static(NAMESPACE, "audio_route_unknown");
const AUDIO_ROUTES_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "audio_routes_failed");
const AUDIO_REMOTE_FAILED: MessageCode = MessageCode::from_static(NAMESPACE, "audio_remote_failed");
const NO_OVERLAY_LISTENER: MessageCode = MessageCode::from_static(NAMESPACE, "no_overlay_listener");

pub const SOUNDBOARD_MESSAGES: MessageCatalog = MessageCatalog {
    namespace: NAMESPACE,
    codes: &[
        CLIP_NOT_FOUND,
        SOURCE_MISSING,
        SOURCE_NOT_LOCAL,
        IMPORT_REFUSED,
        MASTER_VOLUME_NOT_SAVED,
        STORAGE_FAILED,
        PLAYBACK_TASK_FAILED,
        NO_OUTPUT_DEVICE,
        AUDIO_HOST_FAILED,
        AUDIO_DEVICE_LOST,
        AUDIO_CONVERSION_FAILED,
        AUDIO_DECODE_FAILED,
        CLIP_TOO_LONG,
        AUDIO_IO_FAILED,
        NO_AUDIO_ROUTE,
        AUDIO_ROUTE_UNKNOWN,
        AUDIO_ROUTES_FAILED,
        AUDIO_REMOTE_FAILED,
        NO_OVERLAY_LISTENER,
    ],
    en_ftl: include_str!("../../locales/en/messages.ftl"),
    uk_ftl: include_str!("../../locales/uk/messages.ftl"),
};

fn with_detail(message: MessageRef, detail: &str) -> MessageRef {
    message.with_detail(UpstreamDetail::from_redacted(detail))
}

pub(crate) fn audio_failure(error: &AudioError) -> MessageRef {
    match error {
        AudioError::NoDefaultDevice => MessageRef::new(NO_OUTPUT_DEVICE),
        AudioError::Host(detail) => with_detail(MessageRef::new(AUDIO_HOST_FAILED), detail),
        AudioError::DeviceNotFound { .. }
        | AudioError::NoInputDevice
        | AudioError::UnsupportedSampleFormat(_) => {
            with_detail(MessageRef::new(AUDIO_HOST_FAILED), &error.to_string())
        }
        AudioError::DeviceLost(detail) => with_detail(MessageRef::new(AUDIO_DEVICE_LOST), detail),
        AudioError::Resample(detail) => {
            with_detail(MessageRef::new(AUDIO_CONVERSION_FAILED), detail)
        }
        AudioError::Decode(detail) => with_detail(MessageRef::new(AUDIO_DECODE_FAILED), detail),
        AudioError::ClipTooLong => MessageRef::new(CLIP_TOO_LONG),
        AudioError::Io(source) => {
            with_detail(MessageRef::new(AUDIO_IO_FAILED), &source.to_string())
        }
        AudioError::JoinFailed(detail) => {
            with_detail(MessageRef::new(PLAYBACK_TASK_FAILED), detail)
        }
        AudioError::NoRoute => MessageRef::new(NO_AUDIO_ROUTE),
        AudioError::UnknownRoute(route) => {
            MessageRef::new(AUDIO_ROUTE_UNKNOWN).with_arg(ROUTE_ARG, VerbatimText::new(route))
        }
        AudioError::AllRoutesFailed(detail) => {
            with_detail(MessageRef::new(AUDIO_ROUTES_FAILED), detail)
        }
        AudioError::RemoteDestination(failure) => failure.message(),
        AudioError::NoRemoteListener { destination, .. } => MessageRef::new(NO_OVERLAY_LISTENER)
            .with_arg(DESTINATION_ARG, VerbatimText::new(destination)),
    }
}

pub(crate) fn failure(error: &SoundboardError) -> MessageRef {
    match error {
        SoundboardError::ClipNotFound(clip) => {
            MessageRef::new(CLIP_NOT_FOUND).with_arg(CLIP_ARG, VerbatimText::new(clip))
        }
        SoundboardError::SourceMissing(clip) => {
            MessageRef::new(SOURCE_MISSING).with_arg(CLIP_ARG, VerbatimText::new(clip))
        }
        SoundboardError::SourceNotLocal(clip) => {
            MessageRef::new(SOURCE_NOT_LOCAL).with_arg(CLIP_ARG, VerbatimText::new(clip))
        }
        SoundboardError::ImportRefused(source) => {
            with_detail(MessageRef::new(IMPORT_REFUSED), &source.to_string())
        }
        SoundboardError::Audio(source) => audio_failure(source),
        SoundboardError::MasterVolumeNotSaved(source) => with_detail(
            MessageRef::new(MASTER_VOLUME_NOT_SAVED),
            &source.to_string(),
        ),
        SoundboardError::Storage(source) => {
            with_detail(MessageRef::new(STORAGE_FAILED), &source.to_string())
        }
        SoundboardError::TaskFailed => MessageRef::new(PLAYBACK_TASK_FAILED),
    }
}
#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use forge_audio::RemoteFailure;
    use forge_storage::{MediaRefusal, StorageError};
    use forge_types::MessageArg;
    use rstest::rstest;

    use super::*;

    fn ftl_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut current = None;
        for line in source.lines() {
            if let Some((id, _)) = line.split_once(" = ").filter(|_| line.starts_with("msg-")) {
                current = Some(id.trim().to_owned());
                found.entry(id.trim().to_owned()).or_default();
            }
            let Some(id) = &current else { continue };
            let mut rest = line;
            while let Some(at) = rest.find('$') {
                rest = &rest[at + 1..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                found.get_mut(id).unwrap().insert(name);
            }
        }
        found
    }

    fn storage_error() -> StorageError {
        StorageError::Connection {
            reason: "db".to_owned(),
        }
    }

    fn verbatim(text: &str) -> MessageArg {
        MessageArg::Verbatim(VerbatimText::new(text))
    }

    fn every_audio_error() -> Vec<AudioError> {
        vec![
            AudioError::NoDefaultDevice,
            AudioError::Host("h".into()),
            AudioError::DeviceLost("d".into()),
            AudioError::Resample("r".into()),
            AudioError::Decode("x".into()),
            AudioError::ClipTooLong,
            AudioError::Io(std::io::Error::other("io")),
            AudioError::JoinFailed("j".into()),
            AudioError::NoRoute,
            AudioError::UnknownRoute("r".into()),
            AudioError::AllRoutesFailed("a".into()),
            AudioError::NoRemoteListener {
                destination: "ov".into(),
            },
        ]
    }

    fn every_step_error() -> Vec<SoundboardError> {
        vec![
            SoundboardError::ClipNotFound("c".into()),
            SoundboardError::SourceMissing("c".into()),
            SoundboardError::SourceNotLocal("c".into()),
            SoundboardError::ImportRefused(MediaRefusal::Unsupported {
                label: "clip".to_owned(),
            }),
            SoundboardError::MasterVolumeNotSaved(storage_error()),
            SoundboardError::Storage(storage_error()),
            SoundboardError::TaskFailed,
        ]
    }

    fn every_constructor() -> Vec<MessageRef> {
        every_audio_error()
            .iter()
            .map(audio_failure)
            .chain(every_step_error().iter().map(failure))
            .chain(std::iter::once(MessageRef::new(AUDIO_REMOTE_FAILED)))
            .collect()
    }

    mod audio_failure {
        use super::*;

        #[rstest]
        #[case::no_default_device(AudioError::NoDefaultDevice, "soundboard.no_output_device")]
        #[case::host(AudioError::Host("h".into()), "soundboard.audio_host_failed")]
        #[case::device_not_found(
            AudioError::DeviceNotFound { id: "hw:9".into() },
            "soundboard.audio_host_failed"
        )]
        #[case::no_input_device(AudioError::NoInputDevice, "soundboard.audio_host_failed")]
        #[case::unsupported_sample_format(
            AudioError::UnsupportedSampleFormat("i8".into()),
            "soundboard.audio_host_failed"
        )]
        #[case::device_lost(AudioError::DeviceLost("d".into()), "soundboard.audio_device_lost")]
        #[case::resample(AudioError::Resample("r".into()), "soundboard.audio_conversion_failed")]
        #[case::decode(AudioError::Decode("x".into()), "soundboard.audio_decode_failed")]
        #[case::clip_too_long(AudioError::ClipTooLong, "soundboard.clip_too_long")]
        #[case::io(
            AudioError::Io(std::io::Error::other("io")),
            "soundboard.audio_io_failed"
        )]
        #[case::join_failed(AudioError::JoinFailed("j".into()), "soundboard.playback_task_failed")]
        #[case::no_route(AudioError::NoRoute, "soundboard.no_audio_route")]
        #[case::unknown_route(AudioError::UnknownRoute("r".into()), "soundboard.audio_route_unknown")]
        #[case::all_routes_failed(
            AudioError::AllRoutesFailed("a".into()),
            "soundboard.audio_routes_failed"
        )]
        #[case::no_remote_listener(
            AudioError::NoRemoteListener { destination: "ov".into() },
            "soundboard.no_overlay_listener"
        )]
        fn maps_error_to_its_code(#[case] error: AudioError, #[case] code: &str) {
            assert_eq!(audio_failure(&error).code().to_string(), code);
        }

        #[test]
        fn remote_failure_keeps_message_of_its_cause() {
            let failure = RemoteFailure::PageRefused("autoplay blocked".into());

            assert_eq!(
                audio_failure(&AudioError::RemoteDestination(failure.clone())),
                failure.message()
            );
        }

        #[test]
        fn carries_route_as_verbatim_argument() {
            assert_eq!(
                audio_failure(&AudioError::UnknownRoute("main".into())).arg("route"),
                Some(&verbatim("main"))
            );
        }

        #[test]
        fn carries_destination_as_verbatim_argument() {
            assert_eq!(
                audio_failure(&AudioError::NoRemoteListener {
                    destination: "ov".into()
                })
                .arg("destination"),
                Some(&verbatim("ov"))
            );
        }

        #[rstest]
        #[case::host(AudioError::Host("host-text".into()), "host-text")]
        #[case::decode(AudioError::Decode("decode-text".into()), "decode-text")]
        #[case::all_routes_failed(AudioError::AllRoutesFailed("routes-text".into()), "routes-text")]
        #[case::io(AudioError::Io(std::io::Error::other("io-text")), "io-text")]
        fn carries_upstream_text_as_detail(#[case] error: AudioError, #[case] detail: &str) {
            assert_eq!(
                audio_failure(&error).detail().map(|d| d.as_str()),
                Some(detail)
            );
        }

        #[rstest]
        #[case::host(AudioError::Host("host-text".into()))]
        #[case::decode(AudioError::Decode("decode-text".into()))]
        #[case::all_routes_failed(AudioError::AllRoutesFailed("routes-text".into()))]
        #[case::io(AudioError::Io(std::io::Error::other("io-text")))]
        fn keeps_upstream_text_out_of_arguments(#[case] error: AudioError) {
            assert_eq!(audio_failure(&error).args().count(), 0);
        }

        #[rstest]
        #[case::no_default_device(AudioError::NoDefaultDevice)]
        #[case::no_route(AudioError::NoRoute)]
        fn carries_no_detail_when_error_has_no_upstream_text(#[case] error: AudioError) {
            assert!(audio_failure(&error).detail().is_none());
        }
    }

    mod failure {
        use super::*;

        #[rstest]
        #[case::clip_not_found(SoundboardError::ClipNotFound("c".into()), "soundboard.clip_not_found")]
        #[case::source_missing(SoundboardError::SourceMissing("c".into()), "soundboard.source_missing")]
        #[case::source_not_local(
            SoundboardError::SourceNotLocal("c".into()),
            "soundboard.source_not_local"
        )]
        #[case::import_refused(
            SoundboardError::ImportRefused(MediaRefusal::Unsupported { label: "clip".to_owned() }),
            "soundboard.import_refused"
        )]
        #[case::master_volume_not_saved(
            SoundboardError::MasterVolumeNotSaved(storage_error()),
            "soundboard.master_volume_not_saved"
        )]
        #[case::storage(SoundboardError::Storage(storage_error()), "soundboard.storage_failed")]
        #[case::task_failed(SoundboardError::TaskFailed, "soundboard.playback_task_failed")]
        fn maps_error_to_its_code(#[case] error: SoundboardError, #[case] code: &str) {
            assert_eq!(failure(&error).code().to_string(), code);
        }

        #[test]
        fn maps_wrapped_audio_error_exactly_as_bare_audio_error() {
            let bare = audio_failure(&AudioError::UnknownRoute("main".into()));

            assert_eq!(
                failure(&SoundboardError::Audio(AudioError::UnknownRoute(
                    "main".into()
                ))),
                bare
            );
        }

        #[rstest]
        #[case::clip_not_found(SoundboardError::ClipNotFound("kick".into()))]
        #[case::source_missing(SoundboardError::SourceMissing("kick".into()))]
        fn carries_clip_as_verbatim_argument(#[case] error: SoundboardError) {
            assert_eq!(failure(&error).arg("clip"), Some(&verbatim("kick")));
        }

        #[test]
        fn carries_storage_error_text_as_detail() {
            assert_eq!(
                failure(&SoundboardError::Storage(storage_error()))
                    .detail()
                    .map(|d| d.as_str()),
                Some(storage_error().to_string().as_str())
            );
        }

        #[test]
        fn carries_no_detail_for_clip_not_found() {
            assert!(
                failure(&SoundboardError::ClipNotFound("c".into()))
                    .detail()
                    .is_none()
            );
        }
    }

    mod catalog {
        use super::*;

        #[test]
        fn localizes_every_constructor_with_its_variables() {
            let en = ftl_variables(SOUNDBOARD_MESSAGES.en_ftl);
            let uk = ftl_variables(SOUNDBOARD_MESSAGES.uk_ftl);
            for message in every_constructor() {
                let code = message.code();
                assert!(
                    SOUNDBOARD_MESSAGES.codes.contains(code),
                    "{code} not catalogued"
                );
                let passed: BTreeSet<String> = message.args().map(|(n, _)| n.to_owned()).collect();
                for (language, ftl) in [("en", &en), ("uk", &uk)] {
                    let used = ftl
                        .get(&code.ftl_key())
                        .unwrap_or_else(|| panic!("{code} missing in {language}"));
                    assert_eq!(used, &passed, "{code} variables in {language}");
                }
            }
        }

        #[test]
        fn every_catalogued_code_has_constructor() {
            let produced: BTreeSet<MessageCode> = every_constructor()
                .iter()
                .map(|m| m.code().clone())
                .collect();
            let catalogued: BTreeSet<MessageCode> =
                SOUNDBOARD_MESSAGES.codes.iter().cloned().collect();
            assert_eq!(produced, catalogued);
        }

        #[test]
        fn upstream_cause_text_is_never_argument() {
            for message in every_constructor() {
                assert!(
                    message.args().all(|(_, value)| matches!(
                        value,
                        MessageArg::Verbatim(text) if !text.as_str().is_empty()
                    )),
                    "{message:?}"
                );
            }
        }
    }
}
