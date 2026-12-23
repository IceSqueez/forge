use std::sync::Arc;

use forge_components::{ConfirmTone, ForgePalette, confirm_modal, overlay, tr};
use forge_storage::{DataProvider, StoredClip};
use forge_types::{ClipId, TriggerInstanceId};
use gpui::{AnyElement, ClickEvent, Context, SharedString, prelude::*};

use forge_hotkey::HotkeyReconciler;
use forge_hotkey::{BindingRow, HotkeyError, delete_binding};
use forge_hotkey::{HotkeySyncedClipsRepo, clear_clip_combo, stored_combo};

#[derive(Clone, Debug)]
pub(crate) struct ClipKey {
    pub(crate) id: ClipId,
    pub(crate) name: String,
    pub(crate) combo: String,
}

pub(crate) fn clip_keys(clips: &[StoredClip]) -> Vec<ClipKey> {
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
pub(crate) enum Claimant {
    NewTrigger,
    Trigger(TriggerInstanceId),
    Clip(Option<ClipId>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ComboHolder {
    Action(Option<String>),
    Clip { id: ClipId, name: String },
}

impl ComboHolder {
    pub(crate) fn label(&self) -> String {
        match self {
            ComboHolder::Action(Some(name)) => name.clone(),
            ComboHolder::Action(None) => tr!("hotkeys_conflict_holder_unassigned"),
            ComboHolder::Clip { name, .. } => {
                tr!("hotkeys_conflict_holder_clip", name = name.as_str())
            }
        }
    }
}

pub(crate) fn combo_holder<'a>(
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

pub(crate) fn holder_of_combo(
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
pub(crate) struct ComboHolders {
    pub(crate) rows: Arc<Vec<BindingRow>>,
    pub(crate) clips: Vec<ClipKey>,
}

impl ComboHolders {
    pub(crate) fn holder_of(&self, combo: &str, claimant: Claimant) -> Option<ComboHolder> {
        holder_of_combo(&self.rows, &self.clips, combo, claimant)
    }
}

pub(crate) async fn release_holder(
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

pub(crate) struct ConflictChoices<V: 'static> {
    pub(crate) on_cancel: fn(&mut V, &mut Context<V>),
    pub(crate) on_replace: fn(&mut V, &mut Context<V>),
}

pub(crate) fn conflict_prompt<V: 'static>(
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
