use std::sync::Arc;

use forge_components::{ConfirmTone, ForgePalette, confirm_modal, overlay, tr};
use forge_storage::{DataProvider, StoredClip};
use forge_types::{ClipId, TriggerInstanceId};
use gpui::{AnyElement, ClickEvent, Context, SharedString, prelude::*};

use forge_hotkey::HotkeyReconciler;
use forge_hotkey::{BindingRow, HotkeyError, delete_binding};
use forge_hotkey::{HotkeySyncedClipsRepo, clear_clip_combo, stored_combo};

#[derive(Clone, Debug)]
pub struct ClipKey {
    pub id: ClipId,
    pub name: String,
    pub combo: String,
}

pub fn clip_keys(clips: &[StoredClip]) -> Vec<ClipKey> {
    clips
        .iter()
        .filter_map(|clip| {
            stored_combo(clip).map(|combo| ClipKey {
                id: clip.id,
                name: clip.name.clone(),
                combo,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claimant {
    NewTrigger,
    Trigger(TriggerInstanceId),
    Clip(Option<ClipId>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComboHolder {
    Action(Option<String>),
    Clip { id: ClipId, name: String },
}

impl ComboHolder {
    pub fn label(&self) -> String {
        match self {
            ComboHolder::Action(Some(name)) => name.clone(),
            ComboHolder::Action(None) => tr!("hotkeys_conflict_holder_unassigned"),
            ComboHolder::Clip { name, .. } => {
                tr!("hotkeys_conflict_holder_clip", name = name.as_str())
            }
        }
    }
}

pub fn combo_holder<'a>(
    rows: &'a [BindingRow],
    combo: &str,
    target: Option<TriggerInstanceId>,
) -> Option<&'a BindingRow> {
    rows.iter().find(|row| {
        row.combo == combo
            && !row
                .halves()
                .any(|(_, half)| Some(half.instance_id) == target)
    })
}

pub fn holder_of_combo(
    rows: &[BindingRow],
    clips: &[ClipKey],
    combo: &str,
    claimant: Claimant,
) -> Option<ComboHolder> {
    let row = match claimant {
        Claimant::NewTrigger => {
            combo_holder(rows, combo, None).filter(|row| row.free_edge().is_none())
        }
        Claimant::Trigger(target) => combo_holder(rows, combo, Some(target)),
        Claimant::Clip(_) => combo_holder(rows, combo, None),
    };
    if let Some(row) = row {
        return Some(ComboHolder::Action(
            row.primary_action().map(|(_, name)| name.clone()),
        ));
    }
    clips
        .iter()
        .find(|clip| clip.combo == combo && claimant != Claimant::Clip(Some(clip.id)))
        .map(|clip| ComboHolder::Clip {
            id: clip.id,
            name: clip.name.clone(),
        })
}

#[derive(Clone, Default)]
pub struct ComboHolders {
    pub rows: Arc<Vec<BindingRow>>,
    pub clips: Vec<ClipKey>,
}

impl ComboHolders {
    pub fn holder_of(&self, combo: &str, claimant: Claimant) -> Option<ComboHolder> {
        holder_of_combo(&self.rows, &self.clips, combo, claimant)
    }
}

pub async fn release_holder(
    holder: ComboHolder,
    combo: String,
    reconciler: Arc<HotkeyReconciler>,
    backend: Arc<dyn DataProvider>,
) -> Result<(), HotkeyError> {
    match holder {
        ComboHolder::Action(_) => delete_binding(reconciler, backend, combo).await,
        ComboHolder::Clip { id, .. } => {
            let repo = HotkeySyncedClipsRepo::wrap(backend.soundboard_clips_repo(), reconciler);
            clear_clip_combo(repo, id).await
        }
    }
}

pub struct ConflictChoices<V: 'static> {
    pub on_cancel: fn(&mut V, &mut Context<V>),
    pub on_replace: fn(&mut V, &mut Context<V>),
}

pub fn conflict_prompt<V: 'static>(
    scope: &'static str,
    item_name: impl Into<SharedString>,
    holder: &str,
    palette: &ForgePalette,
    cx: &mut Context<V>,
    choices: ConflictChoices<V>,
) -> AnyElement {
    let ConflictChoices {
        on_cancel,
        on_replace,
    } = choices;
    let card = confirm_modal(
        tr!("hotkeys_conflict_title"),
        tr!("hotkeys_conflict_body", holder = holder),
        ConfirmTone::Destructive,
        palette,
    )
    .item_name(item_name)
    .esc_hint(tr!("widget_confirm_esc_to_cancel"))
    .on_cancel(
        SharedString::from(format!("{scope}-conflict-cancel")),
        tr!("common_cancel"),
        cx.listener(move |this, _: &ClickEvent, _, cx| on_cancel(this, cx)),
    )
    .on_confirm(
        SharedString::from(format!("{scope}-conflict-replace")),
        tr!("hotkeys_conflict_replace"),
        cx.listener(move |this, _: &ClickEvent, _, cx| on_replace(this, cx)),
    );

    let weak = cx.entity().downgrade();
    overlay(card, palette)
        .on_dismiss(
            SharedString::from(format!("{scope}-conflict-dismiss")),
            move |_window, cx| {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the view may close before the result arrives"
                )]
                let _ = weak.update(cx, on_cancel);
            },
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use forge_types::{ActionId, OutputDevice};
    use time::OffsetDateTime;

    use super::*;
    use forge_hotkey::BindingHalf;

    fn half(instance_id: TriggerInstanceId, action: Option<&str>) -> BindingHalf {
        BindingHalf {
            instance_id,
            enabled: true,
            action: action.map(|name| (ActionId::new(), name.to_owned())),
        }
    }

    fn press_row(combo: &str, action: Option<&str>) -> BindingRow {
        let press = TriggerInstanceId::new();
        BindingRow {
            key: press,
            combo: combo.to_owned(),
            registered: true,
            press: Some(half(press, action)),
            release: None,
        }
    }

    fn hold_row(combo: &str) -> (BindingRow, TriggerInstanceId, TriggerInstanceId) {
        let press = TriggerInstanceId::new();
        let release = TriggerInstanceId::new();
        let row = BindingRow {
            key: press,
            combo: combo.to_owned(),
            registered: true,
            press: Some(half(press, Some("Mute mic"))),
            release: Some(half(release, None)),
        };
        (row, press, release)
    }

    fn clip_key(combo: &str, name: &str) -> ClipKey {
        ClipKey {
            id: ClipId::new(),
            name: name.to_owned(),
            combo: combo.to_owned(),
        }
    }

    fn stored_clip(name: &str, hotkey: Option<&str>) -> StoredClip {
        StoredClip {
            id: ClipId::new(),
            name: name.to_owned(),
            file_path: format!("/clips/{name}.wav").into(),
            volume: 1.0,
            output_device: OutputDevice::Default,
            hotkey: hotkey.map(str::to_owned),
            created_at: OffsetDateTime::now_utc(),
            category: String::new(),
            loop_playback: false,
            duration_secs: None,
            builtin_id: None,
        }
    }

    #[test]
    fn a_hold_is_one_holder_for_whichever_half_is_being_edited() {
        let (row, press, release) = hold_row("Ctrl+F1");
        let rows = vec![row];

        for (case, claimant, expect_holder) in [
            ("editing the press half", Claimant::Trigger(press), false),
            (
                "editing the release half",
                Claimant::Trigger(release),
                false,
            ),
            (
                "editing an unrelated binding",
                Claimant::Trigger(TriggerInstanceId::new()),
                true,
            ),
            ("adding a new binding", Claimant::NewTrigger, true),
        ] {
            assert_eq!(
                holder_of_combo(&rows, &[], "Ctrl+F1", claimant).is_some(),
                expect_holder,
                "wrong holder verdict while {case}"
            );
        }
    }

    #[test]
    fn combo_holder_ignores_rows_bound_to_another_combo() {
        let (row, _, _) = hold_row("Ctrl+F1");
        let rows = vec![row];

        assert!(combo_holder(&rows, "Ctrl+F2", None).is_none());
    }

    #[test]
    fn only_a_new_trigger_may_join_a_row_whose_other_edge_is_free() {
        let rows = vec![press_row("F9", Some("Scene"))];

        for (claimant, expected) in [
            (Claimant::NewTrigger, None),
            (
                Claimant::Clip(None),
                Some(ComboHolder::Action(Some("Scene".to_owned()))),
            ),
        ] {
            assert_eq!(
                holder_of_combo(&rows, &[], "F9", claimant),
                expected,
                "{claimant:?}"
            );
        }
    }

    #[test]
    fn a_trigger_row_is_named_before_a_clip_sharing_its_combo() {
        let rows = vec![press_row("F9", Some("Scene"))];
        let clips = vec![clip_key("F9", "airhorn")];

        assert_eq!(
            holder_of_combo(&rows, &clips, "F9", Claimant::Clip(None)),
            Some(ComboHolder::Action(Some("Scene".to_owned())))
        );
    }

    #[test]
    fn a_clip_holds_its_combo_against_every_claimant_but_itself() {
        let held = clip_key("F9", "airhorn");
        let clips = vec![held.clone()];
        let as_holder = Some(ComboHolder::Clip {
            id: held.id,
            name: held.name.clone(),
        });

        for (case, claimant, expected) in [
            (
                "the clip recapturing its own key",
                Claimant::Clip(Some(held.id)),
                None,
            ),
            (
                "another clip",
                Claimant::Clip(Some(ClipId::new())),
                as_holder.clone(),
            ),
            (
                "a clip being added",
                Claimant::Clip(None),
                as_holder.clone(),
            ),
            ("a new trigger", Claimant::NewTrigger, as_holder.clone()),
            (
                "a trigger being rebound",
                Claimant::Trigger(TriggerInstanceId::new()),
                as_holder.clone(),
            ),
        ] {
            assert_eq!(
                holder_of_combo(&[], &clips, "F9", claimant),
                expected,
                "wrong holder for {case}"
            );
        }
    }

    #[test]
    fn a_hand_typed_clip_key_conflicts_with_its_captured_canonical_spelling() {
        let typed = stored_clip("airhorn", Some("ctrl+f9"));
        let clips = clip_keys(&[typed.clone(), stored_clip("bell", Some("  "))]);

        assert_eq!(
            holder_of_combo(&[], &clips, "Ctrl+F9", Claimant::NewTrigger),
            Some(ComboHolder::Clip {
                id: typed.id,
                name: typed.name,
            })
        );
    }

    #[test]
    fn a_holder_is_labelled_by_its_action_or_its_soundboard_clip() {
        crate::test_support::install_language(Language::En);

        for (holder, expected) in [
            (ComboHolder::Action(Some("Scene".to_owned())), "Scene"),
            (ComboHolder::Action(None), "an unassigned binding"),
            (
                ComboHolder::Clip {
                    id: ClipId::new(),
                    name: "airhorn".to_owned(),
                },
                "Soundboard: airhorn",
            ),
        ] {
            let label = holder
                .label()
                .replace(forge_ui_base::test_support::FORMAT_ISOLATES, "");
            assert_eq!(label, expected, "{holder:?}");
        }
    }
}
