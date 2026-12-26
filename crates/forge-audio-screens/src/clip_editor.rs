use forge_components::FONT_LABEL;
use forge_components::FONT_XXS;
use forge_components::TINT_FILL_ALPHA;
use forge_components::design_rems;
use forge_components::{ActivePresentation, Density, ForgePalette, TINT_BORDER_ALPHA};
use std::path::PathBuf;

use forge_components::{
    BORDER_THIN, ChipGlyph, FONT_XS, Icon, InputEvent, KeyActivated, Radius, Spacing, TextInput,
    chip, ghost_button_with_icon, icon, integration_disabled_notice, modal, overlay,
    primary_button, radius, scaled, secondary_button, spacing, toggle, tr, with_alpha,
};
use forge_types::ClipId;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, Keystroke, Rems, SharedString,
    Subscription, Window, div, prelude::*, px,
};

use crate::soundboard::hotkeys_notice::hotkeys_integration;
use crate::soundboard::{
    audio_dialog_extensions, category_color, category_label, field_lite_label,
};
use forge_binding_capture::keycaps;
use forge_binding_capture::{CapturedKey, ComboCapture, captured_key, warn_if_typing_key};
use forge_binding_capture::{
    Claimant, ComboHolder, ComboHolders, ConflictChoices, conflict_prompt,
};
use forge_integration_presence::{IntegrationSwitch, SwitchWatch};
use forge_soundboard::SoundCategory;
use forge_ui_base::integration_name;

const MODAL_W: gpui::Rems = design_rems(440.0);
const LABEL_FS: Rems = FONT_LABEL;
const HINT_FS: Rems = FONT_XXS;
const KEY_DISPLAY_PAD_H: gpui::Pixels = px(11.0);
const KEY_DISPLAY_RADIUS: gpui::Rems = design_rems(7.0);
const KEY_DISPLAY_GAP: gpui::Pixels = px(7.0);
const KEY_LISTEN_GLYPH: gpui::Rems = design_rems(12.0);
const KEY_BUTTON_HEIGHT: gpui::Rems = design_rems(32.0);

pub(crate) struct ClipDraft {
    pub(crate) edit_id: Option<ClipId>,
    pub(crate) name: String,
    pub(crate) file_path: PathBuf,
    pub(crate) category: String,
    pub(crate) loop_playback: bool,
    pub(crate) hotkey: Option<String>,
    pub(crate) release: Option<ComboHolder>,
}

pub(crate) enum ClipEditorEvent {
    Submit(ClipDraft),
    Cancel,
}

pub(crate) struct ClipEditorLaunch {
    pub(crate) edit_id: Option<ClipId>,
    pub(crate) name: String,
    pub(crate) category: String,
    pub(crate) file_path: Option<PathBuf>,
    pub(crate) loop_playback: bool,
    pub(crate) hotkey: Option<String>,
}

struct PendingConflict {
    combo: String,
    holder: ComboHolder,
}

struct KeyField {
    combo: Option<String>,
    capture: ComboCapture,
    holders: ComboHolders,
    conflict: Option<PendingConflict>,
    release: Option<ComboHolder>,
}

pub(crate) struct ClipEditor {
    file_path: Option<PathBuf>,
    name_input: Entity<TextInput>,
    category: String,
    loop_playback: bool,
    saving: bool,
    error: Option<SharedString>,
    edit_id: Option<ClipId>,
    key: Option<KeyField>,
    kept_hotkey: Option<String>,
    integrations: Option<SwitchWatch>,
    rt_handle: tokio::runtime::Handle,
    _name_sub: Subscription,
}

impl EventEmitter<ClipEditorEvent> for ClipEditor {}

