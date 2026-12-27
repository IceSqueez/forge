use forge_components::{ActivePresentation, Density, FONT_XXS, ForgePalette, Spacing, spacing, tr};
use forge_form_kit::ChoiceOption;
use forge_overlay::{
    MediaIssue, MediaSlot, MediaValue, clip_reference, media_slot, read_media_value,
};
use forge_soundboard::{AdoptionVerdict, SoundboardError};
use forge_storage::StoredClip;
use forge_types::ClipId;
use gpui::{AnyElement, App, div, prelude::*};

use forge_form_kit::{failure_message, refusal_message};

const NO_SOUND: &str = "";

type AdoptionResult = Result<Option<(String, AdoptionVerdict)>, SoundboardError>;

pub(super) enum PickOutcome {
    Accepted,
    Refused(String),
}

pub(super) fn clip_choices(clips: &[StoredClip]) -> Vec<ChoiceOption> {
    clips
        .iter()
        .map(|clip| ChoiceOption::new(clip_reference(&clip.id.to_string()), clip.name.clone()))
        .collect()
}

pub(super) fn sound_choices(clips: &[ChoiceOption], selected: &str) -> Vec<ChoiceOption> {
    let mut options = vec![ChoiceOption::new(NO_SOUND, tr!("overlays_sound_none"))];
    options.extend(clips.iter().cloned());
    if let MediaValue::File(name) = read_media_value(selected) {
        options.push(ChoiceOption::new(
            selected,
            tr!("overlays_sound_custom_file", name = name),
        ));
    }
    options
}

pub(super) fn picked_clip(key: &str, value: &str) -> Option<ClipId> {
    if media_slot(key) != Some(MediaSlot::Sound) {
        return None;
    }
    match read_media_value(value) {
        MediaValue::Clip(clip) => clip.parse().ok(),
        MediaValue::Empty | MediaValue::File(_) => None,
    }
}

pub(super) fn pick_outcome(result: AdoptionResult) -> PickOutcome {
    match result {
        Ok(None) => PickOutcome::Refused(tr!("soundboard_error_clip_gone")),
        Ok(Some((
            _,
            AdoptionVerdict::Adopted | AdoptionVerdict::AlreadyManaged | AdoptionVerdict::InFlight,
        ))) => PickOutcome::Accepted,
        Ok(Some((name, AdoptionVerdict::SourceMissing))) => {
            PickOutcome::Refused(tr!("soundboard_error_source_missing", name = name.as_str()))
        }
        Ok(Some((_, AdoptionVerdict::Refused(refusal)))) => {
            PickOutcome::Refused(refusal_message(&refusal))
        }
        Err(error) => PickOutcome::Refused(failure_message(&error)),
    }
}

fn issue_message(issue: &MediaIssue) -> String {
    match (media_slot(issue.key()), issue) {
        (Some(MediaSlot::Image), MediaIssue::UnknownImage { .. }) => {
            tr!("overlays_image_issue_unknown_image")
        }
        (Some(MediaSlot::Image), MediaIssue::ImageBytesMissing { .. }) => {
            tr!("overlays_image_issue_bytes_missing")
        }
        (Some(MediaSlot::Image), MediaIssue::ImageKindMismatch { format, .. }) => {
            tr!(
                "overlays_image_issue_kind_mismatch",
                format = format.as_str()
            )
        }
        _ => shared_issue_message(issue),
    }
}

fn shared_issue_message(issue: &MediaIssue) -> String {
    match issue {
        MediaIssue::UnknownClip { .. } => tr!("overlays_sound_issue_unknown_clip"),
        MediaIssue::ClipOutsideLibrary { .. } => tr!("overlays_sound_issue_outside_library"),
        MediaIssue::ClipBytesMissing { .. } => tr!("overlays_sound_issue_bytes_missing"),
        MediaIssue::ClipKindMismatch { format, .. } => {
            tr!(
                "overlays_sound_issue_kind_mismatch",
                format = format.as_str()
            )
        }
        MediaIssue::UnknownGlyph { .. } => tr!("overlays_icon_issue_unknown_glyph"),
        MediaIssue::UnknownImage { .. } => tr!("overlays_icon_issue_unknown_image"),
        MediaIssue::ImageBytesMissing { .. } => tr!("overlays_icon_issue_bytes_missing"),
        MediaIssue::ImageKindMismatch { format, .. } => {
            tr!(
                "overlays_icon_issue_kind_mismatch",
                format = format.as_str()
            )
        }
        MediaIssue::LookupFailed { reason, .. } => {
            tr!(
                "overlays_sound_issue_lookup_failed",
                reason = reason.as_str()
            )
        }
    }
}

