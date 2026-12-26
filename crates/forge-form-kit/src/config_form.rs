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