impl ClipEditor {
    pub(crate) fn new(
        launch: ClipEditorLaunch,
        holders: Option<ComboHolders>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| TextInput::new(tr!("soundboard_modal_name_placeholder"), cx));
        if !launch.name.is_empty() {
            let name = launch.name;
            name_input.update(cx, |ti, cx| ti.set_content(name, cx));
        }
        let name_sub = cx.subscribe(
            &name_input,
            |this, _input, event: &InputEvent, cx| match event {
                InputEvent::Submitted(_) => this.submit(cx),
                InputEvent::Cancelled => this.cancel(cx),
                InputEvent::Changed(_) => cx.notify(),
                InputEvent::Blurred(_) => {}
            },
        );
        let kept_hotkey = launch.hotkey.clone();
        let key = holders.map(|holders| KeyField {
            combo: launch.hotkey,
            capture: ComboCapture::default(),
            holders,
            conflict: None,
            release: None,
        });
        ClipEditor {
            file_path: launch.file_path,
            name_input,
            category: launch.category,
            loop_playback: launch.loop_playback,
            saving: false,
            error: None,
            edit_id: launch.edit_id,
            key,
            kept_hotkey,
            integrations: None,
            rt_handle,
            _name_sub: name_sub,
        }
    }

    #[must_use]
    pub(crate) fn with_integration_switch(
        mut self,
        switch: IntegrationSwitch,
        cx: &mut Context<Self>,
    ) -> Self {
        self.integrations = Some(switch.watch(cx, |this: &mut Self, off, cx| {
            if let Some(integrations) = &mut this.integrations {
                integrations.replace(off, cx);
            }
        }));
        self
    }

    fn enable_hotkeys(&mut self, cx: &mut Context<Self>) {
        if let Some(integrations) = &self.integrations {
            integrations.enable(&hotkeys_integration());
        }
        cx.notify();
    }

    fn render_hotkeys_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let integrations = self.integrations.as_ref()?;
        let hotkeys = hotkeys_integration();
        if !integrations.is_off(&hotkeys) {
            return None;
        }
        let palette = cx.palette();
        let name = integration_name(&hotkeys).to_string();
        Some(
            integration_disabled_notice(
                "sb-modal-hotkeys-enable",
                tr!("soundboard_modal_key_disabled", name = name.clone()),
                tr!("integration_disabled_enable", name = name),
                &palette,
            )
            .on_enable(cx.listener(|this, _: &ClickEvent, _, cx| this.enable_hotkeys(cx)))
            .into_any_element(),
        )
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_input.update(cx, |f, cx| f.focus(window, cx));
    }

    pub(crate) fn set_holders(&mut self, holders: ComboHolders, cx: &mut Context<Self>) {
        if let Some(key) = &mut self.key {
            key.holders = holders;
        }
        cx.notify();
    }

    pub(crate) fn set_saving(&mut self, cx: &mut Context<Self>) {
        self.saving = true;
        self.error = None;
        cx.notify();
    }

    pub(crate) fn fail_save(&mut self, message: String, cx: &mut Context<Self>) {
        self.saving = false;
        self.error = Some(message.into());
        cx.notify();
    }

    fn set_category(&mut self, category: String, cx: &mut Context<Self>) {
        self.category = category;
        cx.notify();
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        self.loop_playback = !self.loop_playback;
        cx.notify();
    }

    fn browse_file(&mut self, cx: &mut Context<Self>) {
        let filter = forge_ui_base::DialogFilter {
            name: tr!("soundboard_file_filter_audio"),
            extensions: audio_dialog_extensions(),
        };
        forge_ui_base::run_async(
            &self.rt_handle,
            forge_ui_base::pick_file(Some(filter)),
            |this, picked, cx| {
                if let Some(path) = picked {
                    this.apply_picked_file(path, cx);
                }
            },
            cx,
        );
    }

    fn apply_picked_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.file_path = Some(path.clone());
        self.error = None;
        let name_input = self.name_input.clone();
        if name_input.read(cx).content().trim().is_empty()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            let stem = stem.to_owned();
            name_input.update(cx, |ti, cx| ti.set_content(stem, cx));
        }
        cx.notify();
    }

    fn capturing(&self) -> bool {
        self.key.as_ref().is_some_and(|key| key.capture.is_active())
    }

    fn start_key_capture(&mut self, cx: &mut Context<Self>) {
        let Some(key) = &mut self.key else {
            return;
        };
        key.capture.start(cx, Self::on_capture_keystroke);
        cx.notify();
    }

    fn on_capture_keystroke(&mut self, keystroke: Keystroke, cx: &mut Context<Self>) -> bool {
        if !self.capturing() {
            return false;
        }
        match captured_key(&keystroke) {
            CapturedKey::Cancel => self.stop_key_capture(cx),
            CapturedKey::Combo(combo) => self.on_captured_combo(combo, cx),
            CapturedKey::Unusable => {}
        }
        true
    }

    fn stop_key_capture(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &mut self.key {
            key.capture.stop();
        }
        cx.notify();
    }

    fn on_captured_combo(&mut self, combo: String, cx: &mut Context<Self>) {
        let claimant = Claimant::Clip(self.edit_id);
        let Some(key) = &mut self.key else {
            return;
        };
        key.capture.stop();
        warn_if_typing_key(&combo, cx);
        match key.holders.holder_of(&combo, claimant) {
            Some(holder) => key.conflict = Some(PendingConflict { combo, holder }),
            None => {
                key.combo = Some(combo);
                key.release = None;
            }
        }
        cx.notify();
    }

    fn replace_holder(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &mut self.key
            && let Some(PendingConflict { combo, holder }) = key.conflict.take()
        {
            key.combo = Some(combo);
            key.release = Some(holder);
        }
        cx.notify();
    }

    fn cancel_conflict(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &mut self.key {
            key.conflict = None;
        }
        cx.notify();
    }

    fn clear_key(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &mut self.key {
            key.capture.stop();
            key.combo = None;
            key.release = None;
        }
        cx.notify();
    }

    fn is_saveable(&self, cx: &App) -> bool {
        !self.saving
            && !self.capturing()
            && self.file_path.is_some()
            && !self.name_input.read(cx).content().trim().is_empty()
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.is_saveable(cx) {
            self.error = Some(tr!("soundboard_modal_validation_error").into());
            cx.notify();
            return;
        }
        let Some(file_path) = self.file_path.clone() else {
            return;
        };
        let (hotkey, release) = match &self.key {
            Some(key) => (key.combo.clone(), key.release.clone()),
            None => (self.kept_hotkey.clone(), None),
        };
        let draft = ClipDraft {
            edit_id: self.edit_id,
            name: self.name_input.read(cx).content().trim().to_owned(),
            file_path,
            category: self.category.clone(),
            loop_playback: self.loop_playback,
            hotkey,
            release,
        };
        self.error = None;
        cx.emit(ClipEditorEvent::Submit(draft));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(ClipEditorEvent::Cancel);
    }

    fn render_key_field(&self, key: &KeyField, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let density = cx.density();
        let capturing = key.capture.is_active();
        let border = if capturing {
            palette.success
        } else {
            palette.border_input
        };
        let mut display = div()
            .id("sb-modal-key-display")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(scaled(KEY_DISPLAY_GAP, density))
            .h(KEY_BUTTON_HEIGHT)
            .px(scaled(KEY_DISPLAY_PAD_H, density))
            .rounded(KEY_DISPLAY_RADIUS)
            .border(BORDER_THIN)
            .border_color(border)
            .bg(palette.shell)
            .cursor_pointer()
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.start_key_capture(cx)));
        display = match (&key.combo, capturing) {
            (_, true) => display
                .child(icon(Icon::Keyboard, KEY_LISTEN_GLYPH, palette.success))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.success)
                        .child(tr!("hotkeys_capture_prompt")),
                ),
            (Some(combo), false) => display.child(keycaps(combo, &palette, density, cx)),
            (None, false) => display.child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(tr!("soundboard_modal_key_none")),
            ),
        };

        let set_label = if key.combo.is_some() {
            tr!("soundboard_modal_key_change")
        } else {
            tr!("soundboard_modal_key_set")
        };
        let set = ghost_button_with_icon(Icon::Keyboard, set_label, &palette)
            .density(density)
            .height(KEY_BUTTON_HEIGHT)
            .on_click(
                "sb-modal-key-set",
                cx.listener(|this, _: &ClickEvent, _, cx| this.start_key_capture(cx)),
            );
        let clear = key.combo.as_ref().map(|_| {
            ghost_button_with_icon(Icon::X, tr!("soundboard_modal_key_clear"), &palette)
                .density(density)
                .height(KEY_BUTTON_HEIGHT)
                .on_click(
                    "sb-modal-key-clear",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.clear_key(cx)),
                )
        });

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Sm, density))
                    .child(display)
                    .child(div().flex_none().child(set))
                    .children(clear.map(|clear| div().flex_none().child(clear))),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(HINT_FS)
                    .text_color(palette.text_faint)
                    .child(tr!("soundboard_modal_key_hint")),
            )
            .children(self.render_hotkeys_notice(cx))
            .into_any_element()
    }

    fn render_conflict(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = self.key.as_ref()?.conflict.as_ref()?;
        let palette = cx.palette();
        Some(conflict_prompt(
            "sb-modal-key",
            pending.combo.clone(),
            &pending.holder.label(),
            &palette,
            cx,
            ConflictChoices {
                on_cancel: Self::cancel_conflict,
                on_replace: Self::replace_holder,
            },
        ))
    }
}

