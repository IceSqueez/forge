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
    use forge_storage::test_support::stored_clip;
    use forge_types::ActionId;
    use rstest::rstest;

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

    mod holder_of_combo {
        use super::*;

        fn hold() -> (Vec<BindingRow>, TriggerInstanceId, TriggerInstanceId) {
            let (row, press, release) = hold_row("Ctrl+F1");
            (vec![row], press, release)
        }

        #[test]
        fn hold_skips_own_press_half() {
            let (rows, press, _) = hold();

            assert!(holder_of_combo(&rows, &[], "Ctrl+F1", Claimant::Trigger(press)).is_none());
        }

        #[test]
        fn hold_skips_own_release_half() {
            let (rows, _, release) = hold();

            assert!(holder_of_combo(&rows, &[], "Ctrl+F1", Claimant::Trigger(release)).is_none());
        }

        #[rstest]
        #[case::unrelated_binding(Claimant::Trigger(TriggerInstanceId::new()))]
        #[case::new_binding(Claimant::NewTrigger)]
        fn hold_holds_against_other_claimant(#[case] claimant: Claimant) {
            let (rows, _, _) = hold();

            assert!(holder_of_combo(&rows, &[], "Ctrl+F1", claimant).is_some());
        }

        #[test]
        fn new_trigger_joins_row_with_free_other_edge() {
            let rows = vec![press_row("F9", Some("Scene"))];

            assert_eq!(
                holder_of_combo(&rows, &[], "F9", Claimant::NewTrigger),
                None
            );
        }

        #[test]
        fn clip_cannot_join_trigger_row() {
            let rows = vec![press_row("F9", Some("Scene"))];

            assert_eq!(
                holder_of_combo(&rows, &[], "F9", Claimant::Clip(None)),
                Some(ComboHolder::Action(Some("Scene".to_owned())))
            );
        }

        #[test]
        fn names_trigger_row_before_clip_sharing_combo() {
            let rows = vec![press_row("F9", Some("Scene"))];
            let clips = vec![clip_key("F9", "airhorn")];

            assert_eq!(
                holder_of_combo(&rows, &clips, "F9", Claimant::Clip(None)),
                Some(ComboHolder::Action(Some("Scene".to_owned())))
            );
        }

        #[test]
        fn clip_recapturing_own_key_finds_no_holder() {
            let held = clip_key("F9", "airhorn");
            let clips = vec![held.clone()];

            assert_eq!(
                holder_of_combo(&[], &clips, "F9", Claimant::Clip(Some(held.id))),
                None
            );
        }

        #[rstest]
        #[case::other_clip(Claimant::Clip(Some(ClipId::new())))]
        #[case::clip_being_added(Claimant::Clip(None))]
        #[case::new_trigger(Claimant::NewTrigger)]
        #[case::rebound_trigger(Claimant::Trigger(TriggerInstanceId::new()))]
        fn clip_holds_combo_against_claimant(#[case] claimant: Claimant) {
            let held = clip_key("F9", "airhorn");
            let clips = vec![held.clone()];

            assert_eq!(
                holder_of_combo(&[], &clips, "F9", claimant),
                Some(ComboHolder::Clip {
                    id: held.id,
                    name: held.name,
                })
            );
        }

        #[test]
        fn hand_typed_clip_key_conflicts_with_canonical_spelling() {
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
    }

    mod combo_holder {
        use super::*;

        #[test]
        fn ignores_rows_bound_to_other_combo() {
            let (row, _, _) = hold_row("Ctrl+F1");

            assert!(combo_holder(&[row], "Ctrl+F2", None).is_none());
        }
    }

    mod holder_label {
        use super::*;

        #[rstest]
        #[case::action(ComboHolder::Action(Some("Scene".to_owned())), "Scene")]
        #[case::unassigned(ComboHolder::Action(None), "an unassigned binding")]
        #[case::clip(
            ComboHolder::Clip {
                id: ClipId::new(),
                name: "airhorn".to_owned(),
            },
            "Soundboard: airhorn"
        )]
        fn names_action_or_soundboard_clip(#[case] holder: ComboHolder, #[case] expected: &str) {
            crate::test_support::install_language(Language::En);

            let label = holder
                .label()
                .replace(forge_ui_base::test_support::FORMAT_ISOLATES, "");

            assert_eq!(label, expected);
        }
    }
}