pub(super) fn field_notes(
    issues: &[MediaIssue],
    key: &str,
    adopting: bool,
    refusal: Option<&str>,
) -> Vec<String> {
    if adopting {
        return vec![match media_slot(key) {
            Some(MediaSlot::Icon | MediaSlot::Image) => tr!("overlays_icon_importing"),
            Some(MediaSlot::Sound) | None => tr!("overlays_sound_adopting"),
        }];
    }
    let mut notes: Vec<String> = issues
        .iter()
        .filter(|issue| issue.key() == key)
        .map(issue_message)
        .collect();
    notes.extend(refusal.map(str::to_owned));
    notes
}

pub(super) fn badge_note(issues: &[MediaIssue]) -> Option<String> {
    issues.first().map(issue_message)
}

pub(super) fn notes_block(
    notes: Vec<String>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    if notes.is_empty() {
        return None;
    }
    let mut column = div()
        .mt(spacing(Spacing::Xxs, density))
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xxs, density))
        .font_family(cx.body_family())
        .text_size(FONT_XXS)
        .text_color(palette.warning);
    for note in notes {
        column = column.child(note);
    }
    Some(column.into_any_element())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use forge_overlay::config::{HEADLINE, ICON, IMAGE, SOUND};
    use forge_storage::{MediaFormat, MediaRefusal};
    use forge_types::OutputDevice;
    use time::OffsetDateTime;

    use super::*;

    const CLIP_ULID: &str = "01J9P4S2M7Q8V3X5Y6Z7A8B9C0";
    const OTHER_ULID: &str = "01J9P4S2M7Q8V3X5Y6Z7A8B9C1";
    const LEGACY_FILE: &str = "fanfare.mp3";
    const BLOB_ID: &str = "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8";

    fn clip(id: &str, name: &str) -> StoredClip {
        StoredClip {
            id: id.parse().expect("a ulid fixture"),
            name: name.to_owned(),
            file_path: PathBuf::from("/library/clip.wav"),
            volume: 1.0,
            output_device: OutputDevice::Default,
            hotkey: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            category: "General".to_owned(),
            loop_playback: false,
            duration_secs: None,
            builtin_id: None,
        }
    }

    fn library() -> Vec<ChoiceOption> {
        clip_choices(&[clip(CLIP_ULID, "Fanfare"), clip(OTHER_ULID, "Airhorn")])
    }

    fn values(options: &[ChoiceOption]) -> Vec<String> {
        options.iter().map(|option| option.value.clone()).collect()
    }

    fn refusal_of(result: AdoptionResult) -> Option<String> {
        match pick_outcome(result) {
            PickOutcome::Accepted => None,
            PickOutcome::Refused(message) => Some(message),
        }
    }

    fn unresolved_sound() -> MediaIssue {
        MediaIssue::UnknownClip {
            key: SOUND.to_owned(),
            clip: CLIP_ULID.to_owned(),
        }
    }

    fn verdict(verdict: AdoptionVerdict) -> AdoptionResult {
        Ok(Some(("Fanfare".to_owned(), verdict)))
    }

    mod sound_choices {
        use super::*;

        #[test]
        fn lead_with_silence_then_library_order() {
            let offered = sound_choices(&library(), &clip_reference(CLIP_ULID));

            assert_eq!(
                values(&offered),
                vec![
                    NO_SOUND.to_owned(),
                    clip_reference(CLIP_ULID),
                    clip_reference(OTHER_ULID),
                ]
            );
        }

        #[test]
        fn label_leading_choice_as_no_sound() {
            let offered = sound_choices(&library(), &clip_reference(CLIP_ULID));

            assert_eq!(offered[0].label, "overlays_sound_none");
        }

        #[test]
        fn offer_back_hand_placed_filename() {
            let offered = sound_choices(&library(), LEGACY_FILE);

            assert_eq!(
                offered.last().expect("the list is never empty"),
                &ChoiceOption::new(LEGACY_FILE, "overlays_sound_custom_file")
            );
        }

        #[test]
        fn add_no_custom_entry_for_library_reference() {
            let offered = sound_choices(&library(), &clip_reference(CLIP_ULID));

            assert_eq!(offered.len(), library().len() + 1);
        }
    }

    mod picked_clip {
        use rstest::rstest;

        use super::*;

        #[test]
        fn names_clip_of_sound_reference() {
            let reference = clip_reference(CLIP_ULID);

            assert_eq!(
                picked_clip(SOUND, &reference).map(|clip| clip.to_string()),
                Some(CLIP_ULID.to_owned())
            );
        }

        #[rstest]
        #[case::empty_pick(SOUND, String::new())]
        #[case::legacy_file(SOUND, LEGACY_FILE.to_owned())]
        #[case::unreadable_clip_id(SOUND, "clip:not-a-ulid".to_owned())]
        #[case::wording_key(HEADLINE, clip_reference(CLIP_ULID))]
        #[case::icon_key(ICON, clip_reference(CLIP_ULID))]
        fn returns_none_without_sound_reference(#[case] key: &str, #[case] value: String) {
            assert_eq!(picked_clip(key, &value), None);
        }
    }

    mod pick_outcome {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::adopted(verdict(AdoptionVerdict::Adopted))]
        #[case::already_managed(verdict(AdoptionVerdict::AlreadyManaged))]
        #[case::in_flight(verdict(AdoptionVerdict::InFlight))]
        fn accepts_clip_ending_in_library(#[case] result: AdoptionResult) {
            assert_eq!(refusal_of(result), None);
        }

        #[rstest]
        #[case::source_missing(
            verdict(AdoptionVerdict::SourceMissing),
            "soundboard_error_source_missing"
        )]
        #[case::vanished_row(Ok(None), "soundboard_error_clip_gone")]
        #[case::refused_import(
            verdict(AdoptionVerdict::Refused(MediaRefusal::TypeMismatch {
                label: "fanfare.wav".to_owned(),
                claimed: MediaFormat::Wav,
                detected: MediaFormat::Mp3,
            })),
            "soundboard_import_type_mismatch"
        )]
        #[case::store_error(
            Err(SoundboardError::ClipNotFound(CLIP_ULID.to_owned())),
            "soundboard_error_clip_gone"
        )]
        fn refuses_with_actionable_reason(#[case] result: AdoptionResult, #[case] expected: &str) {
            assert_eq!(refusal_of(result).as_deref(), Some(expected));
        }
    }

    mod issue_message {
        use rstest::rstest;

        use super::*;

        fn sound(build: fn(String, String) -> MediaIssue) -> MediaIssue {
            build(SOUND.to_owned(), CLIP_ULID.to_owned())
        }

        fn icon(build: fn(String, String) -> MediaIssue) -> MediaIssue {
            build(ICON.to_owned(), BLOB_ID.to_owned())
        }

        #[rstest]
        #[case::unknown_clip(unresolved_sound(), "overlays_sound_issue_unknown_clip")]
        #[case::clip_outside_library(
            sound(|key, clip| MediaIssue::ClipOutsideLibrary { key, clip }),
            "overlays_sound_issue_outside_library"
        )]
        #[case::clip_bytes_missing(
            sound(|key, clip| MediaIssue::ClipBytesMissing { key, clip }),
            "overlays_sound_issue_bytes_missing"
        )]
        #[case::clip_kind_mismatch(
            sound(|key, clip| MediaIssue::ClipKindMismatch { key, clip, format: MediaFormat::Png.to_string() }),
            "overlays_sound_issue_kind_mismatch"
        )]
        #[case::unknown_glyph(
            MediaIssue::UnknownGlyph { key: ICON.to_owned(), glyph: "no-such-glyph".to_owned() },
            "overlays_icon_issue_unknown_glyph"
        )]
        #[case::icon_unknown_image(
            icon(|key, image| MediaIssue::UnknownImage { key, image }),
            "overlays_icon_issue_unknown_image"
        )]
        #[case::image_slot_unknown_image(
            MediaIssue::UnknownImage { key: IMAGE.to_owned(), image: BLOB_ID.to_owned() },
            "overlays_image_issue_unknown_image"
        )]
        #[case::image_bytes_missing(
            icon(|key, image| MediaIssue::ImageBytesMissing { key, image }),
            "overlays_icon_issue_bytes_missing"
        )]
        #[case::image_kind_mismatch(
            icon(|key, image| MediaIssue::ImageKindMismatch { key, image, format: MediaFormat::Wav.to_string() }),
            "overlays_icon_issue_kind_mismatch"
        )]
        #[case::lookup_failed(
            MediaIssue::LookupFailed {
                key: SOUND.to_owned(),
                reference: CLIP_ULID.to_owned(),
                reason: "store offline".to_owned(),
            },
            "overlays_sound_issue_lookup_failed"
        )]
        fn states_reason_of_issue(#[case] issue: MediaIssue, #[case] expected: &str) {
            assert_eq!(issue_message(&issue), expected);
        }
    }

    mod field_notes {
        use super::*;

        #[test]
        fn running_copy_replaces_other_notes() {
            let notes = field_notes(&[unresolved_sound()], SOUND, true, Some("refused earlier"));

            assert_eq!(notes, vec!["overlays_sound_adopting".to_owned()]);
        }

        #[test]
        fn list_own_issues_then_last_refusal() {
            let notes = field_notes(
                &[
                    unresolved_sound(),
                    MediaIssue::UnknownClip {
                        key: HEADLINE.to_owned(),
                        clip: CLIP_ULID.to_owned(),
                    },
                ],
                SOUND,
                false,
                Some("refused"),
            );

            assert_eq!(
                notes,
                vec![
                    "overlays_sound_issue_unknown_clip".to_owned(),
                    "refused".to_owned(),
                ]
            );
        }
    }

    mod badge_note {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::no_issues(vec![], None)]
        #[case::first_issue(vec![unresolved_sound()], Some("overlays_sound_issue_unknown_clip"))]
        fn shows_first_unresolved_issue(
            #[case] issues: Vec<MediaIssue>,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(badge_note(&issues).as_deref(), expected);
        }
    }

    mod sound_messages {
        use rstest::rstest;

        fn catalog_entry(locale: &str, key: &str) -> String {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("locales")
                .join(locale)
                .join("overlay_designer.ftl");
            let catalog = std::fs::read_to_string(&path).unwrap();
            let head = format!("{key} =");
            catalog
                .lines()
                .find(|line| line.starts_with(&head))
                .unwrap_or_else(|| panic!("{locale}/overlay_designer.ftl is missing {key}"))
                .to_owned()
        }

        #[rstest]
        fn interpolate_call_site_arguments(
            #[values("en", "uk")] locale: &str,
            #[values(
                ("overlays_sound_none", &[][..]),
                ("overlays_sound_custom_file", &["name"][..]),
                ("overlays_sound_adopting", &[][..]),
                ("overlays_sound_issue_unknown_clip", &[][..]),
                ("overlays_sound_issue_outside_library", &[][..]),
                ("overlays_sound_issue_bytes_missing", &[][..]),
                ("overlays_sound_issue_kind_mismatch", &["format"][..]),
                ("overlays_sound_issue_lookup_failed", &["reason"][..]),
                ("overlays_icon_issue_unknown_glyph", &[][..]),
                ("overlays_icon_issue_unknown_image", &[][..]),
                ("overlays_icon_issue_bytes_missing", &[][..]),
                ("overlays_icon_issue_kind_mismatch", &["format"][..])
            )]
            message: (&str, &[&str]),
        ) {
            let (key, arguments) = message;
            let entry = catalog_entry(locale, key);

            let missing: Vec<&&str> = arguments
                .iter()
                .filter(|argument| !entry.contains(&format!("${argument}")))
                .collect();

            assert_eq!(missing, Vec::<&&str>::new());
        }
    }
}