impl ClipEditor {
    fn render_file_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file_set = self.file_path.is_some();
        let file_label: String = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| tr!("soundboard_modal_no_file"));
        let browse = ghost_button_with_icon(
            Icon::FolderOpen,
            tr!("soundboard_modal_browse_btn"),
            palette,
        )
        .density(density)
        .on_click(
            "sb-modal-browse",
            cx.listener(|this, _: &ClickEvent, _, cx| this.browse_file(cx)),
        );
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XS)
                    .text_color(if file_set {
                        palette.text_secondary
                    } else {
                        palette.text_muted
                    })
                    .child(file_label),
            )
            .child(browse)
            .into_any_element()
    }

    fn render_category_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density));
        for (idx, cat) in SoundCategory::ALL
            .map(SoundCategory::as_str)
            .iter()
            .enumerate()
        {
            let active = self.category == *cat;
            let color = category_color(cat, palette);
            let value = (*cat).to_owned();
            row = row.child(
                chip(category_label(cat), ChipGlyph::Dot(color), active, palette).on_click(
                    ("sb-modal-cat", idx),
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_category(value.clone(), cx)
                    }),
                ),
            );
        }
        row.into_any_element()
    }

    fn render_loop_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.text_primary)
                            .child(tr!("soundboard_modal_loop_label")),
                    )
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(HINT_FS)
                            .text_color(palette.text_faint)
                            .child(tr!("soundboard_modal_loop_hint")),
                    ),
            )
            .child(toggle(self.loop_playback, palette).on_click(
                "sb-modal-loop",
                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_loop(cx)),
            ))
            .into_any_element()
    }

    fn render_footer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let saveable = self.is_saveable(cx);
        let hint = div()
            .flex_1()
            .font_family(cx.body_family())
            .text_size(LABEL_FS)
            .text_color(palette.text_faint)
            .child(if !saveable {
                tr!("soundboard_modal_fill_required")
            } else if self.edit_id.is_some() {
                tr!("soundboard_modal_ready_edit")
            } else {
                tr!("soundboard_modal_ready")
            });
        let cancel = secondary_button(tr!("soundboard_modal_cancel_btn"), palette).on_click(
            "sb-modal-cancel",
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
        );
        let save = primary_button(tr!("soundboard_modal_save_btn"), palette)
            .disabled(!saveable)
            .on_click(
                "sb-modal-save",
                cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx)),
            );
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(Spacing::Sm, density))
            .child(hint)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(cancel)
                    .child(save),
            )
            .into_any_element()
    }
}

