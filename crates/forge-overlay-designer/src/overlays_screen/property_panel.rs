use forge_components::Density;
use forge_components::Radius;
use forge_components::design_rems;
use forge_components::radius;
use forge_form_kit::ChoiceOption;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_XXS, ForgePalette, KeyActivated, Picker, PickerEvent,
    PickerItem, PickerLabels, field_label, scaled, section_label, tr,
};
use forge_overlay::config::{BORDER_COLOR, SOUND_OPTIONS_KEY, SPEECH_VOICE, with_split_accent};
use forge_overlay::{ConfigSection, MediaIssue, MediaSlot, SectionedField, media_slot};
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_registry::FormField;
use forge_speech_types::ENGINE_VOICE_OPTIONS_KEY;
use forge_storage::{OverlayConfig, OverlayId};
use forge_types::ClipId;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Pixels, Rems, Rgba, SharedString, Subscription,
    Window, div, prelude::*, px,
};

use super::base_sections::{BaseEvent, BaseState, FIELD_SECTIONS, base_hint, base_label, hinted};
use super::color_choice::{ColorChoices, settle_background_choice, stored_color_tint};
use super::latest_section::LatestState;
use super::motion_notices::MotionNotices;
use super::motion_timing::{motion_hint, motion_label};
use super::sound_choice::{PickOutcome, field_notes, notes_block, picked_clip, sound_choices};
use super::voice_choice::speech_voice_choices;
use crate::overlays_screen::delivery_failure::delivery_failure;
use forge_form_kit::{
    ChoiceDropdown, ChoiceSupport, ConfigField, ConfigFieldHandlers, FieldCapabilities,
    FoldContext, choice_entries, collect_field_values, fold_config_field, render_config_control,
    resolve_dependent_choices, set_picked_value, sparse_overrides, toggle_bool_field,
};
use forge_form_kit::{IconImage, IconPickResult, icon_field_row};
use forge_ui_base::RepoFailure;

const PANE_W: Rems = design_rems(246.0);
const PANE_PAD: Pixels = px(14.0);

pub(super) const SECTION_GAP: Rems = design_rems(10.0);
pub(super) const SECTION_TOP_GAP: Rems = design_rems(16.0);
pub(super) const FIELD_GAP: Pixels = px(12.0);

pub(super) const NOTICE_PAD: Pixels = px(9.0);
pub(super) const NOTICE_RADIUS: Rems = radius(Radius::Sm);
pub(super) const NOTICE_LINE_H: Rems = design_rems(15.0);

const SLIDE_SETTLE: Duration = Duration::from_millis(400);

const RELEASE_PERSIST_CONTEXT: &str = "overlay property panel teardown";
const OVERLAY_LOOK_COPY_SCOPE: &str = "overlay_look";

pub(super) enum PropertyPanelEvent {
    Save(OverlayConfig),
}

pub(super) struct AdoptClipRequested {
    pub(super) key: String,
    pub(super) value: String,
    pub(super) clip: ClipId,
}

pub(super) enum AccentListEdit {
    Add(String),
    Remove(String),
}

pub(super) struct IconPickRequested {
    pub(super) key: String,
}

struct PendingPick {
    key: String,
    value: String,
}

pub(super) struct PanelLaunch {
    pub(super) overlay_id: OverlayId,
    pub(super) specs: Vec<SectionedField>,
    pub(super) defaults: OverlayConfig,
    pub(super) stored: OverlayConfig,
    pub(super) effective: OverlayConfig,
    pub(super) choices: HashMap<String, Vec<ChoiceOption>>,
    pub(super) icon_images: Vec<IconImage>,
    pub(super) custom_accents: Vec<String>,
    pub(super) overridden_files: Vec<String>,
    pub(super) service: OverlayServiceHandle,
    pub(super) samples: Arc<dyn OverlaySampleSource>,
    pub(super) rt_handle: tokio::runtime::Handle,
}

struct ChoicePicker {
    key: String,
    picker: Entity<Picker>,
    _sub: Subscription,
}

pub(super) struct OverlayPropertyPanel {
    pub(super) overlay_id: OverlayId,
    pub(super) defaults: OverlayConfig,
    pub(super) stored: OverlayConfig,
    labels: HashMap<String, String>,
    sections: HashMap<String, ConfigSection>,
    pub(super) fields: Vec<ConfigField>,
    choices: HashMap<String, Vec<ChoiceOption>>,
    icon_images: Vec<IconImage>,
    pub(super) colors: ColorChoices,
    overridden_files: Vec<String>,
    picker: Option<ChoicePicker>,
    media_issues: Vec<MediaIssue>,
    pub(super) motion_notices: MotionNotices,
    pending_pick: Option<PendingPick>,
    pick_refusal: Option<(String, String)>,
    settle_epoch: u64,
    pub(super) service: OverlayServiceHandle,
    pub(super) samples: Arc<dyn OverlaySampleSource>,
    pub(super) rt_handle: tokio::runtime::Handle,
    pub(super) base: BaseState,
    pub(super) latest: LatestState,
    _release: Subscription,
}

impl EventEmitter<PropertyPanelEvent> for OverlayPropertyPanel {}

impl EventEmitter<AdoptClipRequested> for OverlayPropertyPanel {}

impl EventEmitter<IconPickRequested> for OverlayPropertyPanel {}

impl EventEmitter<AccentListEdit> for OverlayPropertyPanel {}

impl EventEmitter<BaseEvent> for OverlayPropertyPanel {}

impl OverlayPropertyPanel {
    pub(super) fn new(launch: PanelLaunch, cx: &mut Context<Self>) -> Self {
        let palette = cx.palette();
        let fold = FoldContext {
            kind_id: OVERLAY_LOOK_COPY_SCOPE,
            config: &launch.effective,
            defaults: &launch.defaults,
            palette: &palette,
            capabilities: FieldCapabilities::inline(ChoiceSupport::Picker(&launch.choices)),
            on_committed: Self::on_field_committed,
        };
        let mut fields: Vec<ConfigField> = Vec::new();
        for spec in &launch.specs {
            fold_config_field(&spec.field, None, &fold, &mut fields, cx);
        }
        settle_background_choice(&mut fields);
        let index = index_fields(&launch.specs);
        let release = cx.on_release(|this, cx| this.persist_on_release(cx));
        let colors = ColorChoices::new(launch.custom_accents, &fields, cx);

        let mut panel = Self {
            overlay_id: launch.overlay_id,
            defaults: launch.defaults,
            stored: launch.stored,
            labels: index.labels,
            sections: index.sections,
            fields,
            choices: launch.choices,
            icon_images: launch.icon_images,
            colors,
            overridden_files: launch.overridden_files,
            picker: None,
            media_issues: Vec::new(),
            motion_notices: MotionNotices::default(),
            pending_pick: None,
            pick_refusal: None,
            settle_epoch: 0,
            service: launch.service,
            samples: launch.samples,
            rt_handle: launch.rt_handle,
            base: BaseState::unset(),
            latest: LatestState::default(),
            _release: release,
        };
        panel.refresh_color_options();
        panel.refresh_media_choices();
        panel.refresh_voice_choices();
        panel
    }

    pub(super) fn set_sound_choices(&mut self, clips: Vec<ChoiceOption>, cx: &mut Context<Self>) {
        self.choices.insert(SOUND_OPTIONS_KEY.to_owned(), clips);
        self.refresh_media_choices();
        cx.notify();
    }

    pub(super) fn set_media_issues(&mut self, issues: Vec<MediaIssue>, cx: &mut Context<Self>) {
        self.media_issues = issues;
        cx.notify();
    }

    pub(super) fn set_icon_images(&mut self, images: Vec<IconImage>, cx: &mut Context<Self>) {
        self.icon_images = images;
        cx.notify();
    }

    pub(super) fn begin_icon_import(&mut self, key: String, cx: &mut Context<Self>) {
        self.pick_refusal = None;
        self.pending_pick = Some(PendingPick {
            key,
            value: String::new(),
        });
        cx.notify();
    }

    pub(super) fn cancel_icon_import(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.awaits_icon(&key) {
            return;
        }
        self.pending_pick = None;
        cx.notify();
    }

