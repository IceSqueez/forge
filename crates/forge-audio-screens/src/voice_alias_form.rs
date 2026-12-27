use forge_components::design_rems;
use forge_components::{
    ActivePresentation, Density, FONT_SM, FONT_XS, ForgePalette, InputEvent, Picker, PickerEvent,
    PickerLabels, Spacing, TextInput, choice_trigger, dropdown, field_label, modal, overlay,
    primary_button, secondary_button, segment, segmented, spacing, toggle, tr,
};
use forge_speak_queue::AliasKey;
use forge_speech_types::{AliasId, VoiceAlias};
use forge_speech_types::{AliasState, EngineId, TtsVoice, VoiceId};
use forge_types::PlatformId;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, SharedString, Subscription, Window,
    div, prelude::*,
};
use std::sync::Arc;

use crate::tts_engine_roster::RosterEngine;
use forge_form_kit::ChoiceOption;
use forge_form_kit::{alias_voice_choices, alias_voice_field};

const MODAL_W: gpui::Rems = design_rems(440.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AliasScope {
    Any,
    Twitch,
    YouTube,
    Kick,
}

impl AliasScope {
    const ALL: [AliasScope; 4] = [
        AliasScope::Any,
        AliasScope::Twitch,
        AliasScope::YouTube,
        AliasScope::Kick,
    ];

    fn token(self) -> Option<&'static str> {
        match self {
            AliasScope::Any => None,
            AliasScope::Twitch => Some(PlatformId::Twitch.as_str()),
            AliasScope::YouTube => Some(PlatformId::YouTube.as_str()),
            AliasScope::Kick => Some(PlatformId::Kick.as_str()),
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            AliasScope::Any => tr!("tts_aliases_platform_any"),
            AliasScope::Twitch => "Twitch".to_owned(),
            AliasScope::YouTube => "YouTube".to_owned(),
            AliasScope::Kick => "Kick".to_owned(),
        }
    }

    pub(crate) fn kind(self) -> Option<PlatformId> {
        match self {
            AliasScope::Any => None,
            AliasScope::Twitch => Some(PlatformId::Twitch),
            AliasScope::YouTube => Some(PlatformId::YouTube),
            AliasScope::Kick => Some(PlatformId::Kick),
        }
    }
}

pub fn platform_scope(platform: PlatformId) -> AliasScope {
    match platform {
        PlatformId::Twitch => AliasScope::Twitch,
        PlatformId::YouTube => AliasScope::YouTube,
        PlatformId::Kick => AliasScope::Kick,
    }
}

pub(crate) fn alias_key_scope(key: &AliasKey) -> AliasScope {
    key.platform.map_or(AliasScope::Any, platform_scope)
}

pub(crate) fn format_optional_number(value: Option<f32>) -> String {
    value.map(|v| format!("{v}")).unwrap_or_default()
}

fn alias_engine_choices(roster: Vec<RosterEngine>, stored: Option<&str>) -> Vec<ChoiceOption> {
    let mut choices: Vec<ChoiceOption> = roster
        .into_iter()
        .map(|engine| ChoiceOption::new(engine.id, engine.name))
        .collect();
    if let Some(stored) = stored
        && !choices.iter().any(|choice| choice.value == stored)
    {
        choices.push(ChoiceOption::new(
            stored,
            forge_tts_core::engine_display_name(stored),
        ));
    }
    choices
}

pub struct AliasIdentity {
    pub key: String,
    pub name: String,
    pub platform: AliasScope,
}

#[derive(Default)]
pub struct AliasValues {
    pub(crate) engine: Option<String>,
    pub(crate) voice: String,
    pub(crate) pitch: String,
    pub(crate) rate: String,
    pub(crate) blocked: bool,
}

