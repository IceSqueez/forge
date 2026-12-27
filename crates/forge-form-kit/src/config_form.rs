use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::design_rems;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::rc::Rc;

use forge_components::{
    CodeEditor, ForgePalette, InputEvent, Picker, Radius, TextArea, TextInput, radius,
};
use forge_registry::{CodeKind, CodeLanguage};

use crate::amount_scale::AmountScale;

use crate::option_choices::ChoiceOption;
use forge_types::Variant;
use gpui::{App, Context, Entity, Pixels, Rems, Subscription, Window, px};

mod choices;
mod collect;
mod fold;
mod render;

pub use choices::{
    CollectionChoices, choice_entries, dependent_options, dependent_options_key,
    resolve_dependent_choices,
};
pub use collect::{
    CollectedValues, GateStates, collect_field_values, field_entries, gated_field_values,
};
use fold::settle_integer_input;
pub use fold::{flag_integer_input, flag_variable_input, fold_config_field, read_text};
pub(crate) use render::render_config_row;
pub use render::{SwatchTile, config_label_cell, render_config_control, swatch_row, swatch_tile};

const FILL_KEY_W: Rems = design_rems(110.0);
const FILL_KEY_FS: Rems = FONT_META;
pub const FILL_VAL_FS: Rems = FONT_LABEL;
const FILL_ROW_PAD_V: Pixels = px(8.0);
const FILL_ROW_PAD_H: Pixels = px(12.0);

const SLIDER_READOUT_W: Rems = design_rems(34.0);

const SWATCH_SIZE: Rems = design_rems(22.0);
const SWATCH_RADIUS: Rems = radius(Radius::Sm);
const SWATCH_RING: Pixels = px(2.0);

pub(crate) const CHOICE_PAD_V: Rems = design_rems(6.0);
pub(crate) const CHOICE_PAD_H: Pixels = px(9.0);
pub(crate) const CHOICE_GLYPH: Rems = design_rems(12.0);

pub const INTEGER_PLACEHOLDER: &str = "0";
const VAR_PLACEHOLDER: &str = "%result%";

const CODE_FIELD_ROWS: RangeInclusive<usize> = 2..=12;
const AREA_FIELD_H: Rems = design_rems(150.0);

type FieldConfig = BTreeMap<String, Variant>;

#[derive(PartialEq)]
pub enum InputFlavor {
    Text,
    Integer(RangeInclusive<i64>),
    OneBased(i64),
    File,
    DateTime,
    VariableName,
}

impl InputFlavor {
    pub fn shown_bounds(&self) -> Option<RangeInclusive<i64>> {
        match self {
            Self::Integer(range) => Some(range.clone()),
            Self::OneBased(count) => Some(1..=*count),
            Self::Text | Self::File | Self::DateTime | Self::VariableName => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum EntryPolicy {
    Inline,
    OnSubmit,
}

#[derive(Clone, Copy)]
pub struct FieldCapabilities<'a> {
    choices: ChoiceSupport<'a>,
    entry: EntryPolicy,
    text_areas: bool,
    sliders: bool,
    swatches: bool,
    output_name_keys: &'a [String],
}

impl<'a> FieldCapabilities<'a> {
    pub fn inline(choices: ChoiceSupport<'a>) -> Self {
        Self {
            choices,
            entry: EntryPolicy::Inline,
            text_areas: false,
            sliders: true,
            swatches: true,
            output_name_keys: &[],
        }
    }

    pub fn on_submit(
        options: &'a HashMap<String, Vec<ChoiceOption>>,
        output_name_keys: &'a [String],
    ) -> Self {
        Self {
            choices: ChoiceSupport::Picker(options),
            entry: EntryPolicy::OnSubmit,
            text_areas: true,
            sliders: false,
            swatches: false,
            output_name_keys,
        }
    }
}

pub enum ConfigField {
    Input {
        key: String,
        flavor: InputFlavor,
        optional: bool,
        gate: Option<String>,
        input: Entity<TextInput>,
        _sub: Option<Subscription>,
    },
    Area {
        key: String,
        gate: Option<String>,
        area: Entity<TextArea>,
    },
    Code {
        key: String,
        gate: Option<String>,
        language: CodeLanguage,
        kind: CodeKind,
        editor: Entity<CodeEditor>,
        _sub: Option<Subscription>,
    },
    Bool {
        key: String,
        gate: Option<String>,
        value: bool,
        presence_gate: bool,
    },
    Slide {
        key: String,
        gate: Option<String>,
        min: i64,
        max: i64,
        unit: &'static str,
        value: i64,
    },
    Swatch {
        key: String,
        gate: Option<String>,
        options: Vec<(String, gpui::Rgba)>,
        selected: String,
    },
    Choice {
        key: String,
        gate: Option<String>,
        options: Vec<ChoiceOption>,
        options_key: Option<String>,
        selected: String,
        dependency: Option<ChoiceDependency>,
    },
    UnitAmount {
        key: String,
        unit_picker_key: String,
        gate: Option<String>,
        scale: AmountScale,
        units: Vec<ChoiceOption>,
        unit: String,
        live_range: Rc<Cell<(i64, i64)>>,
        policy: EntryPolicy,
        input: Entity<TextInput>,
        _sub: Subscription,
    },
    Hint {
        key: String,
    },
}

pub struct ChoiceDependency {
    pub options_prefix: String,
    pub depends_on: String,
}

impl ConfigField {
    pub fn key(&self) -> &str {
        match self {
            Self::Input { key, .. }
            | Self::Area { key, .. }
            | Self::Code { key, .. }
            | Self::Bool { key, .. }
            | Self::Slide { key, .. }
            | Self::Swatch { key, .. }
            | Self::Choice { key, .. }
            | Self::UnitAmount { key, .. }
            | Self::Hint { key } => key,
        }
    }

    pub fn gate(&self) -> Option<&String> {
        match self {
            Self::Input { gate, .. }
            | Self::Area { gate, .. }
            | Self::Code { gate, .. }
            | Self::Bool { gate, .. }
            | Self::Slide { gate, .. }
            | Self::Swatch { gate, .. }
            | Self::Choice { gate, .. }
            | Self::UnitAmount { gate, .. } => gate.as_ref(),
            Self::Hint { .. } => None,
        }
    }

    pub fn stored_keys(&self) -> Vec<&str> {
        match self {
            Self::UnitAmount { key, scale, .. } => scale.stored_keys(key),
            Self::Hint { .. } => Vec::new(),
            other => vec![other.key()],
        }
    }

    pub fn accepts_variables(&self) -> bool {
        match self {
            Self::Input { flavor, .. } => *flavor == InputFlavor::Text,
            Self::Area { .. }
            | Self::Code {
                kind: CodeKind::Expression,
                ..
            } => true,
            _ => false,
        }
    }

    pub fn flag_unit_amount_bound(&self, cx: &mut App) -> bool {
        let Self::UnitAmount {
            live_range, input, ..
        } = self
        else {
            return false;
        };
        let (min, max) = live_range.get();
        flag_integer_input(input, &(min..=max), cx)
    }
}

type ConfigCommitHandler<V> = fn(&mut V, &InputEvent, &mut Context<V>);

type ChoiceOpener<V> = fn(&mut V, String, &mut Window, &mut Context<V>);

type ChoiceCloser<V> = fn(&mut V, &mut Context<V>);

pub struct ChoiceDropdown<V: 'static> {
    pub open: ChoiceOpener<V>,
    pub close: ChoiceCloser<V>,
    pub active: Option<(String, Entity<Picker>)>,
}

#[derive(Clone, Copy)]
pub enum ChoiceSupport<'a> {
    Text,
    Picker(&'a HashMap<String, Vec<ChoiceOption>>),
}

pub struct ConfigFieldHandlers<V: 'static> {
    pub toggle: fn(&mut V, String, &mut Context<V>),
    pub slide: fn(&mut V, String, i64, &mut Context<V>),
    pub pick: fn(&mut V, String, String, &mut Context<V>),
    pub choice: Option<ChoiceDropdown<V>>,
}