    pub(super) fn settle_icon_import(
        &mut self,
        key: String,
        result: IconPickResult,
        cx: &mut Context<Self>,
    ) {
        if !self.awaits_icon(&key) {
            return;
        }
        self.settle_icon_pick(key, result, cx);
    }

    pub(super) fn settle_icon_pick(
        &mut self,
        key: String,
        result: IconPickResult,
        cx: &mut Context<Self>,
    ) {
        self.pending_pick = None;
        self.pick_refusal = None;
        match result {
            IconPickResult::Chosen(value) => self.commit_choice(key, value, cx),
            IconPickResult::Refused(message) => {
                self.pick_refusal = Some((key, message));
                cx.notify();
            }
        }
    }

    fn accent_tint(&self, palette: &ForgePalette) -> Rgba {
        self.selected_color(BORDER_COLOR)
            .map_or(palette.brand, stored_color_tint)
    }

    fn awaits_icon(&self, key: &str) -> bool {
        self.pending_pick
            .as_ref()
            .is_some_and(|pending| pending.key == key)
    }

    fn refresh_media_choices(&mut self) {
        let clips = self
            .choices
            .get(SOUND_OPTIONS_KEY)
            .cloned()
            .unwrap_or_default();
        for field in &mut self.fields {
            if let ConfigField::Choice {
                key,
                options,
                selected,
                ..
            } = field
                && media_slot(key) == Some(MediaSlot::Sound)
            {
                *options = sound_choices(&clips, selected);
            }
        }
    }

    fn refresh_voice_choices(&mut self) {
        let voices = self
            .choices
            .get(ENGINE_VOICE_OPTIONS_KEY)
            .cloned()
            .unwrap_or_default();
        for field in &mut self.fields {
            if let ConfigField::Choice {
                key,
                options,
                selected,
                ..
            } = field
                && key == SPEECH_VOICE
            {
                *options = speech_voice_choices(&voices, selected);
            }
        }
    }

    pub(super) fn overlay_id(&self) -> &OverlayId {
        &self.overlay_id
    }

    pub(super) fn edited_config(&self, cx: &App) -> OverlayConfig {
        let mut buffer = self.defaults.clone();
        buffer.extend(with_split_accent(&self.stored));
        collect_field_values(&self.fields, &mut buffer, cx);
        buffer
    }

    pub(super) fn pending_config(&self, cx: &App) -> OverlayConfig {
        sparse_overrides(&self.defaults, &self.edited_config(cx))
    }

    pub(super) fn emit_save(&mut self, cx: &mut Context<Self>) {
        let sparse = self.pending_config(cx);
        if sparse == self.stored {
            return;
        }
        self.stored = sparse.clone();
        cx.emit(PropertyPanelEvent::Save(sparse));
        self.refresh_latest(cx);
    }

    pub(super) fn take_unsaved_config(&mut self, cx: &App) -> Option<OverlayConfig> {
        let sparse = self.pending_config(cx);
        if sparse == self.stored {
            return None;
        }
        self.stored = sparse.clone();
        Some(sparse)
    }

    fn persist_on_release(&mut self, cx: &mut App) {
        let Some(sparse) = self.take_unsaved_config(cx) else {
            return;
        };
        let service = self.service.clone();
        let samples = Arc::clone(&self.samples);
        let id = self.overlay_id.clone();
        forge_ui_base::detached(&self.rt_handle, RELEASE_PERSIST_CONTEXT, async move {
            let stored = service
                .update_config(&id, &sparse)
                .await
                .map_err(delivery_failure)?;
            if stored {
                service
                    .materialize(&id, samples.as_ref())
                    .await
                    .map_err(delivery_failure)?;
            }
            Ok::<(), RepoFailure>(())
        });
    }

    fn settle(&mut self, epoch: u64, cx: &mut Context<Self>) {
        if epoch != self.settle_epoch {
            return;
        }
        self.emit_save(cx);
    }