impl AliasValues {
    pub fn of(alias: &VoiceAlias) -> Self {
        let blocked = matches!(alias.state, AliasState::Blocked);
        Self {
            engine: Some(alias.engine_id.0.clone()),
            voice: alias.voice_id.0.clone(),
            pitch: format_optional_number(alias.pitch_semitones),
            rate: format_optional_number(alias.rate_multiplier),
            blocked,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct InvalidTuning;

fn parse_tuning(raw: &str) -> Result<Option<f32>, InvalidTuning> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    raw.replace(',', ".")
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .map(Some)
        .ok_or(InvalidTuning)
}

fn parse_pitch(raw: &str) -> Result<Option<f32>, InvalidTuning> {
    parse_tuning(raw)
}

fn parse_rate(raw: &str) -> Result<Option<f32>, InvalidTuning> {
    parse_tuning(raw).and_then(|rate| match rate {
        Some(value) if value <= 0.0 => Err(InvalidTuning),
        accepted => Ok(accepted),
    })
}

pub enum AliasFormEvent {
    Submit(VoiceAlias),
    Cancel,
}

struct VoicePickerPopover {
    picker: Entity<Picker>,
    _sub: Subscription,
}

pub struct AliasForm {
    editing: Option<AliasId>,
    platform: AliasScope,
    locked_key: Option<String>,
    viewer: Entity<TextInput>,
    voice: String,
    voices: Arc<Vec<TtsVoice>>,
    voice_picker: Option<VoicePickerPopover>,
    pitch: Entity<TextInput>,
    rate: Entity<TextInput>,
    engine: Option<String>,
    engines: Vec<ChoiceOption>,
    blocked: bool,
    saving: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<AliasFormEvent> for AliasForm {}

impl AliasForm {
    pub fn new(
        editing: Option<AliasId>,
        identity: Option<AliasIdentity>,
        locked: bool,
        values: AliasValues,
        roster: Vec<RosterEngine>,
        voices: Arc<Vec<TtsVoice>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (platform, viewer_name, locked_key) = match identity {
            Some(identity) => (
                identity.platform,
                identity.name,
                locked.then_some(identity.key),
            ),
            None => (AliasScope::Any, String::new(), None),
        };
        let viewer = text_field(
            tr!("tts_aliases_form_viewer_placeholder"),
            &viewer_name,
            locked_key.is_some(),
            cx,
        );
        let pitch = text_field(
            tr!("tts_aliases_form_pitch_placeholder"),
            &values.pitch,
            false,
            cx,
        );
        let rate = text_field(
            tr!("tts_aliases_form_rate_placeholder"),
            &values.rate,
            false,
            cx,
        );

        let subs = [&viewer, &pitch, &rate]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this, _input, event: &InputEvent, cx| match event {
                    InputEvent::Changed(_) => {
                        this.sync_tuning_validity(cx);
                        cx.notify();
                    }
                    InputEvent::Cancelled => this.cancel(cx),
                    InputEvent::Submitted(_) => this.submit(cx),
                    InputEvent::Blurred(_) => {}
                })
            })
            .collect();

        AliasForm {
            editing,
            platform,
            locked_key,
            viewer,
            voice: values.voice,
            voices,
            voice_picker: None,
            pitch,
            rate,
            engines: alias_engine_choices(roster, values.engine.as_deref()),
            engine: values.engine,
            blocked: values.blocked,
            saving: false,
            _subs: subs,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, |f, cx| f.focus(window, cx));
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub(crate) fn names_the_viewer(&self) -> bool {
        self.locked_key.is_none()
    }

    pub fn set_saving(&mut self, saving: bool, cx: &mut Context<Self>) {
        self.saving = saving;
        cx.notify();
    }

    fn set_engine(&mut self, id: String, cx: &mut Context<Self>) {
        self.engine = Some(id);
        self.voice_picker = None;
        cx.notify();
    }

    fn open_voice_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.voice_picker.is_some() {
            self.close_voice_picker(window, cx);
            return;
        }
        let choices = alias_voice_choices(&self.voices, self.engine.as_deref(), &self.voice);
        let empty = if choices.items.is_empty() {
            tr!("tts_aliases_strategy_no_voices")
        } else {
            tr!("widget_picker_no_results")
        };
        let labels = PickerLabels {
            placeholder: tr!("tts_aliases_strategy_voice_search").into(),
            empty: empty.into(),
        };
        let picker =
            cx.new(|cx| Picker::new(labels, choices.items, cx).with_current(choices.current));
        let sub = cx.subscribe_in(&picker, window, Self::on_voice_picker_event);
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.voice_picker = Some(VoicePickerPopover { picker, _sub: sub });
        cx.notify();
    }

    fn on_voice_picker_event(
        &mut self,
        _picker: &Entity<Picker>,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let PickerEvent::Selected(id) = event {
            self.pick_voice(id, cx);
        }
        self.close_voice_picker(window, cx);
    }