pub fn sparse_overrides(default: &FieldConfig, buffer: &FieldConfig) -> FieldConfig {
    buffer
        .iter()
        .filter(|(k, v)| default.get(*k) != Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub struct FoldContext<'a, V: 'static> {
    pub kind_id: &'a str,
    pub config: &'a FieldConfig,
    pub defaults: &'a FieldConfig,
    pub palette: &'a ForgePalette,
    pub capabilities: FieldCapabilities<'a>,
    pub on_committed: ConfigCommitHandler<V>,
}

pub fn toggle_bool_field(fields: &mut [ConfigField], key: &str) {
    for field in fields {
        if let ConfigField::Bool { key: k, value, .. } = field
            && k == key
        {
            *value = !*value;
        }
    }
}

pub fn set_slide_field(fields: &mut [ConfigField], key: &str, next: i64) {
    for field in fields {
        if let ConfigField::Slide { key: k, value, .. } = field
            && k == key
        {
            *value = next;
        }
    }
}

pub fn set_picked_value(fields: &mut [ConfigField], key: &str, value: &str, cx: &mut App) {
    for field in fields {
        match field {
            ConfigField::Swatch {
                key: k, selected, ..
            }
            | ConfigField::Choice {
                key: k, selected, ..
            } if k == key => value.clone_into(selected),
            ConfigField::UnitAmount {
                unit_picker_key,
                scale,
                unit,
                live_range,
                policy,
                input,
                ..
            } if unit_picker_key == key => {
                let typed = input.read(cx).content().to_owned();
                if let Some(converted) = scale.amount_after_unit_switch(&typed, unit, value) {
                    input.update(cx, |input, cx| input.set_content(converted, cx));
                }
                value.clone_into(unit);
                let range = scale.range_for(unit);
                live_range.set((*range.start(), *range.end()));
                if *policy == EntryPolicy::Inline {
                    let content = input.read(cx).content().to_owned();
                    settle_integer_input(input, &content, &range, cx);
                } else {
                    flag_integer_input(input, &range, cx);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fold::clamped_integer_text;
    use super::*;
    use crate::option_choices::ChoiceOptions;
    use forge_registry::DONATION_PROVIDER_OPTIONS_KEY;
    use forge_registry::{FormField, UnitAmountBounds};
    use gpui::prelude::*;
    use rstest::rstest;

    fn config(entries: &[(&str, Variant)]) -> FieldConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn options_map(entries: &[(&str, &[(&str, &str)])]) -> HashMap<String, Vec<ChoiceOption>> {
        entries
            .iter()
            .map(|(key, options)| {
                (
                    (*key).to_owned(),
                    options
                        .iter()
                        .map(|(value, label)| ChoiceOption::new(*value, *label))
                        .collect(),
                )
            })
            .collect()
    }

    fn voice_options() -> HashMap<String, Vec<ChoiceOption>> {
        options_map(&[
            ("tts.voices", &[("bare", "Bare prefix")]),
            ("tts.voices.", &[("empty-engine", "Empty engine")]),
            ("tts.voicespiper", &[("glued", "Glued key")]),
            ("tts.voices.piper", &[("amy", "Amy"), ("alan", "Alan")]),
            ("tts.voices.azure", &[("aria", "Aria")]),
        ])
    }

    fn choice(key: &str, selected: &str, depends_on: Option<&str>) -> ConfigField {
        ConfigField::Choice {
            key: key.to_owned(),
            gate: None,
            options: Vec::new(),
            options_key: None,
            selected: selected.to_owned(),
            dependency: depends_on.map(|depends_on| ChoiceDependency {
                options_prefix: "tts.voices".to_owned(),
                depends_on: depends_on.to_owned(),
            }),
        }
    }

    fn offered_values(field: &ConfigField) -> Vec<String> {
        match field {
            ConfigField::Choice { options, .. } => {
                options.iter().map(|option| option.value.clone()).collect()
            }
            _ => panic!("expected a choice field"),
        }
    }

    fn selected_value(field: &ConfigField) -> String {
        match field {
            ConfigField::Choice { selected, .. } => selected.clone(),
            _ => panic!("expected a choice field"),
        }
    }

    fn set_selected(field: &mut ConfigField, value: &str) {
        match field {
            ConfigField::Choice { selected, .. } => value.clone_into(selected),
            _ => panic!("expected a choice field"),
        }
    }

    const NOTE_KEY: &str = "note";
    const SEEDED: i64 = 9;

    struct Host;

    fn ignore_commit(_: &mut Host, _: &InputEvent, _: &mut Context<Host>) {}

    fn integer_spec(key: &'static str) -> FormField {
        FormField::Integer {
            key,
            label: "Note",
            min: 0,
            max: 127,
        }
    }

    fn optional_integer_spec(key: &'static str) -> FormField {
        FormField::Optional {
            key,
            label: "Note",
            inner: Box::new(integer_spec(key)),
        }
    }

    fn build(
        cx: &mut gpui::TestAppContext,
        spec: &FormField,
        defaults: &FieldConfig,
        config: &FieldConfig,
        typed: &str,
    ) -> (gpui::Entity<Host>, Vec<ConfigField>) {
        let (host, fields) = fold_untouched(cx, spec, defaults, config);
        host.update(cx, |_, cx| {
            for field in &fields {
                if let ConfigField::Input { input, .. } = field {
                    input.update(cx, |field, cx| field.set_content(typed.to_owned(), cx));
                }
            }
        });
        (host, fields)
    }

    fn fold_untouched(
        cx: &mut gpui::TestAppContext,
        spec: &FormField,
        defaults: &FieldConfig,
        config: &FieldConfig,
    ) -> (gpui::Entity<Host>, Vec<ConfigField>) {
        let host = cx.update(|cx| cx.new(|_| Host));
        let fields = host.update(cx, |_, cx| {
            let palette = forge_components::ThemeId::ForgeDefault.palette();
            let ctx = FoldContext {
                kind_id: "",
                config,
                defaults,
                palette: &palette,
                capabilities: FieldCapabilities::inline(ChoiceSupport::Text),
                on_committed: ignore_commit as ConfigCommitHandler<Host>,
            };
            let mut fields = Vec::new();
            fold_config_field(spec, None, &ctx, &mut fields, cx);
            fields
        });
        (host, fields)
    }

    fn collected(
        cx: &mut gpui::TestAppContext,
        fields: &[ConfigField],
        seed: &FieldConfig,
    ) -> FieldConfig {
        let mut buffer = seed.clone();
        cx.update(|cx| collect_field_values(fields, &mut buffer, cx));
        buffer
    }

    const DEVICE_KEY: &str = "device";
    const NOTE_GATE: &str = "use_note";

    fn optional_text_spec(key: &'static str) -> FormField {
        FormField::Optional {
            key,
            label: "Device",
            inner: Box::new(FormField::Text {
                key,
                label: "Device",
                placeholder: "",
            }),
        }
    }

    const COOLDOWN_KEY: &str = "cooldown_seconds";

    fn optional_duration_spec() -> FormField {
        FormField::Optional {
            key: COOLDOWN_KEY,
            label: "Cooldown",
            inner: Box::new(FormField::Duration {
                key: COOLDOWN_KEY,
                label: "Cooldown",
                bounds: forge_registry::DurationBounds::in_seconds(0, i64::MAX),
            }),
        }
    }

    fn same_key_amount_spec() -> FormField {
        FormField::Optional {
            key: AMOUNT_KEY,
            label: "Amount",
            inner: Box::new(unit_amount_spec()),
        }
    }

    fn toggle_of(fields: &[ConfigField], key: &str) -> bool {
        fields
            .iter()
            .find_map(|field| match field {
                ConfigField::Bool { key: k, value, .. } if k == key => Some(*value),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an optional builds its toggle"))
    }

    fn flip_toggle(fields: &mut [ConfigField], key: &str) {
        for field in fields {
            if let ConfigField::Bool { key: k, value, .. } = field
                && k == key
            {
                *value = !*value;
            }
        }
    }

    fn dynamic_select(options_key: &'static str) -> FormField {
        FormField::DynamicSelect {
            key: "target",
            label: "Target",
            options_key,
        }
    }

    const CODE_KEY: &str = "body";
    const CODE_GATE: &str = "use_body";
    const RHAI_BODY: &str = "let n = 1;\r\nif n > 0 {\n\tprint(\"привіт 🚀\");\n}\n";
    const JSON_BODY: &str = "{\n  \"items\": [1, 2.5, null],\n  \"name\": \"ü\"\n}";

    fn code_spec(language: CodeLanguage) -> FormField {
        FormField::Code {
            key: CODE_KEY,
            label: "Body",
            language,
            kind: CodeKind::Script,
        }
    }

    fn code_editor_of(fields: &[ConfigField]) -> Entity<CodeEditor> {
        match fields {
            [ConfigField::Code { editor, .. }] => editor.clone(),
            _ => panic!("expected a single code field"),
        }
    }

    struct CommitLog(Vec<String>);

    fn log_commit(log: &mut CommitLog, event: &InputEvent, _: &mut Context<CommitLog>) {
        let label = match event {
            InputEvent::Changed(_) => "changed",
            InputEvent::Submitted(_) => "submitted",
            InputEvent::Blurred(_) => "blurred",
            InputEvent::Cancelled => "cancelled",
        };
        log.0.push(label.to_owned());
    }

    const AMOUNT_KEY: &str = "amount";
    const AMOUNT_UNIT_KEY: &str = "amount_unit";
    const AMOUNT_GATE: &str = "use_amount";
    const AMOUNT_BOUNDS: UnitAmountBounds = UnitAmountBounds {
        min: 1,
        max_base_units: 120,
        units: &[
            forge_registry::AmountUnit {
                value: "seconds",
                base_units: 1,
            },
            forge_registry::AmountUnit {
                value: "minutes",
                base_units: 60,
            },
        ],
    };

    fn unit_amount_spec() -> FormField {
        FormField::UnitAmount {
            key: AMOUNT_KEY,
            label: "Amount",
            unit_key: AMOUNT_UNIT_KEY,
            bounds: AMOUNT_BOUNDS,
        }
    }

    fn stored_unit(unit: Option<&str>) -> FieldConfig {
        unit.map(|unit| (AMOUNT_UNIT_KEY.to_owned(), Variant::String(unit.to_owned())))
            .into_iter()
            .collect()
    }

    fn amount_input(fields: &[ConfigField]) -> Entity<TextInput> {
        fields
            .iter()
            .find_map(|field| match field {
                ConfigField::UnitAmount { input, .. } => Some(input.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a unit amount spec builds a unit amount field"))
    }

    fn type_amount(cx: &mut gpui::TestAppContext, fields: &[ConfigField], typed: &str) {
        amount_input(fields).update(cx, |input, cx| input.set_content(typed.to_owned(), cx));
    }

    fn shown_amount(cx: &mut gpui::TestAppContext, fields: &[ConfigField]) -> String {
        amount_input(fields).read_with(cx, |input, _| input.content().to_owned())
    }

    const DURATION_KEY: &str = "timeout_ms";

    fn duration_spec(min_ms: i64, max_ms: i64) -> FormField {
        FormField::Duration {
            key: DURATION_KEY,
            label: "Timeout",
            bounds: forge_registry::DurationBounds::in_millis(min_ms, max_ms),
        }
    }

    fn duration_unit_picker() -> String {
        AmountScale::of(&duration_spec(100, 600_000))
            .map(|scale| scale.unit_picker_key(DURATION_KEY))
            .unwrap_or_else(|| panic!("a duration spec has an amount scale"))
    }

    fn stored_millis(millis: i64) -> FieldConfig {
        config(&[(DURATION_KEY, Variant::Int(millis))])
    }

    const TIMER_INTERVAL_KEY: &str = "interval_minutes";

    fn timer_interval_spec() -> FormField {
        use forge_registry::TriggerKindDescriptor;
        forge_engine::TimerTickDescriptor
            .config_fields()
            .into_iter()
            .find(|field| field.key() == TIMER_INTERVAL_KEY)
            .unwrap_or_else(|| panic!("the timer trigger declares an interval field"))
    }

    fn timer_interval_unit_picker() -> String {
        AmountScale::of(&timer_interval_spec())
            .map(|scale| scale.unit_picker_key(TIMER_INTERVAL_KEY))
            .unwrap_or_else(|| panic!("the timer interval has an amount scale"))
    }

    const CHANNEL_KEY: &str = "channel";
    const CHANNELS: i64 = 16;

    fn channel_spec() -> FormField {
        FormField::OneBasedInteger {
            key: CHANNEL_KEY,
            label: "Channel",
            count: CHANNELS,
        }
    }

    fn optional_channel_spec() -> FormField {
        FormField::Optional {
            key: CHANNEL_KEY,
            label: "Channel",
            inner: Box::new(channel_spec()),
        }
    }

    fn input_text(cx: &mut gpui::TestAppContext, fields: &[ConfigField]) -> Option<String> {
        cx.update(|cx| {
            fields.iter().find_map(|field| match field {
                ConfigField::Input { input, .. } => Some(input.read(cx).content().to_owned()),
                _ => None,
            })
        })
    }

    fn single_cx() -> gpui::TestAppContext {
        gpui::TestAppContext::single()
    }

    mod sparse_overrides {
        use super::*;

        #[test]
        fn keeps_only_values_moved_away_from_kind_default() {
            let default = config(&[
                ("accent", Variant::String("mauve".into())),
                ("duration", Variant::Int(5)),
                ("sticky", Variant::Bool(false)),
            ]);
            let buffer = config(&[
                ("accent", Variant::String("mauve".into())),
                ("duration", Variant::Int(9)),
                ("sticky", Variant::Bool(false)),
                ("headline", Variant::String("%user%".into())),
            ]);

            assert_eq!(
                sparse_overrides(&default, &buffer),
                config(&[
                    ("duration", Variant::Int(9)),
                    ("headline", Variant::String("%user%".into())),
                ])
            );
        }

        #[test]
        fn keeps_value_stored_under_other_type_than_default() {
            let default = config(&[("duration", Variant::Int(5))]);
            let buffer = config(&[("duration", Variant::String("5".into()))]);

            assert_eq!(sparse_overrides(&default, &buffer), buffer);
        }

        #[test]
        fn writes_no_default_buffer_never_mentions() {
            let default = config(&[
                ("accent", Variant::String("mauve".into())),
                ("duration", Variant::Int(5)),
            ]);

            assert!(sparse_overrides(&default, &FieldConfig::new()).is_empty());
        }
    }

    mod dependent_options {
        use super::*;

        #[test]
        fn reads_list_under_prefix_dot_sibling() {
            assert_eq!(
                dependent_options(&voice_options(), "tts.voices", "piper"),
                vec![
                    ChoiceOption::new("amy", "Amy"),
                    ChoiceOption::new("alan", "Alan"),
                ]
            );
        }

        #[rstest]
        #[case::empty_sibling("")]
        #[case::unknown_engine("espeak")]
        fn stays_empty_while_sibling_names_nothing_known(#[case] sibling: &str) {
            assert!(dependent_options(&voice_options(), "tts.voices", sibling).is_empty());
        }
    }

    mod resolve_dependent_choices {
        use super::*;

        #[gpui::test]
        fn offers_list_of_current_sibling(cx: &mut gpui::TestAppContext) {
            let mut fields = vec![
                choice("engine_id", "piper", None),
                choice("voice_id", "", Some("engine_id")),
            ];

            cx.update(|cx| resolve_dependent_choices(&mut fields, &voice_options(), cx));

            assert_eq!(offered_values(&fields[1]), ["amy", "alan"]);
        }

        #[gpui::test]
        fn reoffers_list_when_sibling_moves(cx: &mut gpui::TestAppContext) {
            let map = voice_options();
            let mut fields = vec![
                choice("engine_id", "piper", None),
                choice("voice_id", "", Some("engine_id")),
            ];
            cx.update(|cx| resolve_dependent_choices(&mut fields, &map, cx));

            set_selected(&mut fields[0], "azure");
            cx.update(|cx| resolve_dependent_choices(&mut fields, &map, cx));

            assert_eq!(offered_values(&fields[1]), ["aria"]);
        }

        #[gpui::test]
        fn leaves_selection_new_sibling_no_longer_offers(cx: &mut gpui::TestAppContext) {
            let mut fields = vec![
                choice("engine_id", "azure", None),
                choice("voice_id", "amy", Some("engine_id")),
            ];

            cx.update(|cx| resolve_dependent_choices(&mut fields, &voice_options(), cx));

            assert_eq!(selected_value(&fields[1]), "amy");
        }
    }

    mod collect {
        use super::*;

        #[gpui::test]
        fn cleared_choice_erases_stored_value(cx: &mut gpui::TestAppContext) {
            let seeded = config(&[("sound", Variant::String("clip:01J9P4S2M7".into()))]);

            assert_eq!(
                collected(cx, &[choice("sound", "", None)], &seeded),
                config(&[("sound", Variant::String(String::new()))])
            );
        }

        #[gpui::test]
        fn cleared_swatch_keeps_stored_value(cx: &mut gpui::TestAppContext) {
            let seeded = config(&[("accent", Variant::String("mauve".into()))]);
            let cleared = [ConfigField::Swatch {
                key: "accent".to_owned(),
                gate: None,
                options: Vec::new(),
                selected: String::new(),
            }];

            assert_eq!(collected(cx, &cleared, &seeded), seeded);
        }

        #[gpui::test]
        fn emptied_number_leaves_other_keys_standing(cx: &mut gpui::TestAppContext) {
            let seeded = config(&[
                (NOTE_KEY, Variant::Int(SEEDED)),
                ("device", Variant::String("Launchkey".into())),
            ]);
            let (_host, fields) = build(
                cx,
                &integer_spec(NOTE_KEY),
                &FieldConfig::new(),
                &seeded,
                "",
            );

            assert_eq!(
                collected(cx, &fields, &seeded),
                config(&[("device", Variant::String("Launchkey".into()))])
            );
        }

        #[gpui::test]
        fn stored_raw_reward_id_survives_reload(cx: &mut gpui::TestAppContext) {
            let stored = config(&[("target", Variant::String("%reward.id%".into()))]);
            let (_host, fields) = build(
                cx,
                &dynamic_select("collections.twitch.rewards.manageable"),
                &FieldConfig::new(),
                &stored,
                "",
            );

            assert_eq!(collected(cx, &fields, &FieldConfig::new()), stored);
        }
    }

    mod integer_field {
        use super::*;

        type Leave = fn(gpui::SharedString) -> InputEvent;

        fn saved_note(declared_default: bool, typed: &str) -> Option<Variant> {
            let mut cx = single_cx();
            let cx = &mut cx;
            let defaults = if declared_default {
                config(&[(NOTE_KEY, Variant::Int(0))])
            } else {
                FieldConfig::new()
            };
            let seeded = config(&[(NOTE_KEY, Variant::Int(SEEDED))]);
            let (_host, fields) = build(cx, &integer_spec(NOTE_KEY), &defaults, &seeded, typed);
            collected(cx, &fields, &seeded).get(NOTE_KEY).cloned()
        }

        #[rstest]
        #[case::optional_number(false, "48", Some(Variant::Int(48)))]
        #[case::optional_empty(false, "", None)]
        #[case::optional_blank(false, "   ", None)]
        #[case::optional_text_keeps_stored(false, "abc", Some(Variant::Int(SEEDED)))]
        #[case::optional_fraction_keeps_stored(false, "4.5", Some(Variant::Int(SEEDED)))]
        #[case::defaulted_number(true, "48", Some(Variant::Int(48)))]
        #[case::defaulted_empty_keeps_stored(true, "", Some(Variant::Int(SEEDED)))]
        #[case::defaulted_text_keeps_stored(true, "abc", Some(Variant::Int(SEEDED)))]
        fn saves_only_parsed_number(
            #[case] declared_default: bool,
            #[case] typed: &str,
            #[case] expected: Option<Variant>,
        ) {
            assert_eq!(saved_note(declared_default, typed), expected);
        }

        #[rstest]
        #[case::over_max("128", 127)]
        #[case::under_min("-1", 0)]
        #[case::in_range("126", 126)]
        fn saves_number_clamped_into_bounds(#[case] typed: &str, #[case] expected: i64) {
            assert_eq!(saved_note(false, typed), Some(Variant::Int(expected)));
        }

        #[gpui::test]
        fn saves_number_when_min_above_max(cx: &mut gpui::TestAppContext) {
            let inverted = FormField::Integer {
                key: NOTE_KEY,
                label: "Note",
                min: 10,
                max: 5,
            };
            let (_host, fields) =
                build(cx, &inverted, &FieldConfig::new(), &FieldConfig::new(), "7");

            assert!(matches!(
                collected(cx, &fields, &FieldConfig::new()).get(NOTE_KEY),
                Some(Variant::Int(_))
            ));
        }

        #[rstest]
        #[case::over_max_submitted("500", "127", InputEvent::Submitted as Leave)]
        #[case::over_max_blurred("500", "127", InputEvent::Blurred as Leave)]
        #[case::under_min_submitted("-3", "0", InputEvent::Submitted as Leave)]
        #[case::under_min_blurred("-3", "0", InputEvent::Blurred as Leave)]
        #[case::in_range_submitted("42", "42", InputEvent::Submitted as Leave)]
        #[case::in_range_blurred("42", "42", InputEvent::Blurred as Leave)]
        #[case::text_submitted("abc", "abc", InputEvent::Submitted as Leave)]
        #[case::text_blurred("abc", "abc", InputEvent::Blurred as Leave)]
        fn leaving_snaps_text_to_bound(
            #[case] typed: &str,
            #[case] shown: &str,
            #[case] leave: Leave,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let (_host, fields) = build(
                cx,
                &integer_spec(NOTE_KEY),
                &FieldConfig::new(),
                &FieldConfig::new(),
                typed,
            );
            let ConfigField::Input { input, .. } = &fields[0] else {
                panic!("an integer spec builds an input field");
            };

            input.update(cx, |_, cx| cx.emit(leave(typed.into())));
            cx.run_until_parked();

            assert_eq!(
                input.read_with(cx, |field, _| field.content().to_owned()),
                shown
            );
        }
    }

    mod clamped_integer_text {
        use super::*;

        #[rstest]
        #[case::over_max("128", "127")]
        #[case::under_min("-1", "0")]
        #[case::padded_over_max(" 300 ", "127")]
        fn rewrites_out_of_range_number(#[case] typed: &str, #[case] expected: &str) {
            assert_eq!(
                clamped_integer_text(typed, &(0..=127)).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::min("0")]
        #[case::max("127")]
        #[case::inside("64")]
        #[case::empty("")]
        #[case::text("abc")]
        #[case::fraction("4.5")]
        fn leaves_other_text_alone(#[case] typed: &str) {
            assert_eq!(clamped_integer_text(typed, &(0..=127)), None);
        }
    }

    mod same_key_optional {
        use super::*;

        fn untouched(spec: &FormField, stored: &FieldConfig) -> (bool, FieldConfig) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let (_host, fields) = fold_untouched(cx, spec, &FieldConfig::new(), stored);
            (
                toggle_of(&fields, spec.key()),
                collected(cx, &fields, stored),
            )
        }

        #[rstest]
        #[case::integer(optional_integer_spec(NOTE_KEY), config(&[(NOTE_KEY, Variant::Int(48))]))]
        #[case::integer_zero(optional_integer_spec(NOTE_KEY), config(&[(NOTE_KEY, Variant::Int(0))]))]
        #[case::text(
            optional_text_spec(DEVICE_KEY),
            config(&[(DEVICE_KEY, Variant::String("Launchkey".into()))])
        )]
        #[case::unit_amount(
            same_key_amount_spec(),
            config(&[
                (AMOUNT_KEY, Variant::Int(2)),
                (AMOUNT_UNIT_KEY, Variant::String("minutes".into())),
            ])
        )]
        #[case::zero_duration(optional_duration_spec(), config(&[(COOLDOWN_KEY, Variant::Int(0))]))]
        #[case::hour_duration(optional_duration_spec(), config(&[(COOLDOWN_KEY, Variant::Int(3_600))]))]
        #[case::odd_duration(optional_duration_spec(), config(&[(COOLDOWN_KEY, Variant::Int(90))]))]
        fn opens_on_keeping_stored_value_through_untouched_save(
            #[case] spec: FormField,
            #[case] stored: FieldConfig,
        ) {
            assert_eq!(untouched(&spec, &stored), (true, stored.clone()));
        }

        #[rstest]
        #[case::integer(optional_integer_spec(NOTE_KEY), vec![(NOTE_KEY, Variant::Int(48))])]
        #[case::text(
            optional_text_spec(DEVICE_KEY),
            vec![(DEVICE_KEY, Variant::String("Launchkey".into()))]
        )]
        #[case::unit_amount(
            same_key_amount_spec(),
            vec![
                (AMOUNT_KEY, Variant::Int(2)),
                (AMOUNT_UNIT_KEY, Variant::String("minutes".into())),
            ]
        )]
        #[case::duration(optional_duration_spec(), vec![(COOLDOWN_KEY, Variant::Int(3_600))])]
        fn switched_off_removes_own_keys_without_toggle(
            #[case] spec: FormField,
            #[case] gated: Vec<(&str, Variant)>,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let unrelated = (NOTE_GATE, Variant::String("kept".into()));
            let mut entries = gated;
            entries.push(unrelated.clone());
            let stored = config(&entries);
            let (_host, mut fields) = fold_untouched(cx, &spec, &FieldConfig::new(), &stored);

            flip_toggle(&mut fields, spec.key());

            assert_eq!(
                collected(cx, &fields, &stored),
                config(std::slice::from_ref(&unrelated))
            );
        }

        #[rstest]
        fn holding_toggle_opens_off_saving_without_key(
            #[values(
                optional_integer_spec(NOTE_KEY),
                optional_text_spec(DEVICE_KEY),
                optional_duration_spec()
            )]
            spec: FormField,
            #[values(true, false)] stored: bool,
        ) {
            assert_eq!(
                untouched(&spec, &config(&[(spec.key(), Variant::Bool(stored))])),
                (false, FieldConfig::new())
            );
        }
    }

    mod distinct_key_optional {
        use super::*;

        #[rstest]
        #[case::on_untouched(true, false, true)]
        #[case::off_untouched(false, false, false)]
        #[case::on_flipped_off(true, true, false)]
        #[case::off_flipped_on(false, true, true)]
        fn writes_own_toggle_keeping_inner_value(
            #[case] stored_toggle: bool,
            #[case] flipped: bool,
            #[case] saved_toggle: bool,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let spec = FormField::Optional {
                key: NOTE_GATE,
                label: "Use note",
                inner: Box::new(integer_spec(NOTE_KEY)),
            };
            let seeded = config(&[
                (NOTE_GATE, Variant::Bool(stored_toggle)),
                (NOTE_KEY, Variant::Int(48)),
            ]);
            let (_host, mut fields) = fold_untouched(cx, &spec, &FieldConfig::new(), &seeded);
            if flipped {
                flip_toggle(&mut fields, NOTE_GATE);
            }

            assert_eq!(
                collected(cx, &fields, &seeded),
                config(&[
                    (NOTE_GATE, Variant::Bool(saved_toggle)),
                    (NOTE_KEY, Variant::Int(48)),
                ])
            );
        }
    }

    mod dynamic_select {
        use super::*;

        #[rstest]
        #[case::collection("collections.twitch.rewards", true)]
        #[case::obs_list("obs.scene_names", true)]
        #[case::vtube_list("vtube.model_ids", true)]
        #[case::unknown_integration_list("acme.widget_ids", true)]
        #[case::donation_providers(DONATION_PROVIDER_OPTIONS_KEY, true)]
        #[case::action_ids("action.ids", false)]
        #[case::engines(forge_speech_types::ENGINE_OPTIONS_KEY, false)]
        #[case::voices(forge_speech_types::VOICE_OPTIONS_PREFIX, false)]
        #[case::engine_voices(forge_speech_types::ENGINE_VOICE_OPTIONS_KEY, false)]
        fn becomes_choice_only_with_options_provider(
            #[case] options_key: &'static str,
            #[case] expect_choice: bool,
        ) {
            let mut cx = single_cx();
            let (_host, fields) = build(
                &mut cx,
                &dynamic_select(options_key),
                &FieldConfig::new(),
                &FieldConfig::new(),
                "",
            );

            assert_eq!(
                matches!(fields.as_slice(), [ConfigField::Choice { .. }]),
                expect_choice
            );
        }
    }

    mod collection_choices {
        use super::*;

        #[test]
        fn ask_integrations_only_for_choices_they_serve() {
            let choices = CollectionChoices::for_specs(&[
                dynamic_select("acme.widget_ids"),
                dynamic_select(DONATION_PROVIDER_OPTIONS_KEY),
                dynamic_select(forge_speech_types::ENGINE_OPTIONS_KEY),
            ]);

            assert_eq!(choices.option_keys(), ["acme.widget_ids"]);
        }

        #[test]
        fn donation_service_offers_any_then_every_shipped_service() {
            use forge_registry::TriggerKindDescriptor as _;

            let specs = forge_engine::DonationReceivedDescriptor.config_fields();
            let choices = CollectionChoices::for_specs(&specs);
            let mut fields = vec![choice("provider", "", None)];

            choices.refresh(&mut fields, &ChoiceOptions::new(), Some("Any"));

            let offered = match &fields[0] {
                ConfigField::Choice { options, .. } => options.clone(),
                _ => panic!("expected a choice field"),
            };
            assert_eq!(
                offered,
                [
                    ChoiceOption::new("", "Any"),
                    ChoiceOption::new("donatello", "Donatello"),
                    ChoiceOption::new("monobank", "monobank"),
                ]
            );
        }
    }

    mod code_field {
        use super::*;

        #[rstest]
        #[case::rhai_stored(CodeLanguage::Rhai, Some(RHAI_BODY), None, RHAI_BODY)]
        #[case::json_stored(CodeLanguage::Json, Some(JSON_BODY), None, JSON_BODY)]
        #[case::nothing_stored(CodeLanguage::Rhai, None, None, "")]
        #[case::empty_stored(CodeLanguage::Json, Some(""), None, "")]
        #[case::edited(CodeLanguage::Rhai, Some(RHAI_BODY), Some("print(2);"), "print(2);")]
        #[case::edited_empty(CodeLanguage::Rhai, Some(RHAI_BODY), Some(""), "")]
        fn writes_editor_content_verbatim(
            #[case] language: CodeLanguage,
            #[case] stored: Option<&str>,
            #[case] edited: Option<&str>,
            #[case] expected: &str,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            crate::test_support::install_presentation(cx);
            let seeded: FieldConfig = stored
                .map(|body| (CODE_KEY.to_owned(), Variant::String(body.to_owned())))
                .into_iter()
                .collect();
            let (_host, fields) = build(cx, &code_spec(language), &FieldConfig::new(), &seeded, "");
            if let Some(text) = edited {
                let editor = code_editor_of(&fields);
                editor.update(cx, |editor, cx| editor.set_content(text, cx));
            }

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()).get(CODE_KEY),
                Some(&Variant::String(expected.to_owned()))
            );
        }

        #[rstest]
        #[case::gate_on(true, Some(Variant::String(RHAI_BODY.to_owned())))]
        #[case::gate_off(false, None)]
        fn gated_writes_only_while_toggle_on(
            #[case] toggle: bool,
            #[case] expected: Option<Variant>,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            crate::test_support::install_presentation(cx);
            let spec = FormField::Optional {
                key: CODE_GATE,
                label: "Use body",
                inner: Box::new(code_spec(CodeLanguage::Rhai)),
            };
            let seeded = config(&[
                (CODE_GATE, Variant::Bool(toggle)),
                (CODE_KEY, Variant::String(RHAI_BODY.to_owned())),
            ]);
            let (_host, fields) = build(cx, &spec, &FieldConfig::new(), &seeded, "");

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()).get(CODE_KEY),
                expected.as_ref()
            );
        }

        #[gpui::test]
        fn hands_only_blur_commit_to_form(cx: &mut gpui::TestAppContext) {
            crate::test_support::install_presentation(cx);
            let host = cx.update(|cx| cx.new(|_| CommitLog(Vec::new())));
            let fields = host.update(cx, |_, cx| {
                let palette = forge_components::ThemeId::ForgeDefault.palette();
                let ctx = FoldContext {
                    kind_id: "",
                    config: &FieldConfig::new(),
                    defaults: &FieldConfig::new(),
                    palette: &palette,
                    capabilities: FieldCapabilities::inline(ChoiceSupport::Text),
                    on_committed: log_commit as ConfigCommitHandler<CommitLog>,
                };
                let mut fields = Vec::new();
                fold_config_field(&code_spec(CodeLanguage::Rhai), None, &ctx, &mut fields, cx);
                fields
            });
            let editor = code_editor_of(&fields);

            editor.update(cx, |_, cx| {
                cx.emit(InputEvent::Changed("a".into()));
                cx.emit(InputEvent::Submitted("a".into()));
                cx.emit(InputEvent::Cancelled);
                cx.emit(InputEvent::Blurred("a".into()));
            });
            cx.run_until_parked();

            assert_eq!(host.read_with(cx, |log, _| log.0.clone()), ["blurred"]);
        }
    }

    mod unit_amount {
        use super::*;

        #[rstest]
        #[case::seconds_over_max(Some("seconds"), "500", "seconds", 120)]
        #[case::seconds_at_max(Some("seconds"), "120", "seconds", 120)]
        #[case::minutes_over_max(Some("minutes"), "500", "minutes", 2)]
        #[case::minutes_under_min(Some("minutes"), "0", "minutes", 1)]
        #[case::unknown_unit_falls_back(Some("weeks"), "60", "seconds", 60)]
        #[case::no_stored_unit(None, "60", "seconds", 60)]
        fn saves_unit_with_amount_clamped_into_unit_range(
            #[case] unit: Option<&str>,
            #[case] typed: &str,
            #[case] saved_unit: &str,
            #[case] saved_amount: i64,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let (_host, fields) = build(
                cx,
                &unit_amount_spec(),
                &FieldConfig::new(),
                &stored_unit(unit),
                "",
            );
            type_amount(cx, &fields, typed);

            let saved = collected(cx, &fields, &FieldConfig::new());
            assert_eq!(
                (saved.get(AMOUNT_UNIT_KEY), saved.get(AMOUNT_KEY)),
                (
                    Some(&Variant::String(saved_unit.to_owned())),
                    Some(&Variant::Int(saved_amount))
                )
            );
        }

        #[rstest]
        #[case::at_fallback_unit_max("120", false)]
        #[case::over_fallback_unit_max("121", true)]
        fn unknown_unit_bounds_amount_by_first_unit(#[case] typed: &str, #[case] flagged: bool) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let (_host, fields) = build(
                cx,
                &unit_amount_spec(),
                &FieldConfig::new(),
                &stored_unit(Some("weeks")),
                "",
            );
            type_amount(cx, &fields, typed);

            let flagged_now =
                cx.update(|cx| fields.iter().any(|field| field.flag_unit_amount_bound(cx)));

            assert_eq!(flagged_now, flagged);
        }

        #[gpui::test]
        fn larger_unit_snaps_shown_amount_into_new_range(cx: &mut gpui::TestAppContext) {
            let seeded = stored_unit(Some("seconds"));
            let (_host, mut fields) =
                build(cx, &unit_amount_spec(), &FieldConfig::new(), &seeded, "");
            type_amount(cx, &fields, "100");

            cx.update(|cx| set_picked_value(&mut fields, AMOUNT_UNIT_KEY, "minutes", cx));

            assert_eq!(shown_amount(cx, &fields), "2");
        }

        #[gpui::test]
        fn leaving_after_unit_switch_snaps_to_new_unit_bound(cx: &mut gpui::TestAppContext) {
            let seeded = stored_unit(Some("seconds"));
            let (_host, mut fields) =
                build(cx, &unit_amount_spec(), &FieldConfig::new(), &seeded, "");
            cx.update(|cx| set_picked_value(&mut fields, AMOUNT_UNIT_KEY, "minutes", cx));
            type_amount(cx, &fields, "50");

            amount_input(&fields).update(cx, |_, cx| cx.emit(InputEvent::Blurred("50".into())));
            cx.run_until_parked();

            assert_eq!(shown_amount(cx, &fields), "2");
        }

        #[gpui::test]
        fn gated_off_writes_neither_amount_nor_unit(cx: &mut gpui::TestAppContext) {
            let spec = FormField::Optional {
                key: AMOUNT_GATE,
                label: "Use amount",
                inner: Box::new(unit_amount_spec()),
            };
            let seeded = config(&[(AMOUNT_GATE, Variant::Bool(false))]);
            let (_host, fields) = build(cx, &spec, &FieldConfig::new(), &seeded, "");
            type_amount(cx, &fields, "30");

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()),
                config(&[(AMOUNT_GATE, Variant::Bool(false))])
            );
        }
    }

    mod duration {
        use super::*;

        #[rstest]
        #[case::seconds_in_range(30_000, "45", 45_000)]
        #[case::seconds_over_max(30_000, "900", 600_000)]
        #[case::seconds_under_min(30_000, "0", 1_000)]
        #[case::minutes_in_range(120_000, "3", 180_000)]
        #[case::minutes_over_max(120_000, "11", 600_000)]
        #[case::millis_under_min(500, "50", 100)]
        #[case::millis_at_max(500, "600000", 600_000)]
        fn saves_millis_clamped_into_shown_unit_range(
            #[case] stored: i64,
            #[case] typed: &str,
            #[case] saved: i64,
        ) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let (_host, fields) = build(
                cx,
                &duration_spec(100, 600_000),
                &FieldConfig::new(),
                &stored_millis(stored),
                "",
            );
            type_amount(cx, &fields, typed);

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()),
                stored_millis(saved)
            );
        }

        #[gpui::test]
        fn unedited_saves_loaded_amount(cx: &mut gpui::TestAppContext) {
            let (_host, fields) = build(
                cx,
                &duration_spec(100, 600_000),
                &FieldConfig::new(),
                &stored_millis(90_000),
                "",
            );

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()),
                stored_millis(90_000)
            );
        }

        #[gpui::test]
        fn timer_interval_switched_to_hours_shows_hours(cx: &mut gpui::TestAppContext) {
            let stored = config(&[(TIMER_INTERVAL_KEY, Variant::Int(1_440))]);
            let (_host, mut fields) =
                build(cx, &timer_interval_spec(), &FieldConfig::new(), &stored, "");

            switch_unit(
                cx,
                &mut fields,
                &timer_interval_unit_picker(),
                forge_registry::DURATION_UNIT_HOURS,
            );

            assert_eq!(shown_amount(cx, &fields), "24");
        }

        #[gpui::test]
        fn timer_interval_switched_to_hours_still_saves_minutes(cx: &mut gpui::TestAppContext) {
            let stored = config(&[(TIMER_INTERVAL_KEY, Variant::Int(1_440))]);
            let (_host, mut fields) =
                build(cx, &timer_interval_spec(), &FieldConfig::new(), &stored, "");

            switch_unit(
                cx,
                &mut fields,
                &timer_interval_unit_picker(),
                forge_registry::DURATION_UNIT_HOURS,
            );

            assert_eq!(collected(cx, &fields, &FieldConfig::new()), stored);
        }

        #[gpui::test]
        fn unit_switch_converts_shown_amount(cx: &mut gpui::TestAppContext) {
            let (_host, mut fields) = build(
                cx,
                &duration_spec(100, 600_000),
                &FieldConfig::new(),
                &stored_millis(90_000),
                "",
            );

            switch_unit(
                cx,
                &mut fields,
                &duration_unit_picker(),
                forge_registry::DURATION_UNIT_MINUTES,
            );

            assert_eq!(shown_amount(cx, &fields), "2");
        }

        #[gpui::test]
        fn unit_switch_rounding_to_zero_settles_at_new_unit_minimum(cx: &mut gpui::TestAppContext) {
            let (_host, mut fields) = build(
                cx,
                &duration_spec(100, 30_000),
                &FieldConfig::new(),
                &stored_millis(100),
                "",
            );

            switch_unit(
                cx,
                &mut fields,
                &duration_unit_picker(),
                forge_registry::DURATION_UNIT_SECONDS,
            );

            assert_eq!(shown_amount(cx, &fields), "1");
        }

        #[gpui::test]
        fn typing_after_unit_switch_saves_amount_in_new_unit(cx: &mut gpui::TestAppContext) {
            let (_host, mut fields) = build(
                cx,
                &duration_spec(100, 600_000),
                &FieldConfig::new(),
                &stored_millis(30_000),
                "",
            );
            switch_unit(
                cx,
                &mut fields,
                &duration_unit_picker(),
                forge_registry::DURATION_UNIT_MINUTES,
            );

            type_amount(cx, &fields, "2");

            assert_eq!(
                collected(cx, &fields, &FieldConfig::new()),
                stored_millis(120_000)
            );
        }
    }

    mod one_based_field {
        use super::*;

        #[gpui::test]
        fn shows_stored_value_plus_one(cx: &mut gpui::TestAppContext) {
            let seeded = config(&[(CHANNEL_KEY, Variant::Int(15))]);

            let (_host, fields) = fold_untouched(cx, &channel_spec(), &FieldConfig::new(), &seeded);

            assert_eq!(input_text(cx, &fields).as_deref(), Some("16"));
        }

        #[rstest]
        #[case::min("1", 0)]
        #[case::max("16", 15)]
        #[case::over_max("17", 15)]
        #[case::under_min("0", 0)]
        #[case::negative("-4", 0)]
        fn saves_typed_value_minus_one_inside_bounds(#[case] typed: &str, #[case] saved: i64) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let seeded = config(&[(CHANNEL_KEY, Variant::Int(SEEDED))]);

            let (_host, fields) = build(cx, &channel_spec(), &FieldConfig::new(), &seeded, typed);

            assert_eq!(
                collected(cx, &fields, &seeded).get(CHANNEL_KEY),
                Some(&Variant::Int(saved))
            );
        }

        #[rstest]
        #[case::plain(channel_spec())]
        #[case::optional(optional_channel_spec())]
        fn untouched_saves_stored_value(#[case] spec: FormField) {
            let mut cx = single_cx();
            let cx = &mut cx;
            let seeded = config(&[(CHANNEL_KEY, Variant::Int(9))]);

            let (_host, fields) = fold_untouched(cx, &spec, &FieldConfig::new(), &seeded);

            assert_eq!(collected(cx, &fields, &seeded), seeded);
        }

        #[gpui::test]
        fn blank_stores_no_value(cx: &mut gpui::TestAppContext) {
            let seeded = config(&[(CHANNEL_KEY, Variant::Int(2))]);

            let (_host, fields) = build(cx, &channel_spec(), &FieldConfig::new(), &seeded, "");

            assert_eq!(collected(cx, &fields, &seeded).get(CHANNEL_KEY), None);
        }
    }

    fn switch_unit(
        cx: &mut gpui::TestAppContext,
        fields: &mut [ConfigField],
        picker: &str,
        unit: &str,
    ) {
        cx.update(|cx| set_picked_value(fields, picker, unit, cx));
    }
}
