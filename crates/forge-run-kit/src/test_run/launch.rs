use super::modal::{RowStatus, TestRunLaunch, TestRunNote, TestRunRow, TestTriggerChoice};

use forge_components::{ForgePalette, tr};
use forge_engine::{ActionDetail, QueueAdmission};
use forge_form_kit::StepGroup;
use forge_form_kit::{UNKNOWN_STEP_ICON, step_glyph};
use forge_registry::{SubActionRegistry, SynthesisSample, TriggerRegistry, synthesize_args};
use forge_types::{ArgStack, SubActionStep};
use gpui::SharedString;

pub struct TestRunRegistries<'a> {
    pub triggers: &'a TriggerRegistry,
    pub sub_actions: &'a SubActionRegistry,
}

pub fn default_test_trigger(detail: &ActionDetail) -> Option<usize> {
    detail
        .trigger_instances
        .iter()
        .position(|inst| inst.enabled)
        .or_else(|| (!detail.trigger_instances.is_empty()).then_some(0))
}

impl TestRunLaunch {
    pub fn prepare(
        detail: &ActionDetail,
        selected: Option<usize>,
        registries: TestRunRegistries<'_>,
        palette: &ForgePalette,
    ) -> Self {
        let action = &detail.action;
        let action_name: SharedString = action.name.clone().into();

        let rows: Vec<TestRunRow> = action
            .sub_actions
            .iter()
            .enumerate()
            .map(|(index, step)| test_run_row(index, step, registries.sub_actions, palette))
            .collect();

        let triggers: Vec<TestTriggerChoice> = detail
            .trigger_instances
            .iter()
            .map(|inst| {
                let descriptor = registries.triggers.get(&inst.kind_id);
                let kind_label = descriptor
                    .map(forge_form_kit::trigger_name)
                    .unwrap_or_else(|| inst.kind_id.clone());
                TestTriggerChoice {
                    name: forge_form_kit::trigger_instance_name(&inst.name, descriptor).into(),
                    kind_label: kind_label.into(),
                }
            })
            .collect();

        let selected_inst = selected.and_then(|i| detail.trigger_instances.get(i));
        let trigger_kind = selected_inst.map(|inst| inst.kind_id.clone());
        let declared = selected_inst.and_then(|inst| {
            let descriptor = registries.triggers.get(&inst.kind_id)?;
            let variables = registries.triggers.declared_variables(&inst.kind_id)?;
            Some((variables, descriptor.platform_contract()))
        });
        let (initial_args, note) = match (selected_inst, declared) {
            (Some(inst), Some((variables, contract))) => (
                registries.triggers.with_chat_event(
                    &inst.kind_id,
                    synthesize_args(variables, &SynthesisSample::random(contract)),
                ),
                None,
            ),
            (Some(_), None) => (ArgStack::new(), Some(TestRunNote::NoSchema)),
            (None, _) => (ArgStack::new(), Some(TestRunNote::NoTriggers)),
        };

        TestRunLaunch {
            action_id: action.id,
            action_name,
            queue_id: action.queue_id,
            admission: QueueAdmission::from(action),
            rows,
            triggers,
            selected_trigger: selected,
            trigger_kind,
            initial_args,
            note,
        }
    }
}

fn test_run_row(
    index: usize,
    step: &SubActionStep,
    sub_actions: &SubActionRegistry,
    palette: &ForgePalette,
) -> TestRunRow {
    let runner = sub_actions.get(&step.kind_id);
    let kind_name = runner
        .map(forge_form_kit::step_name)
        .unwrap_or_else(|| tr!("action_editor_kind_sub_action"));
    let name = row_name(step.label.as_deref(), kind_name);
    let (icon, color) = step_glyph(
        &step.kind_id,
        runner.map(|r| r.icon_name()).unwrap_or(UNKNOWN_STEP_ICON),
        runner.map(|r| StepGroup::of(sub_actions, r).color(palette)),
        palette,
    );
    TestRunRow {
        index,
        name: name.into(),
        icon,
        color,
        status: RowStatus::Queued,
    }
}

fn row_name(label: Option<&str>, kind_name: String) -> String {
    label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map_or(kind_name, str::to_owned)
}

#[cfg(test)]
mod tests {
    mod row_name {
        use rstest::rstest;

        use super::super::row_name;

        const KIND_NAME: &str = "Send to Overlay";

        #[rstest]
        #[case::plain("Show alert, named cheerer", "Show alert, named cheerer")]
        #[case::padded("  padded  ", "padded")]
        fn uses_trimmed_label(#[case] label: &str, #[case] expected: &str) {
            assert_eq!(row_name(Some(label), KIND_NAME.to_owned()), expected);
        }

        #[rstest]
        #[case::whitespace(Some("   "))]
        #[case::none(None)]
        fn falls_back_to_kind_name_when_label_blank(#[case] label: Option<&str>) {
            assert_eq!(row_name(label, KIND_NAME.to_owned()), KIND_NAME);
        }
    }
}