    fn pick_voice(&mut self, item_id: &str, cx: &mut Context<Self>) {
        let picked = item_id
            .parse::<usize>()
            .ok()
            .and_then(|index| self.voices.get(index));
        if let Some(voice) = picked {
            self.voice = voice.id.0.clone();
            self.engine = Some(voice.engine_id.0.clone());
            cx.notify();
        }
    }

    fn close_voice_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice_picker = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn set_platform(&mut self, platform: AliasScope, cx: &mut Context<Self>) {
        if self.locked_key.is_some() {
            return;
        }
        self.platform = platform;
        cx.notify();
    }

    fn toggle_blocked(&mut self, cx: &mut Context<Self>) {
        self.blocked = !self.blocked;
        self.voice_picker = None;
        cx.notify();
    }

    fn is_saveable(&self, cx: &App) -> bool {
        !self.saving
            && !self.viewer.read(cx).content().trim().is_empty()
            && parse_pitch(self.pitch.read(cx).content()).is_ok()
            && parse_rate(self.rate.read(cx).content()).is_ok()
    }

    fn sync_tuning_validity(&self, cx: &mut Context<Self>) {
        let pitch_invalid = parse_pitch(self.pitch.read(cx).content()).is_err();
        let rate_invalid = parse_rate(self.rate.read(cx).content()).is_err();
        self.pitch
            .update(cx, |field, cx| field.set_invalid(pitch_invalid, cx));
        self.rate
            .update(cx, |field, cx| field.set_invalid(rate_invalid, cx));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.is_saveable(cx) {
            return;
        }
        let alias = form_to_alias(self, cx);
        cx.emit(AliasFormEvent::Submit(alias));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(AliasFormEvent::Cancel);
    }
}

impl AliasForm {
    fn render_platform_field(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locked = self.locked_key.is_some();
        let platform_segments = AliasScope::ALL
            .into_iter()
            .map(|scope| {
                segment(
                    SharedString::from(format!(
                        "va-form-platform-{}",
                        scope.token().unwrap_or("any")
                    )),
                    scope.label(),
                    self.platform == scope,
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_platform(scope, cx)),
                )
                .disabled(locked && self.platform != scope)
            })
            .collect();
        labelled(
            tr!("tts_aliases_form_platform_label"),
            div().flex().child(segmented(platform_segments, palette)),
            palette,
            density,
        )
        .into_any_element()
    }

    fn render_block_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(spacing(Spacing::Xxs, density))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_SM)
                            .text_color(palette.text_primary)
                            .child(tr!("tts_aliases_form_block_label")),
                    )
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.text_muted)
                            .child(tr!("tts_aliases_form_block_desc")),
                    ),
            )
            .child(toggle(self.blocked, palette).on_click(
                "va-form-block",
                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_blocked(cx)),
            ))
            .into_any_element()
    }

    fn render_voice_field(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = alias_voice_field(&self.voices, self.engine.as_deref(), &self.voice);
        let has_selection = field.is_some();
        let trigger = choice_trigger(
            "va-form-voice",
            field
                .unwrap_or_else(|| tr!("tts_aliases_form_voice_placeholder"))
                .into(),
            has_selection,
            palette,
            cx.listener(|this, _: &ClickEvent, window, cx| this.open_voice_picker(window, cx)),
            density,
            cx,
        );
        let popover = self.voice_picker.as_ref().map(|open| {
            let view = cx.entity();
            dropdown(open.picker.clone()).on_dismiss(move |window, cx| {
                view.update(cx, |this, cx| this.close_voice_picker(window, cx));
            })
        });
        div()
            .relative()
            .w_full()
            .child(trigger)
            .children(popover)
            .into_any_element()
    }

    fn render_voice_config(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.blocked {
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_SM)
                .text_color(palette.text_faint)
                .child(tr!("tts_aliases_form_blocked_note"))
                .into_any_element()
        } else {
            let engine_segments = self
                .engines
                .iter()
                .map(|engine| {
                    let active = self.engine.as_deref() == Some(engine.value.as_str());
                    let id = engine.value.clone();
                    segment(
                        SharedString::from(format!("va-form-eng-{id}")),
                        engine.label.clone(),
                        active,
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_engine(id.clone(), cx)
                        }),
                    )
                })
                .collect();
            let chips = segmented(engine_segments, palette).wrap(spacing(Spacing::Xxs, density));
            let engine_block = labelled(
                tr!("tts_aliases_form_engine_label"),
                chips,
                palette,
                density,
            );
            let voice_block = labelled(
                tr!("tts_aliases_form_voice_label"),
                self.render_voice_field(palette, density, cx),
                palette,
                density,
            );
            let pitch_block = labelled(
                tr!("tts_aliases_form_pitch_label"),
                self.pitch.clone(),
                palette,
                density,
            );
            let rate_block = labelled(
                tr!("tts_aliases_form_rate_label"),
                self.rate.clone(),
                palette,
                density,
            );
            div()
                .flex()
                .flex_col()
                .gap(spacing(Spacing::Sm, density))
                .child(engine_block)
                .child(voice_block)
                .child(
                    div()
                        .flex()
                        .gap(spacing(Spacing::Sm, density))
                        .child(div().flex_1().child(pitch_block))
                        .child(div().flex_1().child(rate_block)),
                )
                .into_any_element()
        }
    }

    fn render_footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let save_label = if self.editing.is_some() {
            tr!("common_save")
        } else {
            tr!("tts_aliases_form_create")
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(secondary_button(tr!("common_cancel"), palette).on_click(
                "va-form-cancel",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            ))
            .child(
                primary_button(save_label, palette)
                    .disabled(!self.is_saveable(cx))
                    .on_click(
                        "va-form-save",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for AliasForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let title = if self.editing.is_some() {
            tr!("tts_aliases_form_title_edit")
        } else {
            tr!("tts_aliases_form_title_assign")
        };

        let viewer_field = labelled(
            tr!("tts_aliases_form_viewer_label"),
            self.viewer.clone(),
            &palette,
            density,
        );

        let platform_field = self.render_platform_field(&palette, density, cx);
        let block_row = self.render_block_row(&palette, density, cx);
        let config = self.render_voice_config(&palette, density, cx);
        let footer = self.render_footer(&palette, cx);

        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .child(platform_field)
            .child(viewer_field)
            .child(block_row)
            .child(config);

        let card = modal(title, body, &palette)
            .width(MODAL_W)
            .footer(footer)
            .on_close(
                "va-form-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(overlay(card, &palette).busy(self.saving).on_dismiss(
                "va-form-scrim",
                move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel(cx));
                },
            ))
            .into_any_element()
    }
}

