use forge_components::design_rems;
use forge_components::{
    ActivePresentation, Density, FONT_SM, FONT_XS, ForgePalette, InputEvent, OverlayPosition,
    Picker, PickerEvent, PickerLabels, Spacing, TextInput, choice_trigger, dropdown, field_label,
    modal, overlay, primary_button, secondary_button, segment, segmented, spacing, toggle, tr,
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

use crate::audio::engine_voice_choices::{alias_voice_choices, alias_voice_field};
use crate::audio::tts_engine_roster::RosterEngine;
use crate::shared::option_choices::ChoiceOption;

const MODAL_W: gpui::Rems = design_rems(440.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AliasScope {
    Any,
    Twitch,
    YouTube,
    Kick,
}

impl AliasScope {
    pub(crate) const ALL: [AliasScope; 4] = [
        AliasScope::Any,
        AliasScope::Twitch,
        AliasScope::YouTube,
        AliasScope::Kick,
    ];

    pub(crate) fn token(self) -> Option<&'static str> {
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

pub(crate) fn platform_scope(platform: PlatformId) -> AliasScope {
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

pub(crate) fn alias_engine_choices(
    roster: Vec<RosterEngine>,
    stored: Option<&str>,
) -> Vec<ChoiceOption> {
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

pub(crate) struct AliasIdentity {
    pub key: String,
    pub name: String,
    pub platform: AliasScope,
}

#[derive(Default)]
pub(crate) struct AliasValues {
    pub engine: Option<String>,
    pub voice: String,
    pub pitch: String,
    pub rate: String,
    pub blocked: bool,
}

impl AliasValues {
    pub(crate) fn of(alias: &VoiceAlias) -> Self {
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
pub(crate) struct InvalidTuning;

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

pub(crate) fn parse_pitch(raw: &str) -> Result<Option<f32>, InvalidTuning> {
    parse_tuning(raw)
}

pub(crate) fn parse_rate(raw: &str) -> Result<Option<f32>, InvalidTuning> {
    parse_tuning(raw).and_then(|rate| match rate {
        Some(value) if value <= 0.0 => Err(InvalidTuning),
        accepted => Ok(accepted),
    })
}

pub(crate) enum AliasFormEvent {
    Submit(VoiceAlias),
    Cancel,
}

struct VoicePickerPopover {
    picker: Entity<Picker>,
    _sub: Subscription,
}

pub(crate) struct AliasForm {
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
    pub(crate) fn new(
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

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.viewer.update(cx, |f, cx| f.focus(window, cx));
    }

    pub(crate) fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub(crate) fn names_the_viewer(&self) -> bool {
        self.locked_key.is_none()
    }

    pub(crate) fn set_saving(&mut self, saving: bool, cx: &mut Context<Self>) {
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
            loading: tr!("widget_picker_loading").into(),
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
            .child(
                overlay(card, &palette)
                    .position(OverlayPosition::Center)
                    .busy(self.saving)
                    .on_dismiss("va-form-scrim", move |_window, cx| {
                        view.update(cx, |this, cx| this.cancel(cx));
                    }),
            )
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
    use gpui::{Entity, EntityInputHandler, Subscription, TestAppContext};

    use super::*;
    use crate::app::i18n::install_language;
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

    #[test]
    fn parse_tuning_accepts_blank_as_unset_and_either_decimal_separator() {
        let parsers: [TuningParser; 2] = [parse_pitch, parse_rate];
        for parse in parsers {
            for (raw, expected) in [
                ("", None),
                ("   ", None),
                ("1.5", Some(1.5)),
                ("1,5", Some(1.5)),
                ("  2 ", Some(2.0)),
            ] {
                assert_eq!(parse(raw), Ok(expected), "{raw:?}");
            }
        }
    }

    #[test]
    fn parse_tuning_rejects_text_that_is_not_a_finite_number() {
        let parsers: [TuningParser; 2] = [parse_pitch, parse_rate];
        for parse in parsers {
            for raw in ["fast", "1.2.3", "1,2,3", "NaN", "inf", "-inf", "1e99"] {
                assert_eq!(parse(raw), Err(InvalidTuning), "{raw:?}");
            }
        }
    }

    #[test]
    fn pitch_may_be_zero_or_negative_while_rate_must_stay_above_zero() {
        for (raw, pitch, rate) in [
            ("-2", Ok(Some(-2.0)), Err(InvalidTuning)),
            ("0", Ok(Some(0.0)), Err(InvalidTuning)),
            ("0.01", Ok(Some(0.01)), Ok(Some(0.01))),
        ] {
            assert_eq!(
                (parse_pitch(raw), parse_rate(raw)),
                (pitch, rate),
                "{raw:?}"
            );
        }
    }

    #[gpui::test]
    fn an_invalid_tuning_value_blocks_the_submit_until_it_is_corrected(cx: &mut TestAppContext) {
        let mounted = mount(
            cx,
            None,
            Some(identity("twitch:alice", "alice", AliasScope::Twitch)),
            false,
            AliasValues::default(),
        );
        type_viewer(cx, &mounted, "alice");
        let set_rate = |cx: &mut TestAppContext, text: &str| {
            mounted.form.update(cx, |form, cx| {
                form.rate
                    .update(cx, |field, cx| field.set_content(text.to_owned(), cx))
            });
        };

        set_rate(cx, "0");
        assert!(submit(cx, &mounted).is_empty());

        set_rate(cx, "1,25");
        assert_eq!(submit(cx, &mounted).len(), 1);
    }

    #[gpui::test]
    fn submit_keeps_a_locked_identity_key_and_recomputes_an_unlocked_one(cx: &mut TestAppContext) {
        for (locked, viewer_id) in [(true, "twitch:141981764"), (false, "twitch:alice")] {
            let mounted = mount(
                cx,
                None,
                Some(identity("twitch:141981764", "alice", AliasScope::Twitch)),
                locked,
                AliasValues::default(),
            );

            let seen = submit(cx, &mounted);

            assert_eq!(
                seen.iter()
                    .map(|shape| (shape.viewer_id.as_str(), shape.viewer_name.as_str()))
                    .collect::<Vec<_>>(),
                [(viewer_id, "alice")],
                "locked = {locked}"
            );
        }
    }

    #[gpui::test]
    fn a_new_alias_typed_by_hand_is_keyed_by_the_trimmed_name_on_the_picked_platform(
        cx: &mut TestAppContext,
    ) {
        for (platform, viewer_id) in [(AliasScope::Any, "Зірка"), (AliasScope::Kick, "kick:Зірка")]
        {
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
                [(viewer_id, "Зірка")],
                "{platform:?}"
            );
        }
    }

    #[gpui::test]
    fn a_locked_form_keeps_the_viewer_name_it_was_opened_with(cx: &mut TestAppContext) {
        for (locked, viewer_name) in [(true, "alice"), (false, "alicex")] {
            let mounted = mount(
                cx,
                None,
                Some(identity("twitch:141981764", "alice", AliasScope::Twitch)),
                locked,
                AliasValues::default(),
            );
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
                    .map(|shape| shape.viewer_name.as_str())
                    .collect::<Vec<_>>(),
                [viewer_name],
                "locked = {locked}"
            );
        }
    }

    #[gpui::test]
    fn a_locked_form_keeps_its_platform_when_another_is_picked(cx: &mut TestAppContext) {
        for (locked, kept) in [(true, AliasScope::Twitch), (false, AliasScope::Kick)] {
            let mounted = mount(
                cx,
                None,
                Some(identity("twitch:141981764", "alice", AliasScope::Twitch)),
                locked,
                AliasValues::default(),
            );

            mounted
                .form
                .update(cx, |form, cx| form.set_platform(AliasScope::Kick, cx));

            assert_eq!(
                mounted.form.read_with(cx, |form, _| form.platform),
                kept,
                "locked = {locked}"
            );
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

    #[gpui::test]
    fn an_alias_opened_for_editing_submits_back_unchanged_in_either_state(cx: &mut TestAppContext) {
        for state in [AliasState::Active, AliasState::Blocked] {
            let existing = stored(state.clone());
            let mounted = mount_editing(cx, &existing);

            assert_eq!(submit(cx, &mounted), [alias_shape(&existing)], "{state:?}");
        }
    }

    #[gpui::test]
    fn unblocking_an_edited_blocked_alias_restores_its_engine_voice_pitch_and_rate(
        cx: &mut TestAppContext,
    ) {
        let mounted = mount_editing(cx, &stored(AliasState::Blocked));

        mounted.form.update(cx, |form, cx| form.toggle_blocked(cx));

        assert_eq!(
            submit(cx, &mounted),
            [alias_shape(&stored(AliasState::Active))]
        );
    }

    #[gpui::test]
    fn submit_emits_nothing_without_a_viewer_name_or_while_saving(cx: &mut TestAppContext) {
        for (label, typed, saving) in [
            ("empty viewer", "", false),
            ("blank viewer", "   ", false),
            ("saving", "alice", true),
        ] {
            let mounted = mount(cx, None, None, false, AliasValues::default());
            type_viewer(cx, &mounted, typed);
            mounted
                .form
                .update(cx, |form, cx| form.set_saving(saving, cx));

            assert!(submit(cx, &mounted).is_empty(), "{label}");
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

    #[gpui::test]
    fn picking_a_voice_stores_its_id_and_engine_and_the_unlisted_entry_changes_nothing(
        cx: &mut TestAppContext,
    ) {
        for (label, item, expected) in [
            ("catalog index", "1", ("piper", "uk_UA-ukrainian_tts")),
            (
                "unlisted stored voice",
                "stored",
                ("elevenlabs", "en_US-amy"),
            ),
            ("out of range index", "9", ("elevenlabs", "en_US-amy")),
        ] {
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

            let (engine, voice) = expected;
            let submitted = submit(cx, &mounted);
            let shape = alias_shape(&VoiceAlias {
                engine_id: EngineId(engine.to_owned()),
                voice_id: VoiceId(voice.to_owned()),
                ..existing
            });
            assert_eq!(submitted, [shape], "{label}");
        }
    }

    #[test]
    fn a_key_built_for_a_scope_reads_back_as_that_scope_and_name() {
        for scope in AliasScope::ALL {
            for name in ["Alice", "Зірка", "user_42"] {
                let key = AliasKey::parse(&AliasKey::new(scope.kind(), name).to_stored());

                assert_eq!(
                    (alias_key_scope(&key), key.handle.as_str()),
                    (scope, name),
                    "{scope:?} {name:?}"
                );
            }
        }
    }

    #[test]
    fn a_key_with_an_unknown_prefix_reads_back_as_a_bare_name_on_any_platform() {
        for stored in ["discord:Alice", ":Alice", "Twitch:Alice", "Mr: X"] {
            let key = AliasKey::parse(stored);

            assert_eq!(
                (alias_key_scope(&key), key.handle.as_str()),
                (AliasScope::Any, stored),
                "{stored:?}"
            );
        }
    }
}
