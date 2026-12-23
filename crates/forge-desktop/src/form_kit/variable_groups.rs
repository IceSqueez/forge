use crate::form_kit::variant_kind_color::variant_kind_color;
use forge_components::{ForgePalette, VariableEntry, VariableFormat, VariableGroup, tr};
use forge_registry::{ScopeOrigin, ScopedVariable};
use forge_types::{DatePattern, NamesLanguage, PatternZone, VariantKind, datetime_to_text};
use time::OffsetDateTime;

const UK_DATETIME_PRESETS: [&str; 4] = ["d MMMM, HH:mm", "HH:mm", "dd.MM.yyyy", "d MMMM"];
const EN_DATETIME_PRESETS: [&str; 4] = ["MMMM d, HH:mm", "HH:mm", "MM/dd/yyyy", "d MMMM"];

fn datetime_presets(language: NamesLanguage) -> [&'static str; 4] {
    match language {
        NamesLanguage::Uk => UK_DATETIME_PRESETS,
        NamesLanguage::En => EN_DATETIME_PRESETS,
    }
}

fn datetime_formats(
    name: &str,
    language: NamesLanguage,
    now: OffsetDateTime,
) -> Vec<VariableFormat> {
    let plain = VariableFormat {
        pattern: None,
        preview: datetime_to_text(&now).into(),
        token: format!("%{name}%").into(),
    };
    let presets = datetime_presets(language)
        .into_iter()
        .filter_map(|pattern| {
            let parsed = DatePattern::parse(pattern).ok()?;
            Some(VariableFormat {
                pattern: Some(pattern.into()),
                preview: parsed.format(now, PatternZone::Local, language).into(),
                token: format!("%{name}:{pattern}%").into(),
            })
        });
    std::iter::once(plain).chain(presets).collect()
}

pub(crate) fn variable_groups(
    scope: &[ScopedVariable],
    language: NamesLanguage,
    now: OffsetDateTime,
    palette: &ForgePalette,
) -> Vec<VariableGroup> {
    let sections = [
        (
            tr!("actions_var_picker_group_trigger"),
            Section::AllTriggers,
        ),
        (
            tr!("actions_var_picker_group_some_triggers"),
            Section::SomeTriggers,
        ),
        (tr!("actions_var_picker_group_steps"), Section::EarlierSteps),
        (tr!("actions_var_picker_group_loop"), Section::Loop),
    ];
    sections
        .into_iter()
        .filter_map(|(title, section)| {
            let entries: Vec<VariableEntry> = scope
                .iter()
                .filter(|variable| Section::of(variable) == section)
                .map(|variable| variable_entry(variable, language, now, palette))
                .collect();
            (!entries.is_empty()).then(|| VariableGroup {
                title: title.into(),
                entries,
            })
        })
        .collect()
}

#[derive(PartialEq)]
enum Section {
    AllTriggers,
    SomeTriggers,
    EarlierSteps,
    Loop,
}

impl Section {
    fn of(variable: &ScopedVariable) -> Self {
        match variable.origin {
            ScopeOrigin::Trigger if variable.some_triggers_only => Self::SomeTriggers,
            ScopeOrigin::Trigger => Self::AllTriggers,
            ScopeOrigin::EarlierStep => Self::EarlierSteps,
            ScopeOrigin::EnclosingBody => Self::Loop,
        }
    }
}

fn variable_entry(
    variable: &ScopedVariable,
    language: NamesLanguage,
    now: OffsetDateTime,
    palette: &ForgePalette,
) -> VariableEntry {
    let formats = if variable.kind == Some(VariantKind::Datetime) {
        datetime_formats(&variable.name, language, now)
    } else {
        Vec::new()
    };
    VariableEntry {
        name: variable.name.clone().into(),
        token: format!("%{}%", variable.name).into(),
        tag: variable
            .kind
            .map(|kind| (kind.label().into(), variant_kind_color(kind, palette))),
        formats,
    }
}