fn labelled(
    label: impl Into<SharedString>,
    control: impl IntoElement,
    palette: &ForgePalette,
    density: Density,
) -> impl IntoElement {
    field_label(palette, label, control)
        .tone(palette.text_muted)
        .size(FONT_XS)
        .density(density)
}

fn text_field(
    placeholder: impl Into<SharedString>,
    initial: &str,
    read_only: bool,
    cx: &mut Context<AliasForm>,
) -> Entity<TextInput> {
    let initial = initial.to_owned();
    cx.new(|cx| {
        let mut input = TextInput::new(placeholder, cx).read_only(read_only);
        if !initial.is_empty() {
            input.set_content(initial, cx);
        }
        input
    })
}

fn form_to_alias(form: &AliasForm, cx: &App) -> VoiceAlias {
    let viewer = form.viewer.read(cx).content().trim().to_owned();
    let engine = form.engine.clone().unwrap_or_default();
    let pitch = parse_pitch(form.pitch.read(cx).content()).unwrap_or_default();
    let rate = parse_rate(form.rate.read(cx).content()).unwrap_or_default();
    VoiceAlias {
        id: form.editing.clone().unwrap_or_else(AliasId::generate),
        alias_key: form
            .locked_key
            .clone()
            .unwrap_or_else(|| AliasKey::new(form.platform.kind(), &viewer).to_stored()),
        viewer_name: String::new(),
        engine_id: EngineId(engine),
        voice_id: VoiceId(form.voice.clone()),
        pitch_semitones: pitch,
        rate_multiplier: rate,
        state: if form.blocked {
            AliasState::Blocked
        } else {
            AliasState::Active
        },
    }
}

#[cfg(test)]
mod tests {
    use forge_speech_types::VoiceGender;
    use forge_storage::Language;
    use forge_types::PlatformId;
    use forge_ui_base::test_support::in_test_app;
    use gpui::{Entity, EntityInputHandler, Subscription, TestAppContext};
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{AliasShape, alias_shape, install_presentation};

    type TuningParser = fn(&str) -> Result<Option<f32>, InvalidTuning>;

    struct Submitted {
        seen: Vec<VoiceAlias>,
        _sub: Subscription,
    }

