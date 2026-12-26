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
