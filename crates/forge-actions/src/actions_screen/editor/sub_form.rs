use super::*;
use crate::actions_screen::step_validation::{StepRejection, step_rejection};
use crate::actions_screen::sub_action_modal::{
    EditSubActionForm, SubFormCommit, SubFormEvent, SubFormLaunch, SubFormTarget,
};
use forge_form_kit::integration_option_keys;
use forge_registry::{FormField, FormSchemaSource, SubActionRunner};
use forge_types::{SubActionConfig, SubActionStep};
use gpui::{Context, Entity};

impl ActionEditor {
    pub(super) fn kind_label(&self, kind_id: &str) -> String {
        self.deps
            .sub_action_registry
            .get(kind_id)
            .map(forge_form_kit::step_name)
            .unwrap_or_else(|| kind_id.to_owned())
    }

    pub(super) fn open_sub_form(&mut self, launch: SubFormLaunch, cx: &mut Context<Self>) {
        self.choices.option_keys = integration_option_keys(&launch.specs);
        let scope = self.step_scope(launch.target);
        let form = cx.new(|cx| {
            EditSubActionForm::new(launch, self.deps.rt_handle.clone(), cx)
                .with_variable_scope(scope)
        });
        self.modals._sub_form_sub = Some(cx.subscribe(&form, Self::on_sub_form_event));
        self.offer_show_images(&form, cx);
        self.modals.sub_form = Some(form);
        self.fetch_select_options(cx);
        self.start_option_choices(cx);
        cx.notify();
    }

    fn close_sub_form(&mut self) {
        self.modals.sub_form = None;
        self.modals._sub_form_sub = None;
        self.choices.option_keys.clear();
    }

    fn on_sub_form_event(
        &mut self,
        form: Entity<EditSubActionForm>,
        event: &SubFormEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SubFormEvent::Commit(commit) => {
                let commit = commit.clone();
                let field_keys = form.read(cx).field_keys();
                if let Some(rejection) = self.sub_commit_rejection(&commit, &field_keys) {
                    form.update(cx, |form, cx| form.show_rejection(rejection, cx));
                    return;
                }
                self.close_sub_form();
                self.step_open = None;
                self.adopt_show_sound(&commit);
                self.apply_sub_form_commit(commit, cx);
                cx.notify();
            }
            SubFormEvent::Cancel => {
                self.close_sub_form();
                cx.notify();
            }
            SubFormEvent::PickShowImage => self.open_show_image_picker(cx),
        }
    }

    fn committed_step_config(&self, commit: &SubFormCommit) -> SubActionConfig {
        let mut config = match commit.target {
            SubFormTarget::Edit(index) => self
                .current_chain()
                .get(index)
                .and_then(nav::ChainItem::step)
                .map(|step| step.config.clone())
                .unwrap_or_default(),
            SubFormTarget::Add => self
                .deps
                .sub_action_registry
                .get(&commit.kind_id)
                .map(|r| r.default_config())
                .unwrap_or_default(),
        };
        config.extend(commit.overrides.iter().cloned());
        for key in &commit.cleared {
            config.remove(key);
        }
        config
    }

    fn sub_commit_rejection(
        &self,
        commit: &SubFormCommit,
        field_keys: &[String],
    ) -> Option<StepRejection> {
        let runner = self.deps.sub_action_registry.get(&commit.kind_id)?;
        step_rejection(runner, &self.committed_step_config(commit), field_keys)
    }

    fn apply_sub_form_commit(&mut self, commit: SubFormCommit, cx: &mut Context<Self>) {
        match commit.target {
            SubFormTarget::Edit(index) => {
                let SubFormCommit {
                    overrides,
                    cleared,
                    continue_on_error,
                    condition,
                    label,
                    ..
                } = commit;
                self.persist_chain_mutation(
                    move |chain| {
                        if let Some(step) = chain.get_mut(index).and_then(nav::ChainItem::step_mut)
                        {
                            for (key, value) in overrides {
                                step.config.insert(key, value);
                            }
                            for key in &cleared {
                                step.config.remove(key);
                            }
                            step.continue_on_error = continue_on_error;
                            step.condition = condition;
                            step.label = label;
                        }
                    },
                    cx,
                );
            }
            SubFormTarget::Add => {
                let config = self.committed_step_config(&commit);
                let SubFormCommit {
                    kind_id,
                    continue_on_error,
                    condition,
                    label,
                    ..
                } = commit;
                self.persist_chain_mutation(
                    move |chain| {
                        chain.push(nav::ChainItem::fresh(SubActionStep {
                            kind_id,
                            config,
                            enabled: true,
                            continue_on_error,
                            condition,
                            label,
                        }));
                    },
                    cx,
                );
            }
        }
    }

    pub(super) fn open_edit_sub_action(&mut self, i: usize, cx: &mut Context<Self>) {
        let chain = self.current_chain();
        let Some(step) = chain.get(i).and_then(nav::ChainItem::step) else {
            return;
        };
        let kind_id = step.kind_id.clone();
        let mut config = step.config.clone();
        let continue_on_error = step.continue_on_error;
        let Some((specs, output_name_keys, defaults, icon_name, group, refinement)) =
            self.deps.sub_action_registry.get(&kind_id).map(|r| {
                (
                    r.config_fields(),
                    output_name_keys(r),
                    r.default_config(),
                    r.icon_name().to_owned(),
                    StepGroup::of(&self.deps.sub_action_registry, r),
                    r.config_refinement(),
                )
            })
        else {
            return;
        };
        seed_absent_choices(&specs, &defaults, &mut config);
        let kind_label = self.kind_label(&kind_id);
        let name_value = step.label.clone().unwrap_or_else(|| kind_label.clone());
        let condition_value = step.condition.clone().unwrap_or_default();
        let chain_len = chain.len();
        let launch = SubFormLaunch {
            kind_id,
            target: SubFormTarget::Edit(i),
            specs,
            output_name_keys,
            config,
            name_value,
            condition_value,
            continue_on_error,
            kind_label,
            icon_name,
            group: Some(group),
            chain_len,
            options_seed: self.choices.select_options.clone(),
            refinement,
            schema: Arc::clone(&self.overlay_schema) as Arc<dyn FormSchemaSource>,
        };
        self.step_open = None;
        self.open_sub_form(launch, cx);
    }
}

pub(super) fn output_name_keys(runner: &dyn SubActionRunner) -> Vec<String> {
    runner
        .scope_io()
        .produces
        .into_iter()
        .map(|produced| produced.output_name_key)
        .collect()
}

fn seed_absent_choices(
    specs: &[FormField],
    defaults: &SubActionConfig,
    config: &mut SubActionConfig,
) {
    for spec in specs {
        if let FormField::Select { key, .. } | FormField::Swatch { key, .. } = spec
            && !config.contains_key(*key)
            && let Some(default) = defaults.get(*key)
        {
            config.insert((*key).to_owned(), default.clone());
        }
    }
}