    struct Mounted {
        form: Entity<AliasForm>,
        submitted: Entity<Submitted>,
    }

    fn identity(key: &str, name: &str, platform: AliasScope) -> AliasIdentity {
        AliasIdentity {
            key: key.to_owned(),
            name: name.to_owned(),
            platform,
        }
    }

    fn mount(
        cx: &mut TestAppContext,
        editing: Option<AliasId>,
        identity: Option<AliasIdentity>,
        locked: bool,
        values: AliasValues,
    ) -> Mounted {
        mount_with_voices(cx, editing, identity, locked, values, Vec::new())
    }

    fn mount_with_voices(
        cx: &mut TestAppContext,
        editing: Option<AliasId>,
        identity: Option<AliasIdentity>,
        locked: bool,
        values: AliasValues,
        catalog: Vec<TtsVoice>,
    ) -> Mounted {
        install_language(Language::En);
        install_presentation(cx);
        cx.update(|cx| {
            let form = cx.new(|cx| {
                AliasForm::new(
                    editing,
                    identity,
                    locked,
                    values,
                    Vec::new(),
                    Arc::new(catalog),
                    cx,
                )
            });
            let submitted = cx.new(|cx| Submitted {
                seen: Vec::new(),
                _sub: cx.subscribe(&form, |this: &mut Submitted, _form, event, _cx| {
                    if let AliasFormEvent::Submit(alias) = event {
                        this.seen.push(alias.clone());
                    }
                }),
            });
            Mounted { form, submitted }
        })
    }

    fn submit(cx: &mut TestAppContext, mounted: &Mounted) -> Vec<AliasShape> {
        mounted.form.update(cx, |form, cx| form.submit(cx));
        cx.run_until_parked();
        mounted.submitted.read_with(cx, |submitted, _| {
            submitted.seen.iter().map(alias_shape).collect()
        })
    }

    fn type_viewer(cx: &mut TestAppContext, mounted: &Mounted, text: &str) {
        mounted.form.update(cx, |form, cx| {
            form.viewer
                .update(cx, |field, cx| field.set_content(text.to_owned(), cx))
        });
    }

    mod parse_tuning {
        use super::*;

        #[rstest]
        #[case::empty("")]
        #[case::spaces("   ")]
        fn reads_blank_as_unset(
            #[values(parse_pitch as TuningParser, parse_rate as TuningParser)] parse: TuningParser,
            #[case] raw: &str,
        ) {
            assert_eq!(parse(raw), Ok(None));
        }

        #[rstest]
        #[case::dot("1.5", 1.5)]
        #[case::comma("1,5", 1.5)]
        #[case::padded_integer("  2 ", 2.0)]
        fn accepts_either_decimal_separator(
            #[values(parse_pitch as TuningParser, parse_rate as TuningParser)] parse: TuningParser,
            #[case] raw: &str,
            #[case] expected: f32,
        ) {
            assert_eq!(parse(raw), Ok(Some(expected)));
        }

        #[rstest]
        #[case::word("fast")]
        #[case::two_dots("1.2.3")]
        #[case::two_commas("1,2,3")]
        #[case::nan("NaN")]
        #[case::infinity("inf")]
        #[case::negative_infinity("-inf")]
        #[case::overflow("1e99")]
        fn rejects_text_that_is_not_finite_number(
            #[values(parse_pitch as TuningParser, parse_rate as TuningParser)] parse: TuningParser,
            #[case] raw: &str,
        ) {
            assert_eq!(parse(raw), Err(InvalidTuning));
        }
    }

    mod parse_pitch {
        use super::*;

        #[rstest]
        #[case::negative("-2", -2.0)]
        #[case::zero("0", 0.0)]
        fn accepts_non_positive_pitch(#[case] raw: &str, #[case] expected: f32) {
            assert_eq!(parse_pitch(raw), Ok(Some(expected)));
        }
    }

    mod parse_rate {
        use super::*;

        #[rstest]
        #[case::negative("-2")]
        #[case::zero("0")]
        fn rejects_non_positive_rate(#[case] raw: &str) {
            assert_eq!(parse_rate(raw), Err(InvalidTuning));
        }

        #[test]
        fn accepts_smallest_positive_rate() {
            assert_eq!(parse_rate("0.01"), Ok(Some(0.01)));
        }
    }

    fn set_rate(cx: &mut TestAppContext, mounted: &Mounted, text: &str) {
        mounted.form.update(cx, |form, cx| {
            form.rate
                .update(cx, |field, cx| field.set_content(text.to_owned(), cx))
        });
    }

