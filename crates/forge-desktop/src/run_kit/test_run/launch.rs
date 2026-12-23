use super::modal::{RowStatus, TestRunLaunch, TestRunNote, TestRunRow, TestTriggerChoice};
use crate::form_kit::kind_copy;
use crate::form_kit::step_glyph::{UNKNOWN_STEP_ICON, step_glyph};
use crate::form_kit::step_group::StepGroup;
use forge_components::{ForgePalette, tr};
use forge_registry::{SubActionRegistry, SynthesisSample, TriggerRegistry, synthesize_args};
use forge_runtime::{ActionDetail, QueueAdmission};
use forge_types::{ArgStack, SubActionStep};
use gpui::SharedString;

pub(crate) struct TestRunRegistries<'a> {
    pub(crate) triggers: &'a TriggerRegistry,
    pub(crate) sub_actions: &'a SubActionRegistry,
}

pub(crate) fn default_test_trigger(detail: &ActionDetail) -> Option<usize> {
    detail
        .trigger_instances
        .iter()
        .position(|inst| inst.enabled)
        .or_else(|| (!detail.trigger_instances.is_empty()).then_some(0))
}

impl TestRunLaunch {
    pub(crate) fn prepare(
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
                    .map(kind_copy::trigger_name)
                    .unwrap_or_else(|| inst.kind_id.clone());
                TestTriggerChoice {
                    name: kind_copy::trigger_instance_name(&inst.name, descriptor).into(),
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
        .map(kind_copy::step_name)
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
mod row_name_tests {
    use super::row_name;

    #[test]
    fn a_step_label_names_the_row_unless_it_is_blank() {
        for (label, expected) in [
            (
                Some("Show alert, named cheerer"),
                "Show alert, named cheerer",
            ),
            (Some("  padded  "), "padded"),
            (Some("   "), "Send to Overlay"),
            (None, "Send to Overlay"),
        ] {
            assert_eq!(row_name(label, "Send to Overlay".to_owned()), expected);
        }
    }
}