    fn schedule_settle(&mut self, cx: &mut Context<Self>) {
        self.settle_epoch = self.settle_epoch.wrapping_add(1);
        let epoch = self.settle_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLIDE_SETTLE).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| this.settle(epoch, cx));
        })
        .detach();
    }

    fn on_field_committed(&mut self, event: &forge_components::InputEvent, cx: &mut Context<Self>) {
        if matches!(
            event,
            forge_components::InputEvent::Submitted(_) | forge_components::InputEvent::Blurred(_)
        ) {
            self.bound_design_inputs(cx);
            self.emit_save(cx);
            cx.notify();
        }
    }

    fn toggle_field(&mut self, key: String, cx: &mut Context<Self>) {
        toggle_bool_field(&mut self.fields, &key);
        self.emit_save(cx);
        cx.notify();
    }

    fn slide_field(&mut self, key: String, next: i64, cx: &mut Context<Self>) {
        let mut moved = false;
        for field in &mut self.fields {
            if let ConfigField::Slide { key: k, value, .. } = field
                && *k == key
                && *value != next
            {
                *value = next;
                moved = true;
            }
        }
        if !moved {
            return;
        }
        self.schedule_settle(cx);
        cx.notify();
    }

    pub(super) fn pick_swatch(&mut self, key: String, choice: String, cx: &mut Context<Self>) {
        for field in &mut self.fields {
            if let ConfigField::Swatch {
                key: k, selected, ..
            } = field
                && *k == key
            {
                selected.clone_from(&choice);
            }
        }
        self.refresh_color_options();
        self.emit_save(cx);
        cx.notify();
    }

    fn request_icon_pick(&mut self, key: String, cx: &mut Context<Self>) {
        self.picker = None;
        self.pick_refusal = None;
        cx.emit(IconPickRequested { key });
        cx.notify();
    }

    fn open_choice(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.as_ref().is_some_and(|open| open.key == key) {
            self.close_choice(cx);
            return;
        }
        let Some((options, selected)) = choice_entries(&self.fields, &key) else {
            return;
        };

        let items: Vec<PickerItem> = options
            .iter()
            .map(|ChoiceOption { value, label }| PickerItem {
                id: SharedString::from(value.clone()),
                label: SharedString::from(label.clone()),
                sublabel: None,
                icon: None,
            })
            .collect();
        let labels = PickerLabels {
            placeholder: tr!("widget_picker_search_placeholder").into(),
            empty: tr!("overlays_panel_choice_empty").into(),
        };
        let current = Some(SharedString::from(selected.to_owned()));
        let picker = cx.new(|cx| Picker::new(labels, items, cx).with_current(current));
        let sub = cx.subscribe(&picker, Self::on_picker_event);
        picker.update(cx, |picker, cx| picker.focus(window, cx));
        self.picker = Some(ChoicePicker {
            key,
            picker,
            _sub: sub,
        });
        cx.notify();
    }

    fn on_picker_event(
        &mut self,
        _picker: Entity<Picker>,
        event: &PickerEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Selected(value) => self.apply_choice(value.to_string(), cx),
            PickerEvent::Cancelled => self.close_choice(cx),
        }
    }

    fn apply_choice(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(key) = self.picker.as_ref().map(|open| open.key.clone()) else {
            return;
        };
        self.picker = None;
        self.pick_refusal = None;

        if let Some(clip) = picked_clip(&key, &value) {
            self.pending_pick = Some(PendingPick {
                key: key.clone(),
                value: value.clone(),
            });
            cx.emit(AdoptClipRequested { key, value, clip });
            cx.notify();
            return;
        }
        self.commit_choice(key, value, cx);
    }

    pub(super) fn settle_clip_pick(
        &mut self,
        key: String,
        value: String,
        outcome: PickOutcome,
        cx: &mut Context<Self>,
    ) {
        let stale = match self.pending_pick.as_ref() {
            Some(pending) => pending.key != key || pending.value != value,
            None => true,
        };
        if stale {
            return;
        }
        self.pending_pick = None;
        match outcome {
            PickOutcome::Accepted => self.commit_choice(key, value, cx),
            PickOutcome::Refused(message) => {
                self.pick_refusal = Some((key, message));
                cx.notify();
            }
        }
    }

    fn commit_choice(&mut self, key: String, value: String, cx: &mut Context<Self>) {
        set_picked_value(&mut self.fields, &key, &value, cx);
        let Self {
            fields, choices, ..
        } = self;
        resolve_dependent_choices(fields, choices, cx);
        self.refresh_media_choices();
        self.refresh_voice_choices();
        self.emit_save(cx);
        cx.notify();
    }

    fn close_choice(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        cx.notify();
    }

    pub(super) fn label_of(&self, key: &str) -> String {
        if let Some(label) = base_label(key).or_else(|| motion_label(key)) {
            return label;
        }
        self.labels
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }

    fn section_of(&self, key: &str) -> ConfigSection {
        self.sections
            .get(key)
            .copied()
            .unwrap_or(ConfigSection::Content)
    }

    fn notes_for(&self, key: &str) -> Vec<String> {
        let adopting = self
            .pending_pick
            .as_ref()
            .is_some_and(|pending| pending.key == key);
        let refusal = self
            .pick_refusal
            .as_ref()
            .filter(|(refused_key, _)| refused_key == key)
            .map(|(_, reason)| reason.as_str());
        let mut notes = field_notes(&self.media_issues, key, adopting, refusal);
        notes.extend(self.motion_notices.notes_for(key));
        notes
    }

    pub(super) fn handlers(&self) -> ConfigFieldHandlers<Self> {
        ConfigFieldHandlers {
            toggle: Self::toggle_field,
            slide: Self::slide_field,
            pick: Self::pick_swatch,
            choice: Some(ChoiceDropdown {
                open: Self::open_choice,
                close: Self::close_choice,
                active: self
                    .picker
                    .as_ref()
                    .map(|open| (open.key.clone(), open.picker.clone())),
            }),
        }
    }

    fn icon_control(
        &self,
        field: &ConfigField,
        palette: &ForgePalette,
        view: &Entity<Self>,
        density: Density,
        cx: &App,
    ) -> Option<AnyElement> {
        let ConfigField::Choice { key, selected, .. } = field else {
            return None;
        };
        if !matches!(media_slot(key), Some(MediaSlot::Icon | MediaSlot::Image)) {
            return None;
        }
        let open_key = key.clone();
        let view = view.clone();
        let hover_border = palette.brand;
        Some(
            icon_field_row(
                key,
                selected,
                &self.icon_images,
                self.accent_tint(palette),
                palette,
                density,
                cx,
            )
            .id(SharedString::from(format!("overlays-panel-{key}")))
            .cursor_pointer()
            .hover(move |style| style.border_color(hover_border))
            .key_activated(palette.text_primary)
            .on_click(
                move |_: &gpui::ClickEvent, _window: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.request_icon_pick(open_key.clone(), cx));
                },
            )
            .into_any_element(),
        )
    }

    fn render_section(
        &self,
        section: ConfigSection,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let density = cx.density();
        let members: Vec<&ConfigField> = self
            .fields
            .iter()
            .filter(|field| self.section_of(field.key()) == section)
            .collect();
        let extras = match section {
            ConfigSection::Content => self.render_latest_extras(palette, cx),
            ConfigSection::Timing => self.render_display_extras(palette, cx),
            _ => Vec::new(),
        };
        if members.is_empty() && extras.is_empty() {
            return None;
        }

        let mut column =
            div()
                .flex()
                .flex_col()
                .pt(SECTION_TOP_GAP)
                .child(div().pb(SECTION_GAP).child(section_label(
                    self.base.heading_of(section).to_uppercase(),
                    palette,
                    cx,
                )));

        let view = cx.entity();
        let handlers = self.handlers();
        for field in members {
            let control = self
                .icon_control(field, palette, &view, density, cx)
                .or_else(|| self.color_control(field, palette, &view, &handlers, density))
                .unwrap_or_else(|| {
                    render_config_control(
                        field,
                        palette,
                        "overlays-panel",
                        &view,
                        &handlers,
                        density,
                        cx,
                    )
                });
            let mut notes = self.notes_for(field.key());
            if self.colors.rejected(field.key()) {
                notes.push(tr!("overlays_accent_malformed"));
            }
            let body = match notes_block(notes, palette, density, cx) {
                Some(notes) => div()
                    .flex()
                    .flex_col()
                    .child(control)
                    .child(notes)
                    .into_any_element(),
                None => control,
            };
            let hint = base_hint(field.key())
                .or_else(|| motion_hint(field.key()))
                .or_else(|| self.base.default_text_hint(field.key()));
            let body = match hint {
                Some(hint) => hinted(body, hint, palette, density, cx),
                None => body,
            };
            column = column.child(
                div().pb(scaled(FIELD_GAP, density)).child(
                    field_label(palette, self.label_of(field.key()).to_uppercase(), body)
                        .tone(palette.text_faint),
                ),
            );
        }
        Some(column.children(extras).into_any_element())
    }
}

pub(super) fn override_notice(
    files: &[String],
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    if files.is_empty() {
        return None;
    }
    let named = files.join(", ");
    Some(
        div()
            .p(scaled(NOTICE_PAD, density))
            .mb(SECTION_TOP_GAP)
            .rounded(NOTICE_RADIUS)
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.base)
            .font_family(cx.body_family())
            .text_size(FONT_XXS)
            .line_height(NOTICE_LINE_H)
            .text_color(palette.text_muted)
            .child(tr!(
                "overlays_panel_override_notice",
                files = named.as_str()
            ))
            .into_any_element(),
    )
}

struct FieldIndex {
    labels: HashMap<String, String>,
    sections: HashMap<String, ConfigSection>,
}

fn index_fields(specs: &[SectionedField]) -> FieldIndex {
    let mut index = FieldIndex {
        labels: HashMap::new(),
        sections: HashMap::new(),
    };
    for spec in specs {
        index_field(&spec.field, spec.section, &mut index);
    }
    index
}

fn index_field(spec: &FormField, section: ConfigSection, out: &mut FieldIndex) {
    match spec {
        FormField::Text { key, label, .. }
        | FormField::TextArea { key, label, .. }
        | FormField::Code { key, label, .. }
        | FormField::Integer { key, label, .. }
        | FormField::OneBasedInteger { key, label, .. }
        | FormField::Slider { key, label, .. }
        | FormField::Toggle { key, label }
        | FormField::FilePicker { key, label }
        | FormField::DateTime { key, label }
        | FormField::Select { key, label, .. }
        | FormField::UnitAmount { key, label, .. }
        | FormField::Duration { key, label, .. }
        | FormField::DynamicSelect { key, label, .. }
        | FormField::DependentSelect { key, label, .. }
        | FormField::Swatch { key, label, .. }
        | FormField::SubChain { key, label }
        | FormField::CaseList { key, label } => {
            out.labels.insert((*key).to_owned(), (*label).to_owned());
            out.sections.insert((*key).to_owned(), section);
        }
        FormField::Optional { key, label, inner } => {
            out.labels.insert((*key).to_owned(), (*label).to_owned());
            out.sections.insert((*key).to_owned(), section);
            index_field(inner, section, out);
        }
    }
}