    fn mount_alice(cx: &mut TestAppContext, locked: bool) -> Mounted {
        mount(
            cx,
            None,
            Some(identity("twitch:141981764", "alice", AliasScope::Twitch)),
            locked,
            AliasValues::default(),
        )
    }

    mod submit {
        use super::*;

        fn mount_typed_alice(cx: &mut TestAppContext) -> Mounted {
            let mounted = mount(
                cx,
                None,
                Some(identity("twitch:alice", "alice", AliasScope::Twitch)),
                false,
                AliasValues::default(),
            );
            type_viewer(cx, &mounted, "alice");
            mounted
        }

        #[gpui::test]
        fn emits_nothing_when_rate_is_invalid(cx: &mut TestAppContext) {
            let mounted = mount_typed_alice(cx);

            set_rate(cx, &mounted, "0");

            assert!(submit(cx, &mounted).is_empty());
        }

        #[gpui::test]
        fn emits_once_invalid_rate_is_corrected(cx: &mut TestAppContext) {
            let mounted = mount_typed_alice(cx);
            set_rate(cx, &mounted, "0");
            submit(cx, &mounted);

            set_rate(cx, &mounted, "1,25");

            assert_eq!(submit(cx, &mounted).len(), 1);
        }

        #[rstest]
        #[case::any_platform(AliasScope::Any, "Зірка")]
        #[case::kick(AliasScope::Kick, "kick:Зірка")]
        fn keys_hand_typed_alias_by_trimmed_name_on_picked_platform(
            #[case] platform: AliasScope,
            #[case] viewer_id: &'static str,
        ) {
            in_test_app(move |cx| {
                let mounted = mount(cx, None, None, false, AliasValues::default());
                type_viewer(cx, &mounted, "  Зірка ");
                mounted
                    .form
                    .update(cx, |form, cx| form.set_platform(platform, cx));

                let seen = submit(cx, &mounted);

                assert_eq!(
                    seen.iter()
                        .map(|shape| (shape.viewer_id.as_str(), shape.viewer_name.as_str()))
                        .collect::<Vec<_>>(),
                    [(viewer_id, "")]
                );
            });
        }

        #[rstest]
        #[case::locked_keeps_viewer_key(true, "twitch:141981764")]
        #[case::unlocked_rekeys_from_typed_name(false, "twitch:alicex")]
        fn viewer_key_after_typing_into_viewer_field(
            #[case] locked: bool,
            #[case] viewer_id: &'static str,
        ) {
            in_test_app(move |cx| {
                let mounted = mount_alice(cx, locked);
                let vcx = cx.add_empty_window();
                let viewer = vcx.update(|_window, cx| mounted.form.read(cx).viewer.clone());
                vcx.update(|window, cx| {
                    viewer.update(cx, |field, cx| {
                        field.replace_text_in_range(None, "x", window, cx)
                    })
                });

                let seen = submit(cx, &mounted);

                assert_eq!(
                    seen.iter()
                        .map(|shape| shape.viewer_id.as_str())
                        .collect::<Vec<_>>(),
                    [viewer_id]
                );
            });
        }

        #[rstest]
        #[case::empty_viewer("", false)]
        #[case::blank_viewer("   ", false)]
        #[case::saving("alice", true)]
        fn emits_nothing_without_viewer_name_or_while_saving(
            #[case] typed: &'static str,
            #[case] saving: bool,
        ) {
            in_test_app(move |cx| {
                let mounted = mount(cx, None, None, false, AliasValues::default());
                type_viewer(cx, &mounted, typed);
                mounted
                    .form
                    .update(cx, |form, cx| form.set_saving(saving, cx));

                assert!(submit(cx, &mounted).is_empty());
            });
        }
    }

    mod set_platform {
        use super::*;

        #[rstest]
        #[case::locked_keeps_platform(true, AliasScope::Twitch)]
        #[case::unlocked_takes_pick(false, AliasScope::Kick)]
        fn platform_after_picking_kick(#[case] locked: bool, #[case] expected: AliasScope) {
            in_test_app(move |cx| {
                let mounted = mount_alice(cx, locked);

                mounted
                    .form
                    .update(cx, |form, cx| form.set_platform(AliasScope::Kick, cx));

                assert_eq!(
                    mounted.form.read_with(cx, |form, _| form.platform),
                    expected
                );
            });
        }
    }

