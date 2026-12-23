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

use crate::form_kit::amount_scale::AmountScale;

use crate::form_kit::option_choices::ChoiceOption;
use forge_types::Variant;
use gpui::{App, Context, Entity, Pixels, Rems, Subscription, Window, px};

mod choices;
mod collect;
mod fold;
mod render;

pub(crate) use choices::{
    CollectionChoices, choice_entries, dependent_options, dependent_options_key,
    resolve_dependent_choices,
};
pub(crate) use collect::{
    CollectedValues, GateStates, collect_field_values, field_entries, gated_field_values,
};
use fold::settle_integer_input;
pub(crate) use fold::{flag_integer_input, flag_variable_input, fold_config_field, read_text};
pub(crate) use render::{
    SwatchTile, config_label_cell, render_config_control, render_config_row, swatch_row,
    swatch_tile,
};

const FILL_KEY_W: Rems = design_rems(110.0);
const FILL_KEY_FS: Rems = FONT_META;
pub(crate) const FILL_VAL_FS: Rems = FONT_LABEL;
const FILL_ROW_PAD_V: Pixels = px(8.0);
const FILL_ROW_PAD_H: Pixels = px(12.0);

const SLIDER_READOUT_W: Rems = design_rems(34.0);

const SWATCH_SIZE: Rems = design_rems(22.0);
const SWATCH_RADIUS: Rems = radius(Radius::Sm);
const SWATCH_RING: Pixels = px(2.0);

pub(crate) const CHOICE_PAD_V: Rems = design_rems(6.0);
pub(crate) const CHOICE_PAD_H: Pixels = px(9.0);
pub(crate) const CHOICE_GLYPH: Rems = design_rems(12.0);

pub(crate) const INTEGER_PLACEHOLDER: &str = "0";
const VAR_PLACEHOLDER: &str = "%result%";

const CODE_FIELD_ROWS: RangeInclusive<usize> = 2..=12;
const AREA_FIELD_H: Rems = design_rems(150.0);

type FieldConfig = BTreeMap<String, Variant>;

#[derive(PartialEq)]
pub(crate) enum InputFlavor {
    Text,
    Integer(RangeInclusive<i64>),
    OneBased(i64),
    File,
    DateTime,
    VariableName,
}

impl InputFlavor {
    pub(crate) fn shown_bounds(&self) -> Option<RangeInclusive<i64>> {
        match self {
            Self::Integer(range) => Some(range.clone()),
            Self::OneBased(count) => Some(1..=*count),
            Self::Text | Self::File | Self::DateTime | Self::VariableName => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum EntryPolicy {
    Inline,
    OnSubmit,
}

#[derive(Clone, Copy)]
pub(crate) struct FieldCapabilities<'a> {
    choices: ChoiceSupport<'a>,
    entry: EntryPolicy,
    text_areas: bool,
    sliders: bool,
    swatches: bool,
    output_name_keys: &'a [String],
}

impl<'a> FieldCapabilities<'a> {
    pub(crate) fn inline(choices: ChoiceSupport<'a>) -> Self {
        Self {
            choices,
            entry: EntryPolicy::Inline,
            text_areas: false,
            sliders: true,
            swatches: true,
            output_name_keys: &[],
        }
    }

    pub(crate) fn on_submit(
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

pub(crate) enum ConfigField {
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

pub(crate) struct ChoiceDependency {
    pub(crate) options_prefix: String,
    pub(crate) depends_on: String,
}

impl ConfigField {
    pub(crate) fn key(&self) -> &str {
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

    pub(crate) fn gate(&self) -> Option<&String> {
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

    pub(crate) fn stored_keys(&self) -> Vec<&str> {
        match self {
            Self::UnitAmount { key, scale, .. } => scale.stored_keys(key),
            Self::Hint { .. } => Vec::new(),
            other => vec![other.key()],
        }
    }

    pub(crate) fn accepts_variables(&self) -> bool {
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

    pub(crate) fn flag_unit_amount_bound(&self, cx: &mut App) -> bool {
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

pub(crate) struct ChoiceDropdown<V: 'static> {
    pub(crate) open: ChoiceOpener<V>,
    pub(crate) close: ChoiceCloser<V>,
    pub(crate) active: Option<(String, Entity<Picker>)>,
}

#[derive(Clone, Copy)]
pub(crate) enum ChoiceSupport<'a> {
    Text,
    Picker(&'a HashMap<String, Vec<ChoiceOption>>),
}

pub(crate) struct ConfigFieldHandlers<V: 'static> {
    pub(crate) toggle: fn(&mut V, String, &mut Context<V>),
    pub(crate) slide: fn(&mut V, String, i64, &mut Context<V>),
    pub(crate) pick: fn(&mut V, String, String, &mut Context<V>),
    pub(crate) choice: Option<ChoiceDropdown<V>>,
}

pub(crate) fn sparse_overrides(default: &FieldConfig, buffer: &FieldConfig) -> FieldConfig {
    buffer
        .iter()
        .filter(|(k, v)| default.get(*k) != Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub(crate) struct FoldContext<'a, V: 'static> {
    pub(crate) kind_id: &'a str,
    pub(crate) config: &'a FieldConfig,
    pub(crate) defaults: &'a FieldConfig,
    pub(crate) palette: &'a ForgePalette,
    pub(crate) capabilities: FieldCapabilities<'a>,
    pub(crate) on_committed: ConfigCommitHandler<V>,
}

pub(crate) fn toggle_bool_field(fields: &mut [ConfigField], key: &str) {
    for field in fields {
        if let ConfigField::Bool { key: k, value, .. } = field
            && k == key
        {
            *value = !*value;
        }
    }
}

pub(crate) fn set_slide_field(fields: &mut [ConfigField], key: &str, next: i64) {
    for field in fields {
        if let ConfigField::Slide { key: k, value, .. } = field
            && k == key
        {
            *value = next;
        }
    }
}

pub(crate) fn set_picked_value(fields: &mut [ConfigField], key: &str, value: &str, cx: &mut App) {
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