impl Render for OverlayPropertyPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();

        let mut body = div()
            .id("overlays-panel-scroll")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_revealing_focus()
            .p(scaled(PANE_PAD, density))
            .flex()
            .flex_col();

        body = body
            .children(override_notice(
                &self.overridden_files,
                &palette,
                density,
                cx,
            ))
            .child(self.render_look_section(&palette, cx));

        for section in FIELD_SECTIONS {
            body = body.children(match section {
                ConfigSection::Placement => self.render_placement_section(&palette, cx),
                _ => self.render_section(section, &palette, cx),
            });
        }
        body = body.child(self.render_receiver_section(&palette, cx));

        div()
            .flex_none()
            .w(PANE_W)
            .min_w(PANE_W)
            .max_w(PANE_W)
            .h_full()
            .flex()
            .flex_col()
            .bg(palette.shell)
            .border_l(BORDER_THIN)
            .border_color(palette.border_regular)
            .child(body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use forge_bus::EventBus;
    use forge_components::{Density, ThemeId};
    use forge_overlay::config::{
        ACCENT, ACCENT_MAUVE_HEX, ACCENT_OPTIONS, ACCENT_SKY_HEX, HEADLINE, ICON, ICON_OPTIONS_KEY,
        POSITION, SOUND, TEXT_COLOR, with_split_accent,
    };
    use forge_overlay::config::{
        DESIGN_HEIGHT, DESIGN_SIZE_MAX_PX, DESIGN_SIZE_MIN_PX, DESIGN_WIDTH, MARGIN_BOTTOM,
        MARGIN_LEFT, MARGIN_MAX_PERCENT, MARGIN_RIGHT, MARGIN_TOP,
    };
    use forge_overlay::kinds::frame::FrameOverlayKind;
    use forge_overlay::kinds::goal::GoalOverlayKind;
    use forge_overlay::{OverlayKindDescriptor, OverlayKindRegistry, image_reference};
    use forge_registry::FormField;
    use forge_storage::OverlayRepo;
    use forge_storage::{OverlayDefinition, StorageError};
    use forge_types::OverlayCredential;
    use forge_types::Variant;
    use time::OffsetDateTime;

    use super::super::base_sections::BaseLaunch;
    use super::super::look_change::look_summary;
    use super::*;
    use crate::test_support::{NullEventLogRepo, click_selector, pump, runtime, test_backend};
    use forge_components::Presentation;

    const OVERLAY: &str = "alert-one";
    const KIND: &str = forge_overlay::kinds::alert::KIND_ID;
    const TOKEN: &str = "token";
    const DEFAULT_HEADLINE: &str = "hello";
    const EDITED_HEADLINE: &str = "goodbye";
    const ELEMENT_WIDTH: &str = "element_width";

    pub(crate) struct RecordingOverlays {
        definition: Mutex<OverlayDefinition>,
        saved: Mutex<Vec<OverlayConfig>>,
    }

    impl RecordingOverlays {
        fn new() -> Arc<Self> {
            let now = OffsetDateTime::UNIX_EPOCH;
            Arc::new(Self {
                definition: Mutex::new(OverlayDefinition {
                    id: OverlayId::new(OVERLAY),
                    display_name: OVERLAY.to_owned(),
                    kind_id: KIND.to_owned(),
                    enabled: true,
                    position: 0,
                    config: OverlayConfig::new(),
                    config_schema_version: 1,
                    generator_version: 1,
                    source_overrides: Vec::new(),
                    credential: OverlayCredential::new(TOKEN),
                    created_at: now,
                    updated_at: now,
                }),
                saved: Mutex::new(Vec::new()),
            })
        }

        fn saved(&self) -> Vec<OverlayConfig> {
            self.saved.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl OverlayRepo for RecordingOverlays {
        async fn list(&self) -> Result<Vec<OverlayDefinition>, StorageError> {
            Ok(vec![self.definition.lock().unwrap().clone()])
        }

        async fn get(&self, _: &OverlayId) -> Result<Option<OverlayDefinition>, StorageError> {
            Ok(Some(self.definition.lock().unwrap().clone()))
        }

        async fn get_by_credential(
            &self,
            _: &OverlayCredential,
        ) -> Result<Option<OverlayDefinition>, StorageError> {
            Ok(None)
        }

        async fn create(
            &self,
            _: &str,
            _: &str,
            _: u32,
        ) -> Result<OverlayDefinition, StorageError> {
            unreachable!("the property panel never creates an overlay")
        }

        async fn reissue_all_credentials(&self) -> Result<Vec<OverlayId>, StorageError> {
            unreachable!("the property panel never reissues overlay credentials")
        }

        async fn save(&self, definition: &OverlayDefinition) -> Result<(), StorageError> {
            self.saved.lock().unwrap().push(definition.config.clone());
            Ok(())
        }
        async fn set_enabled(&self, _: &OverlayId, _: bool) -> Result<bool, StorageError> {
            unreachable!("the property panel never toggles an overlay")
        }

        async fn delete(&self, _: &OverlayId) -> Result<bool, StorageError> {
            unreachable!("the property panel never deletes an overlay")
        }

        async fn get_retained_content(
            &self,
            _: &OverlayId,
        ) -> Result<Option<OverlayConfig>, StorageError> {
            Ok(None)
        }

        async fn set_retained_content(
            &self,
            _: &OverlayId,
            _: &OverlayConfig,
        ) -> Result<(), StorageError> {
            unreachable!("the property panel never writes overlay content")
        }
    }

    struct Saves {
        seen: Vec<OverlayConfig>,
        _sub: Subscription,
    }

    fn config(entries: &[(&str, Variant)]) -> OverlayConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    const REPO_SAVE_HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(30);

    pub(crate) fn defaults() -> OverlayConfig {
        config(&[
            (HEADLINE, Variant::String(DEFAULT_HEADLINE.into())),
            (TEXT_COLOR, Variant::String("mauve".into())),
            (BORDER_COLOR, Variant::String("mauve".into())),
        ])
    }

    pub(crate) fn specs() -> Vec<SectionedField> {
        vec![
            SectionedField {
                section: ConfigSection::Content,
                delivered: true,
                field: FormField::Text {
                    key: HEADLINE,
                    label: "Headline",
                    placeholder: "",
                },
            },
            SectionedField {
                section: ConfigSection::Card,
                delivered: false,
                field: FormField::Integer {
                    key: ELEMENT_WIDTH,
                    label: "Width",
                    min: 40,
                    max: 1920,
                },
            },
            SectionedField {
                section: ConfigSection::Text,
                delivered: false,
                field: FormField::Swatch {
                    key: TEXT_COLOR,
                    label: "Text color",
                    options: ACCENT_OPTIONS,
                },
            },
            SectionedField {
                section: ConfigSection::Card,
                delivered: false,
                field: FormField::Swatch {
                    key: BORDER_COLOR,
                    label: "Border color",
                    options: ACCENT_OPTIONS,
                },
            },
        ]
    }

    pub(crate) fn launch(
        cx: &mut gpui::TestAppContext,
        stored: OverlayConfig,
        specs: Vec<SectionedField>,
        defaults: OverlayConfig,
        choices: HashMap<String, Vec<ChoiceOption>>,
    ) -> (PanelLaunch, Arc<RecordingOverlays>, tokio::runtime::Runtime) {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let rt = runtime();
        let repo = RecordingOverlays::new();
        let (backend, _writes) = test_backend();
        let mut kinds = OverlayKindRegistry::new();
        forge_overlay::register_builtin_kinds(&mut kinds).expect("builtin kinds register");
        let service = OverlayServiceHandle::new(forge_overlay_delivery::OverlayServiceParts {
            default_root: std::path::PathBuf::new(),
            date_names: forge_bus::DateNamesHandle::default(),
            tasks: forge_net::TaskOwner::new(),
            repo: Arc::clone(&repo) as Arc<dyn OverlayRepo>,
            settings: backend.settings_repo(),
            kinds: Arc::new(kinds),
            bus: EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ),
            frames: Arc::new(crate::test_support::NoOverlayPages),
            media: None,
            speaker: None,
            latest: None,
        });
        let mut effective = defaults.clone();
        effective.extend(with_split_accent(&stored));
        let launch = PanelLaunch {
            overlay_id: OverlayId::new(OVERLAY),
            specs,
            defaults,
            stored,
            effective,
            choices,
            icon_images: Vec::new(),
            custom_accents: Vec::new(),
            overridden_files: Vec::new(),
            service,
            samples: Arc::new(crate::test_support::NeutralOverlaySamples),
            rt_handle: rt.handle().clone(),
        };
        (launch, repo, rt)
    }

    struct Fixture {
        panel: Option<Entity<OverlayPropertyPanel>>,
        saves: Entity<Saves>,
        repo: Arc<RecordingOverlays>,
        rt: tokio::runtime::Runtime,
    }

    impl Fixture {
        fn new(cx: &mut gpui::TestAppContext, stored: OverlayConfig) -> Self {
            Self::build(cx, stored, specs(), HashMap::new())
        }

        fn with_sound_library(
            cx: &mut gpui::TestAppContext,
            stored: OverlayConfig,
            clips: Vec<ChoiceOption>,
        ) -> Self {
            let mut sound_specs = specs();
            sound_specs.push(SectionedField {
                section: ConfigSection::Audio,
                delivered: false,
                field: FormField::DynamicSelect {
                    key: SOUND,
                    label: "Sound",
                    options_key: SOUND_OPTIONS_KEY,
                },
            });
            Self::build(
                cx,
                stored,
                sound_specs,
                HashMap::from([(SOUND_OPTIONS_KEY.to_owned(), clips)]),
            )
        }

        fn build(
            cx: &mut gpui::TestAppContext,
            stored: OverlayConfig,
            specs: Vec<SectionedField>,
            choices: HashMap<String, Vec<ChoiceOption>>,
        ) -> Self {
            Self::build_over(cx, stored, specs, defaults(), choices)
        }

        fn build_over(
            cx: &mut gpui::TestAppContext,
            stored: OverlayConfig,
            specs: Vec<SectionedField>,
            defaults: OverlayConfig,
            choices: HashMap<String, Vec<ChoiceOption>>,
        ) -> Self {
            let (launch, repo, rt) = launch(cx, stored, specs, defaults, choices);
            let panel = cx.update(|cx| cx.new(|cx| OverlayPropertyPanel::new(launch, cx)));
            let saves = cx.update(|cx| {
                cx.new(|cx| Saves {
                    seen: Vec::new(),
                    _sub: cx.subscribe(&panel, |this: &mut Saves, _panel, event, _cx| {
                        let PropertyPanelEvent::Save(config) = event;
                        this.seen.push(config.clone());
                    }),
                })
            });
            Self {
                panel: Some(panel),
                saves,
                repo,
                rt,
            }
        }

        fn panel(&self) -> &Entity<OverlayPropertyPanel> {
            self.panel.as_ref().unwrap()
        }

        fn type_into(&self, cx: &mut gpui::TestAppContext, key: &str, text: &str) {
            self.panel().update(cx, |panel, cx| {
                for field in &panel.fields {
                    if let ConfigField::Input {
                        key: field_key,
                        input,
                        ..
                    } = field
                        && field_key == key
                    {
                        input.update(cx, |input, cx| input.set_content(text.to_owned(), cx));
                    }
                }
            });
        }

        fn commit(&self, cx: &mut gpui::TestAppContext) {
            self.panel().update(cx, |panel, cx| panel.emit_save(cx));
            cx.run_until_parked();
        }

        fn saves(&self, cx: &mut gpui::TestAppContext) -> Vec<OverlayConfig> {
            cx.update(|cx| self.saves.read(cx).seen.clone())
        }

        fn first_repo_save(&self) -> OverlayConfig {
            let deadline = std::time::Instant::now() + REPO_SAVE_HANG_GUARD;
            loop {
                if let Some(first) = self.repo.saved().into_iter().next() {
                    return first;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the torn-down panel never reached the repo"
                );
                pump(&self.rt);
            }
        }

        fn release(&mut self, cx: &mut gpui::TestAppContext) {
            self.panel = None;
            cx.update(|_cx| {});
            cx.run_until_parked();
            pump(&self.rt);
        }
    }

    const CLIP_A: &str = "clip:01J9P4S2M7Q8V3X5Y6Z7A8B9C0";
    const CLIP_B: &str = "clip:01J9P4S2M7Q8V3X5Y6Z7A8B9C1";

    impl Fixture {
        fn sound_options(&self, cx: &mut gpui::TestAppContext) -> Vec<String> {
            self.panel().read_with(cx, |panel, _| {
                panel
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::Choice { key, options, .. } if key == SOUND => {
                            Some(options.iter().map(|option| option.value.clone()).collect())
                        }
                        _ => None,
                    })
                    .expect("the sound field is a choice over the library")
            })
        }

        fn sound_selection(&self, cx: &mut gpui::TestAppContext) -> String {
            self.panel().read_with(cx, |panel, _| {
                panel
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::Choice { key, selected, .. } if key == SOUND => {
                            Some(selected.clone())
                        }
                        _ => None,
                    })
                    .expect("the sound field is a choice over the library")
            })
        }

        fn expect_pick(&self, cx: &mut gpui::TestAppContext, value: &str) {
            self.panel().update(cx, |panel, _| {
                panel.pending_pick = Some(PendingPick {
                    key: SOUND.to_owned(),
                    value: value.to_owned(),
                });
            });
        }

        fn settle(&self, cx: &mut gpui::TestAppContext, value: &str, outcome: PickOutcome) {
            self.panel().update(cx, |panel, cx| {
                panel.settle_clip_pick(SOUND.to_owned(), value.to_owned(), outcome, cx);
            });
            cx.run_until_parked();
        }

        fn sound_notes(&self, cx: &mut gpui::TestAppContext) -> Vec<String> {
            self.panel()
                .read_with(cx, |panel, _| panel.notes_for(SOUND))
        }
    }

    const GLYPH: &str = "heart";
    const OTHER_GLYPH: &str = "gift";
    const IMAGE_BLOB: &str =
        "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8";
    const IMPORT_REFUSAL: &str = "the file is not an image";

    impl Fixture {
        fn with_icon_field(cx: &mut gpui::TestAppContext, stored: OverlayConfig) -> Self {
            let mut icon_specs = specs();
            icon_specs.push(SectionedField {
                section: ConfigSection::Content,
                delivered: false,
                field: FormField::DynamicSelect {
                    key: ICON,
                    label: "Icon",
                    options_key: ICON_OPTIONS_KEY,
                },
            });
            Self::build(cx, stored, icon_specs, HashMap::new())
        }

        fn icon_selection(&self, cx: &mut gpui::TestAppContext) -> String {
            self.panel().read_with(cx, |panel, _| {
                panel
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::Choice { key, selected, .. } if key == ICON => {
                            Some(selected.clone())
                        }
                        _ => None,
                    })
                    .expect("the icon field is a choice over the curated roster")
            })
        }

        fn icon_notes(&self, cx: &mut gpui::TestAppContext) -> Vec<String> {
            self.panel().read_with(cx, |panel, _| panel.notes_for(ICON))
        }

        fn saved_icons(&self, cx: &mut gpui::TestAppContext) -> Vec<Option<String>> {
            self.saves(cx)
                .iter()
                .map(|config| {
                    config
                        .get(ICON)
                        .and_then(Variant::as_str)
                        .map(str::to_owned)
                })
                .collect()
        }

        fn begin_import(&self, cx: &mut gpui::TestAppContext) {
            self.panel()
                .update(cx, |panel, cx| panel.begin_icon_import(ICON.to_owned(), cx));
        }

        fn pick_icon(&self, cx: &mut gpui::TestAppContext, value: &str) {
            self.panel().update(cx, |panel, cx| {
                panel.settle_icon_pick(
                    ICON.to_owned(),
                    IconPickResult::Chosen(value.to_owned()),
                    cx,
                );
            });
            cx.run_until_parked();
        }

        fn settle_import(&self, cx: &mut gpui::TestAppContext, result: IconPickResult) {
            self.panel().update(cx, |panel, cx| {
                panel.settle_icon_import(ICON.to_owned(), result, cx);
            });
            cx.run_until_parked();
        }

        fn cancel_import(&self, cx: &mut gpui::TestAppContext) {
            self.panel().update(cx, |panel, cx| {
                panel.cancel_icon_import(ICON.to_owned(), cx)
            });
            cx.run_until_parked();
        }

        fn icon_tint(&self, cx: &mut gpui::TestAppContext) -> Rgba {
            self.panel()
                .read_with(cx, |panel, cx| panel.accent_tint(&cx.palette()))
        }
    }

    const PANEL_H: f32 = 1200.0;
    const LOOK_TRIGGER: &str = "overlays-panel-look";
    const GOAL_LOOK_ROW: &str = "forge-picker-row-0";
    const HELD_WIDTH: i64 = 1500;

    fn source_specs() -> Vec<SectionedField> {
        FrameOverlayKind
            .config_fields()
            .into_iter()
            .filter(|sectioned| sectioned.section == ConfigSection::Placement)
            .collect()
    }

    fn int_at(config: &OverlayConfig, key: &str) -> Option<i64> {
        config.get(key).and_then(Variant::as_int)
    }

    impl Fixture {
        fn with_source_box(cx: &mut gpui::TestAppContext, stored: OverlayConfig) -> Self {
            Self::build_over(
                cx,
                stored,
                source_specs(),
                FrameOverlayKind.default_config(),
                HashMap::new(),
            )
        }

        fn input_text(&self, cx: &mut gpui::TestAppContext, key: &str) -> String {
            self.panel().update(cx, |panel, cx| {
                panel
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::Input {
                            key: field_key,
                            input,
                            ..
                        } if field_key == key => Some(input.read(cx).content().to_owned()),
                        _ => None,
                    })
                    .expect("the design size is a typed field")
            })
        }

        fn submit(&self, cx: &mut gpui::TestAppContext, key: &str) {
            let input = self.panel().read_with(cx, |panel, _| {
                panel
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::Input {
                            key: field_key,
                            input,
                            ..
                        } if field_key == key => Some(input.clone()),
                        _ => None,
                    })
                    .expect("the design size is a typed field")
            });
            input.update(cx, |input, cx| {
                let typed = SharedString::from(input.content().to_owned());
                cx.emit(forge_components::InputEvent::Submitted(typed));
            });
            cx.run_until_parked();
        }
    }

    struct Heard {
        saves: Vec<OverlayConfig>,
        looks: Vec<(String, OverlayConfig)>,
        _subs: [Subscription; 2],
    }

    struct Shown<'a> {
        heard: Entity<Heard>,
        vcx: &'a mut gpui::VisualTestContext,
        _rt: tokio::runtime::Runtime,
    }

    fn show(cx: &mut gpui::TestAppContext, stored: OverlayConfig) -> Shown<'_> {
        show_specs(cx, stored, source_specs())
    }

    fn show_specs(
        cx: &mut gpui::TestAppContext,
        stored: OverlayConfig,
        specs: Vec<SectionedField>,
    ) -> Shown<'_> {
        cx.update(forge_components::bind_picker_keys);
        let (launch, _repo, rt) = launch(
            cx,
            stored,
            specs,
            FrameOverlayKind.default_config(),
            HashMap::new(),
        );
        let (panel, vcx) = cx.add_window_view(|_window, cx| OverlayPropertyPanel::new(launch, cx));
        vcx.simulate_resize(gpui::size(forge_components::design_px(PANE_W), px(PANEL_H)));
        let heard = vcx.update(|_window, cx| {
            panel.update(cx, |panel, cx| {
                panel.adopt_base(
                    BaseLaunch {
                        look: look_summary(&FrameOverlayKind),
                        looks: vec![
                            look_summary(&GoalOverlayKind),
                            look_summary(&FrameOverlayKind),
                        ],
                        receiver: false,
                    },
                    cx,
                );
            });
            cx.new(|cx| Heard {
                saves: Vec::new(),
                looks: Vec::new(),
                _subs: [
                    cx.subscribe(&panel, |this: &mut Heard, _panel, event, _cx| {
                        let PropertyPanelEvent::Save(config) = event;
                        this.saves.push(config.clone());
                    }),
                    cx.subscribe(&panel, |this: &mut Heard, _panel, event, _cx| {
                        if let BaseEvent::ChangeLook { kind_id, config } = event {
                            this.looks.push((kind_id.clone(), config.clone()));
                        }
                    }),
                ],
            })
        });
        vcx.run_until_parked();
        Shown {
            heard,
            vcx,
            _rt: rt,
        }
    }

    impl Shown<'_> {
        fn open_look_picker(&mut self) {
            click_selector(self.vcx, LOOK_TRIGGER);
            assert!(
                self.vcx.update(|window, cx| window.focused(cx).is_some()),
                "the look field opens the picker"
            );
        }

        fn looks(&mut self) -> Vec<(String, OverlayConfig)> {
            let heard = self.heard.clone();
            self.vcx.update(|_window, cx| heard.read(cx).looks.clone())
        }
    }

    const PROBE_OPTIONS: &[&str] = &["one", "two"];
    const TALL_PANEL_H: f32 = 4000.0;
    const PROBES_IN_PANEL_ORDER: [(ConfigSection, &str, &str); 8] = [
        (
            ConfigSection::Content,
            "probe_content",
            "overlays-panel-probe_content",
        ),
        (
            ConfigSection::Text,
            "probe_text",
            "overlays-panel-probe_text",
        ),
        (
            ConfigSection::Card,
            "probe_card",
            "overlays-panel-probe_card",
        ),
        (
            ConfigSection::Placement,
            POSITION,
            "overlays-panel-position",
        ),
        (
            ConfigSection::Motion,
            "probe_motion",
            "overlays-panel-probe_motion",
        ),
        (
            ConfigSection::Chat,
            "probe_chat",
            "overlays-panel-probe_chat",
        ),
        (
            ConfigSection::Audio,
            "probe_audio",
            "overlays-panel-probe_audio",
        ),
        (
            ConfigSection::Timing,
            "probe_timing",
            "overlays-panel-probe_timing",
        ),
    ];

    fn probe(section: ConfigSection, key: &'static str) -> SectionedField {
        SectionedField {
            section,
            delivered: false,
            field: FormField::Select {
                key,
                label: key,
                options: PROBE_OPTIONS,
            },
        }
    }

    mod panel_save {
        use super::*;

        #[gpui::test]
        fn unchanged_commit_saves_nothing(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::new(cx, OverlayConfig::new());

            fixture.commit(cx);
            fixture.commit(cx);

            assert!(fixture.saves(cx).is_empty());
        }

        #[gpui::test]
        fn repeated_commit_saves_edit_once(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::new(cx, OverlayConfig::new());
            fixture.type_into(cx, HEADLINE, EDITED_HEADLINE);

            fixture.commit(cx);
            fixture.commit(cx);

            assert_eq!(
                fixture.saves(cx),
                vec![config(&[(
                    HEADLINE,
                    Variant::String(EDITED_HEADLINE.into())
                )])]
            );
        }

        #[gpui::test]
        fn cleared_width_drops_key(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::new(cx, config(&[(ELEMENT_WIDTH, Variant::Int(600))]));
            fixture.type_into(cx, ELEMENT_WIDTH, "");

            fixture.commit(cx);

            assert_eq!(fixture.saves(cx), vec![OverlayConfig::new()]);
        }

        #[gpui::test]
        fn default_border_pick_over_legacy_accent_sticks(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::new(cx, config(&[(ACCENT, Variant::String("red".into()))]));

            fixture.panel().update(cx, |panel, cx| {
                panel.pick_swatch(BORDER_COLOR.to_owned(), "mauve".to_owned(), cx);
            });
            cx.run_until_parked();

            let saved = fixture.saves(cx).pop().expect("the pick was saved");
            let mut effective = defaults();
            effective.extend(with_split_accent(&saved));
            assert_eq!(
                effective.get(BORDER_COLOR),
                Some(&Variant::String("mauve".into())),
                "saved {saved:?}"
            );
        }
    }

    mod panel_teardown {
        use super::*;

        #[gpui::test]
        fn writes_uncommitted_edit_through_repo(cx: &mut gpui::TestAppContext) {
            let mut fixture = Fixture::new(cx, OverlayConfig::new());
            fixture.type_into(cx, HEADLINE, EDITED_HEADLINE);

            fixture.release(cx);

            assert_eq!(
                fixture.first_repo_save(),
                config(&[(HEADLINE, Variant::String(EDITED_HEADLINE.into()))])
            );
        }

        #[gpui::test]
        fn skips_write_after_commit(cx: &mut gpui::TestAppContext) {
            let mut fixture = Fixture::new(cx, OverlayConfig::new());
            fixture.type_into(cx, HEADLINE, EDITED_HEADLINE);
            fixture.commit(cx);

            fixture.release(cx);

            assert!(fixture.repo.saved().is_empty());
        }

        #[gpui::test]
        fn skips_write_for_untouched_form(cx: &mut gpui::TestAppContext) {
            let mut fixture = Fixture::new(cx, config(&[(ELEMENT_WIDTH, Variant::Int(600))]));

            fixture.release(cx);

            assert!(fixture.repo.saved().is_empty());
        }

        #[gpui::test]
        fn skips_write_after_hand_over(cx: &mut gpui::TestAppContext) {
            let mut fixture = Fixture::new(cx, OverlayConfig::new());
            fixture.type_into(cx, HEADLINE, EDITED_HEADLINE);
            fixture
                .panel()
                .update(cx, |panel, cx| panel.take_unsaved_config(cx));

            fixture.release(cx);

            assert!(fixture.repo.saved().is_empty());
        }
    }

    mod take_unsaved_config {
        use super::*;

        #[rstest::rstest]
        #[case::untouched_never(None, [None, None])]
        #[case::edited_once(
            Some(EDITED_HEADLINE),
            [Some(config(&[(HEADLINE, Variant::String(EDITED_HEADLINE.into()))])), None]
        )]
        fn hands_over_edit_once(
            #[case] typed: Option<&str>,
            #[case] expected: [Option<OverlayConfig>; 2],
        ) {
            let mut cx = gpui::TestAppContext::single();
            let fixture = Fixture::new(&mut cx, OverlayConfig::new());
            if let Some(text) = typed {
                fixture.type_into(&mut cx, HEADLINE, text);
            }

            let taken = [(); 2].map(|()| {
                fixture
                    .panel()
                    .update(&mut cx, |panel, cx| panel.take_unsaved_config(cx))
            });

            assert_eq!(taken, expected);
        }
    }

    mod sound_field {
        use super::*;

        #[gpui::test]
        fn offers_launch_library_after_silence(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_sound_library(
                cx,
                OverlayConfig::new(),
                vec![ChoiceOption::new(CLIP_A, "Fanfare")],
            );

            assert_eq!(
                fixture.sound_options(cx),
                vec![String::new(), CLIP_A.to_owned()]
            );
        }

        #[gpui::test]
        fn late_library_reaches_field(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_sound_library(cx, OverlayConfig::new(), Vec::new());

            fixture.panel().update(cx, |panel, cx| {
                panel.set_sound_choices(vec![ChoiceOption::new(CLIP_B, "Airhorn")], cx);
            });

            assert_eq!(
                fixture.sound_options(cx),
                vec![String::new(), CLIP_B.to_owned()]
            );
        }

        fn stale_answer(cx: &mut gpui::TestAppContext) -> Fixture {
            let fixture = Fixture::with_sound_library(
                cx,
                OverlayConfig::new(),
                vec![
                    ChoiceOption::new(CLIP_A, "Fanfare"),
                    ChoiceOption::new(CLIP_B, "Airhorn"),
                ],
            );
            fixture.expect_pick(cx, CLIP_B);
            fixture.settle(cx, CLIP_A, PickOutcome::Accepted);
            fixture
        }

        #[gpui::test]
        fn stale_adoption_answer_keeps_selection(cx: &mut gpui::TestAppContext) {
            let fixture = stale_answer(cx);

            assert_eq!(fixture.sound_selection(cx), "");
        }

        #[gpui::test]
        fn stale_adoption_answer_saves_nothing(cx: &mut gpui::TestAppContext) {
            let fixture = stale_answer(cx);

            assert!(fixture.saves(cx).is_empty());
        }

        #[gpui::test]
        fn answer_without_pending_pick_ignored(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_sound_library(
                cx,
                OverlayConfig::new(),
                vec![ChoiceOption::new(CLIP_A, "Fanfare")],
            );

            fixture.settle(cx, CLIP_A, PickOutcome::Accepted);

            assert_eq!(
                (fixture.sound_selection(cx), fixture.saves(cx).is_empty()),
                (String::new(), true)
            );
        }

        fn accepted(cx: &mut gpui::TestAppContext) -> Fixture {
            let fixture = Fixture::with_sound_library(
                cx,
                OverlayConfig::new(),
                vec![ChoiceOption::new(CLIP_A, "Fanfare")],
            );
            fixture.expect_pick(cx, CLIP_A);
            fixture.settle(cx, CLIP_A, PickOutcome::Accepted);
            fixture
        }

        #[gpui::test]
        fn accepted_clip_selected(cx: &mut gpui::TestAppContext) {
            let fixture = accepted(cx);

            assert_eq!(fixture.sound_selection(cx), CLIP_A);
        }

        #[gpui::test]
        fn accepted_clip_saved(cx: &mut gpui::TestAppContext) {
            let fixture = accepted(cx);

            assert_eq!(
                fixture
                    .saves(cx)
                    .last()
                    .and_then(|config| config.get(SOUND).cloned()),
                Some(Variant::String(CLIP_A.to_owned()))
            );
        }

        fn refused(cx: &mut gpui::TestAppContext) -> Fixture {
            let fixture = Fixture::with_sound_library(
                cx,
                OverlayConfig::new(),
                vec![ChoiceOption::new(CLIP_A, "Fanfare")],
            );
            fixture.expect_pick(cx, CLIP_A);
            fixture.settle(
                cx,
                CLIP_A,
                PickOutcome::Refused("the file is not audio".to_owned()),
            );
            fixture
        }

        #[gpui::test]
        fn refused_clip_notes_reason(cx: &mut gpui::TestAppContext) {
            let fixture = refused(cx);

            assert_eq!(fixture.sound_notes(cx), vec!["the file is not audio"]);
        }

        #[gpui::test]
        fn refused_clip_leaves_field_unsaved(cx: &mut gpui::TestAppContext) {
            let fixture = refused(cx);

            assert_eq!(
                (fixture.sound_selection(cx), fixture.saves(cx).is_empty()),
                (String::new(), true)
            );
        }

        fn with_sound_issue(cx: &mut gpui::TestAppContext) -> Fixture {
            let fixture = Fixture::with_sound_library(cx, OverlayConfig::new(), Vec::new());
            fixture.panel().update(cx, |panel, cx| {
                panel.set_media_issues(
                    vec![MediaIssue::ClipOutsideLibrary {
                        key: SOUND.to_owned(),
                        clip: "01J9P4S2M7Q8V3X5Y6Z7A8B9C0".to_owned(),
                    }],
                    cx,
                );
            });
            fixture
        }

        #[gpui::test]
        fn media_issue_shown_on_own_field(cx: &mut gpui::TestAppContext) {
            let fixture = with_sound_issue(cx);

            assert_eq!(
                fixture.sound_notes(cx),
                vec!["overlays_sound_issue_outside_library"]
            );
        }

        #[gpui::test]
        fn media_issue_kept_off_other_fields(cx: &mut gpui::TestAppContext) {
            let fixture = with_sound_issue(cx);

            assert!(
                fixture
                    .panel()
                    .read_with(cx, |panel, _| panel.notes_for(HEADLINE).is_empty())
            );
        }
    }

    mod icon_field {
        use super::*;

        #[gpui::test]
        fn stale_import_answer_keeps_direct_pick(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_icon_field(cx, OverlayConfig::new());
            fixture.begin_import(cx);
            fixture.pick_icon(cx, GLYPH);

            fixture.settle_import(cx, IconPickResult::Chosen(image_reference(IMAGE_BLOB)));

            assert_eq!(fixture.icon_selection(cx), GLYPH);
            assert_eq!(fixture.saved_icons(cx), vec![Some(GLYPH.to_owned())]);
        }

        #[gpui::test]
        fn commits_awaited_import(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_icon_field(cx, OverlayConfig::new());
            fixture.begin_import(cx);

            fixture.settle_import(cx, IconPickResult::Chosen(image_reference(IMAGE_BLOB)));

            assert_eq!(fixture.icon_selection(cx), image_reference(IMAGE_BLOB));
            assert_eq!(
                fixture.saved_icons(cx),
                vec![Some(image_reference(IMAGE_BLOB))]
            );
        }

        #[gpui::test]
        fn refused_import_notes_reason_without_saving(cx: &mut gpui::TestAppContext) {
            let fixture =
                Fixture::with_icon_field(cx, config(&[(ICON, Variant::String(GLYPH.into()))]));
            fixture.begin_import(cx);

            fixture.settle_import(cx, IconPickResult::Refused(IMPORT_REFUSAL.to_owned()));

            assert_eq!(fixture.icon_selection(cx), GLYPH);
            assert_eq!(fixture.icon_notes(cx), vec![IMPORT_REFUSAL]);
            assert!(fixture.saves(cx).is_empty());
        }

        #[gpui::test]
        fn late_cancel_keeps_direct_pick(cx: &mut gpui::TestAppContext) {
            let fixture =
                Fixture::with_icon_field(cx, config(&[(ICON, Variant::String(GLYPH.into()))]));
            fixture.begin_import(cx);
            fixture.pick_icon(cx, OTHER_GLYPH);

            fixture.cancel_import(cx);

            assert_eq!(fixture.icon_selection(cx), OTHER_GLYPH);
            assert_eq!(fixture.saved_icons(cx), vec![Some(OTHER_GLYPH.to_owned())]);
        }

        #[rstest::rstest]
        #[case::named_border(BORDER_COLOR, "sky", ACCENT_SKY_HEX)]
        #[case::hex_border(BORDER_COLOR, "#102030", "#102030")]
        #[case::unknown_border(BORDER_COLOR, "chartreuse", ACCENT_MAUVE_HEX)]
        #[case::legacy_accent(ACCENT, "sky", ACCENT_SKY_HEX)]
        #[case::ignores_text_color(TEXT_COLOR, "sky", ACCENT_MAUVE_HEX)]
        fn tile_tint_follows_border_color(
            #[case] key: &str,
            #[case] stored: &str,
            #[case] painted: &str,
        ) {
            let mut cx = gpui::TestAppContext::single();
            let fixture = Fixture::new(&mut cx, config(&[(key, Variant::String(stored.into()))]));

            assert_eq!(fixture.icon_tint(&mut cx), stored_color_tint(painted));
        }
    }

    mod source_box_field {
        use super::*;

        #[gpui::test]
        fn saves_width_clamped_to_max(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_source_box(cx, OverlayConfig::new());
            fixture.type_into(cx, DESIGN_WIDTH, "99999");

            fixture.submit(cx, DESIGN_WIDTH);

            assert_eq!(
                fixture
                    .saves(cx)
                    .last()
                    .and_then(|config| int_at(config, DESIGN_WIDTH)),
                Some(DESIGN_SIZE_MAX_PX)
            );
        }

        #[gpui::test]
        fn shows_height_clamped_to_min(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_source_box(cx, OverlayConfig::new());
            fixture.type_into(cx, DESIGN_HEIGHT, "3");

            fixture.submit(cx, DESIGN_HEIGHT);

            assert_eq!(
                fixture.input_text(cx, DESIGN_HEIGHT),
                DESIGN_SIZE_MIN_PX.to_string()
            );
        }

        #[gpui::test]
        fn cleared_width_restores_held_without_saving(cx: &mut gpui::TestAppContext) {
            let fixture =
                Fixture::with_source_box(cx, config(&[(DESIGN_WIDTH, Variant::Int(HELD_WIDTH))]));
            fixture.type_into(cx, DESIGN_WIDTH, "");

            fixture.submit(cx, DESIGN_WIDTH);

            assert_eq!(
                (
                    fixture.input_text(cx, DESIGN_WIDTH),
                    fixture.saves(cx).is_empty()
                ),
                (HELD_WIDTH.to_string(), true)
            );
        }

        #[gpui::test]
        fn saves_margin_clamped_inside_bounds(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::with_source_box(
                cx,
                config(&[
                    (MARGIN_TOP, Variant::Int(99)),
                    (MARGIN_LEFT, Variant::Int(-5)),
                ]),
            );

            fixture.commit(cx);

            let saved = fixture.saves(cx).last().cloned().unwrap_or_default();
            assert_eq!(
                [int_at(&saved, MARGIN_TOP), int_at(&saved, MARGIN_LEFT)],
                [Some(MARGIN_MAX_PERCENT), None]
            );
        }
    }

    mod look_picker {
        use super::*;

        #[gpui::test]
        fn keyboard_pick_carries_source_box(cx: &mut gpui::TestAppContext) {
            let mut shown = show(
                cx,
                config(&[
                    (DESIGN_WIDTH, Variant::Int(HELD_WIDTH)),
                    (MARGIN_TOP, Variant::Int(30)),
                ]),
            );
            shown.open_look_picker();

            shown.vcx.simulate_keystrokes("down enter");

            let defaults = FrameOverlayKind.default_design_size();
            let looks = shown.looks();
            let carried: Vec<_> = looks
                .iter()
                .map(|(kind, config)| {
                    (
                        kind.as_str(),
                        [
                            DESIGN_WIDTH,
                            DESIGN_HEIGHT,
                            MARGIN_TOP,
                            MARGIN_RIGHT,
                            MARGIN_BOTTOM,
                            MARGIN_LEFT,
                        ]
                        .map(|key| int_at(config, key)),
                    )
                })
                .collect();
            assert_eq!(
                carried,
                vec![(
                    GoalOverlayKind.id(),
                    [
                        Some(HELD_WIDTH),
                        Some(i64::from(defaults.height)),
                        Some(30),
                        Some(0),
                        Some(0),
                        Some(0)
                    ]
                )]
            );
        }

        #[gpui::test]
        fn row_click_changes_look(cx: &mut gpui::TestAppContext) {
            let mut shown = show(cx, OverlayConfig::new());
            shown.open_look_picker();

            click_selector(shown.vcx, GOAL_LOOK_ROW);

            assert_eq!(
                shown
                    .looks()
                    .into_iter()
                    .map(|(look, _)| look)
                    .collect::<Vec<_>>(),
                vec![GoalOverlayKind.id().to_owned()]
            );
        }
    }

    mod sections {
        use super::*;

        #[gpui::test]
        fn render_in_panel_order(cx: &mut gpui::TestAppContext) {
            let declared_backwards = PROBES_IN_PANEL_ORDER
                .iter()
                .rev()
                .map(|(section, key, _)| probe(*section, key))
                .collect();
            let shown = show_specs(cx, OverlayConfig::new(), declared_backwards);
            shown.vcx.simulate_resize(gpui::size(
                forge_components::design_px(PANE_W),
                px(TALL_PANEL_H),
            ));
            shown.vcx.run_until_parked();

            let tops: Vec<(&str, Pixels)> = PROBES_IN_PANEL_ORDER
                .iter()
                .map(|(_, key, selector)| {
                    let bounds = shown
                        .vcx
                        .debug_bounds(selector)
                        .unwrap_or_else(|| panic!("the panel never painted {key}"));
                    (*key, bounds.origin.y)
                })
                .collect();
            for pair in tops.windows(2) {
                assert!(
                    pair[0].1 < pair[1].1,
                    "{} rendered below {}, against the panel section order",
                    pair[0].0,
                    pair[1].0
                );
            }
        }

        #[gpui::test]
        fn omit_sections_without_fields(cx: &mut gpui::TestAppContext) {
            let fixture = Fixture::new(cx, OverlayConfig::new());

            let rendered: Vec<(ConfigSection, bool)> = fixture.panel().update(cx, |panel, cx| {
                let palette = cx.palette();
                FIELD_SECTIONS
                    .iter()
                    .map(|section| {
                        let shown = match section {
                            ConfigSection::Placement => {
                                panel.render_placement_section(&palette, cx).is_some()
                            }
                            _ => panel.render_section(*section, &palette, cx).is_some(),
                        };
                        (*section, shown)
                    })
                    .collect()
            });

            assert_eq!(
                rendered,
                vec![
                    (ConfigSection::Content, true),
                    (ConfigSection::Text, true),
                    (ConfigSection::Card, true),
                    (ConfigSection::Placement, false),
                    (ConfigSection::Motion, false),
                    (ConfigSection::Chat, false),
                    (ConfigSection::Audio, false),
                    (ConfigSection::Timing, true),
                ]
            );
        }
    }

    mod edited_config {
        use super::*;

        fn typed(cx: &mut gpui::TestAppContext) -> Fixture {
            let fixture = Fixture::new(cx, OverlayConfig::new());
            fixture.type_into(cx, HEADLINE, EDITED_HEADLINE);
            fixture
        }

        #[gpui::test]
        fn layers_unsaved_edit_over_defaults(cx: &mut gpui::TestAppContext) {
            let fixture = typed(cx);

            let edited = fixture
                .panel()
                .update(cx, |panel, cx| panel.edited_config(cx));

            assert_eq!(
                edited,
                config(&[
                    (HEADLINE, Variant::String(EDITED_HEADLINE.into())),
                    (TEXT_COLOR, Variant::String("mauve".into())),
                    (BORDER_COLOR, Variant::String("mauve".into())),
                ])
            );
        }

        #[gpui::test]
        fn pending_config_holds_only_edits(cx: &mut gpui::TestAppContext) {
            let fixture = typed(cx);

            let pending = fixture
                .panel()
                .update(cx, |panel, cx| panel.pending_config(cx));

            assert_eq!(
                pending,
                config(&[(HEADLINE, Variant::String(EDITED_HEADLINE.into()))])
            );
        }
    }
}