fn clip_error_banner(
    error: SharedString,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .p(spacing(Spacing::Xs, density))
        .rounded(radius(Radius::Sm))
        .bg(with_alpha(palette.danger, TINT_FILL_ALPHA))
        .border(BORDER_THIN)
        .border_color(with_alpha(palette.danger, TINT_BORDER_ALPHA))
        .child(icon(Icon::InfoCircle, FONT_XS, palette.danger))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_primary)
                .child(error),
        )
}

impl Render for ClipEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let file_row = self.render_file_row(&palette, density, cx);
        let category_row = self.render_category_row(&palette, density, cx);
        let loop_row = self.render_loop_row(&palette, density, cx);
        let footer = self.render_footer(&palette, density, cx);
        let key_field = self.key.as_ref().map(|key| self.render_key_field(key, cx));

        let mut body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .child(field_lite_label(
                tr!("soundboard_modal_section_name"),
                &palette,
                density,
                cx,
            ))
            .child(div().child(self.name_input.clone()))
            .child(field_lite_label(
                tr!("soundboard_modal_section_category"),
                &palette,
                density,
                cx,
            ))
            .child(category_row)
            .child(field_lite_label(
                tr!("soundboard_modal_section_file"),
                &palette,
                density,
                cx,
            ))
            .child(file_row)
            .child(field_lite_label(
                tr!("soundboard_modal_section_playback"),
                &palette,
                density,
                cx,
            ))
            .child(loop_row);

        if let Some(key_field) = key_field {
            body = body
                .child(field_lite_label(
                    tr!("soundboard_modal_section_key"),
                    &palette,
                    density,
                    cx,
                ))
                .child(key_field);
        }

        if let Some(error) = self.error.clone() {
            body = body.child(clip_error_banner(error, &palette, density, cx));
        }

        let title = if self.edit_id.is_some() {
            tr!("soundboard_modal_title_edit")
        } else {
            tr!("soundboard_modal_title_add")
        };
        let card = modal(title, body, &palette)
            .header_icon(Icon::Music, palette.accent_peach)
            .width(MODAL_W)
            .footer(footer)
            .on_close(
                "sb-modal-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );
        let view = cx.entity();
        let editor = overlay(card, &palette).busy(self.saving).on_dismiss(
            "sb-modal-scrim",
            move |_window, cx| {
                view.update(cx, |this, cx| this.cancel(cx));
            },
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(editor)
            .children(self.render_conflict(cx))
    }
}