    fn stored(state: AliasState) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::from_string("a1".to_owned()),
            alias_key: "youtube:UCx9".to_owned(),
            viewer_name: "alice".to_owned(),
            engine_id: EngineId("elevenlabs".to_owned()),
            voice_id: VoiceId("en_US-amy".to_owned()),
            pitch_semitones: Some(-2.5),
            rate_multiplier: Some(1.25),
            state,
        }
    }

    fn unnamed(alias: VoiceAlias) -> VoiceAlias {
        VoiceAlias {
            viewer_name: String::new(),
            ..alias
        }
    }

    fn mount_editing(cx: &mut TestAppContext, existing: &VoiceAlias) -> Mounted {
        mount(
            cx,
            Some(existing.id.clone()),
            Some(identity(
                &existing.alias_key,
                &existing.viewer_name,
                platform_scope(PlatformId::YouTube),
            )),
            true,
            AliasValues::of(existing),
        )
    }

    mod editing {
        use super::*;

        #[rstest]
        #[case::active(AliasState::Active)]
        #[case::blocked(AliasState::Blocked)]
        fn submits_opened_alias_back_unchanged(#[case] state: AliasState) {
            in_test_app(move |cx| {
                let existing = stored(state);
                let mounted = mount_editing(cx, &existing);

                assert_eq!(submit(cx, &mounted), [alias_shape(&unnamed(existing))]);
            });
        }

        #[gpui::test]
        fn unblocking_restores_engine_voice_and_tuning(cx: &mut TestAppContext) {
            let mounted = mount_editing(cx, &stored(AliasState::Blocked));

            mounted.form.update(cx, |form, cx| form.toggle_blocked(cx));

            assert_eq!(
                submit(cx, &mounted),
                [alias_shape(&unnamed(stored(AliasState::Active)))]
            );
        }
    }

    fn installed(engine: &str, id: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.to_owned()),
            name: id.to_owned(),
            locale: "uk-UA".to_owned(),
            gender: VoiceGender::Neutral,
            engine_id: EngineId(engine.to_owned()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    mod pick_voice {
        use super::*;

        fn submitted_after_pick(cx: &mut TestAppContext, item: &str) -> Vec<AliasShape> {
            let existing = stored(AliasState::Active);
            let mounted = mount_with_voices(
                cx,
                Some(existing.id.clone()),
                Some(identity(&existing.alias_key, "alice", AliasScope::YouTube)),
                true,
                AliasValues::of(&existing),
                vec![
                    installed("piper", "en_US-lessac"),
                    installed("piper", "uk_UA-ukrainian_tts"),
                ],
            );

            mounted
                .form
                .update(cx, |form, cx| form.pick_voice(item, cx));

            submit(cx, &mounted)
        }

        #[gpui::test]
        fn stores_catalog_voice_id_and_engine(cx: &mut TestAppContext) {
            let submitted = submitted_after_pick(cx, "1");

            assert_eq!(
                submitted,
                [alias_shape(&VoiceAlias {
                    engine_id: EngineId("piper".to_owned()),
                    voice_id: VoiceId("uk_UA-ukrainian_tts".to_owned()),
                    ..unnamed(stored(AliasState::Active))
                })]
            );
        }

        #[rstest]
        #[case::unlisted_stored_entry("stored")]
        #[case::out_of_range_index("9")]
        fn keeps_stored_voice_when_pick_names_no_catalog_voice(#[case] item: &'static str) {
            in_test_app(move |cx| {
                let submitted = submitted_after_pick(cx, item);

                assert_eq!(
                    submitted,
                    [alias_shape(&unnamed(stored(AliasState::Active)))]
                );
            });
        }
    }

    mod alias_key_scope {
        use super::*;

        #[rstest]
        #[case::any(None, AliasScope::Any)]
        #[case::twitch(Some(PlatformId::Twitch), AliasScope::Twitch)]
        #[case::youtube(Some(PlatformId::YouTube), AliasScope::YouTube)]
        #[case::kick(Some(PlatformId::Kick), AliasScope::Kick)]
        fn maps_key_platform_to_scope(
            #[case] platform: Option<PlatformId>,
            #[case] expected: AliasScope,
        ) {
            assert_eq!(
                super::super::alias_key_scope(&AliasKey::new(platform, "Alice")),
                expected
            );
        }
    }
}
