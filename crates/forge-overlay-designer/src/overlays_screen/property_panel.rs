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
