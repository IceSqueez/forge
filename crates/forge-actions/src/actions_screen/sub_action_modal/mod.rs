use super::step_validation::StepRejection;
use super::*;
use build::{FieldBuildContext, build_step_meta_inputs, push_form_fields};
use datetime_picker::DateTimePickerForm;
use field::select_entries;
use forge_components::drive_overlay_focus;
use forge_form_kit::ChoiceOption;
use forge_form_kit::StepGroup;
use forge_form_kit::{ConfigField, dependent_options, field_entries};
use forge_registry::{FormField, FormRefinement, FormSchemaSource, refined_fields};
use forge_types::{SubActionConfig, Variant};
use gpui::{FocusHandle, Subscription};
use select_picker::{SelectPickerForm, select_picker_items};
use variable_insert::VariableInsert;

mod build;
mod datetime_picker;
mod field;
mod field_controls;
mod field_grid;
mod modal;
mod overlay_content_notes;
mod rejection;
mod select_picker;
mod show_image;
mod submit;
mod unit_amount;
mod variable_insert;

#[derive(Clone, Copy)]
pub(super) enum SubFormTarget {
    Edit(usize),
    Add,
}

pub(super) struct SubFormLaunch {
    pub(crate) kind_id: String,
    pub(crate) target: SubFormTarget,
    pub(crate) specs: Vec<FormField>,
    pub(crate) output_name_keys: Vec<String>,
    pub(crate) config: SubActionConfig,
    pub(crate) name_value: String,
    pub(crate) condition_value: String,
    pub(crate) continue_on_error: bool,
    pub(crate) kind_label: String,
    pub(crate) icon_name: String,
    pub(crate) group: Option<StepGroup>,
    pub(crate) chain_len: usize,
    pub(crate) options_seed: HashMap<String, Vec<ChoiceOption>>,
    pub(crate) refinement: Option<FormRefinement>,
    pub(crate) schema: Arc<dyn FormSchemaSource>,
}

#[derive(Clone)]
pub(super) struct SubFormCommit {
    pub(crate) target: SubFormTarget,
    pub(crate) kind_id: String,
    pub(crate) overrides: Vec<(String, Variant)>,
    pub(crate) cleared: Vec<String>,
    pub(crate) continue_on_error: bool,
    pub(crate) condition: Option<String>,
    pub(crate) label: Option<String>,
}

pub(super) enum SubFormEvent {
    Commit(SubFormCommit),
    Cancel,
    PickShowImage,
}

pub(super) struct EditSubActionForm {
    kind_id: String,
    kind_label: String,
    icon_name: String,
    group: Option<StepGroup>,
    target: SubFormTarget,
    chain_len: usize,
    fields: Vec<ConfigField>,
    labels: Vec<SharedString>,
    output_name_keys: Vec<String>,
    base_field_count: usize,
    launch_config: SubActionConfig,
    options: HashMap<String, Vec<ChoiceOption>>,
    refinement: Option<FormRefinement>,
    schema: Arc<dyn FormSchemaSource>,
    name_input: Entity<TextInput>,
    condition_input: Entity<TextInput>,
    continue_on_error: bool,
    select_picker: Option<SelectPickerForm>,
    variables: VariableInsert,
    datetime_picker: Option<DateTimePickerForm>,
    datetime_focus: FocusHandle,
    datetime_focus_restore: Option<FocusHandle>,
    rejection: Option<StepRejection>,
    show_image: show_image::ShowImageChoice,
    content_watch: Vec<Subscription>,
    rt_handle: tokio::runtime::Handle,
}

impl EventEmitter<SubFormEvent> for EditSubActionForm {}

impl EditSubActionForm {
    pub(super) fn new(
        launch: SubFormLaunch,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let SubFormLaunch {
            kind_id,
            target,
            specs,
            output_name_keys,
            config,
            name_value,
            condition_value,
            continue_on_error,
            kind_label,
            icon_name,
            group,
            chain_len,
            options_seed,
            refinement,
            schema,
        } = launch;

        let copy = FieldBuildContext {
            kind_id: &kind_id,
            output_name_keys: &output_name_keys,
            options_map: &options_seed,
        };
        let mut fields = Vec::new();
        let mut labels = Vec::new();
        push_form_fields(&specs, &config, &copy, &mut fields, &mut labels, cx);
        let base_field_count = fields.len();
        let (name_input, condition_input) =
            build_step_meta_inputs(&kind_label, &name_value, &condition_value, cx);

        let mut form = Self {
            kind_id,
            kind_label,
            icon_name,
            group,
            target,
            chain_len,
            fields,
            labels,
            output_name_keys,
            base_field_count,
            launch_config: config,
            options: options_seed,
            refinement,
            schema,
            name_input,
            condition_input,
            continue_on_error,
            select_picker: None,
            variables: VariableInsert::default(),
            datetime_picker: None,
            datetime_focus: cx.focus_handle(),
            datetime_focus_restore: None,
            rejection: None,
            show_image: show_image::ShowImageChoice::default(),
            content_watch: Vec::new(),
            rt_handle,
        };
        form.rebuild_refined(cx);
        form
    }

    pub(super) fn set_schema(&mut self, schema: Arc<dyn FormSchemaSource>, cx: &mut Context<Self>) {
        self.schema = schema;
        self.rebuild_refined(cx);
        cx.notify();
    }

    fn rebuild_refined(&mut self, cx: &mut Context<Self>) {
        let Some(refinement) = self.refinement else {
            return;
        };
        let seed = self.current_values(cx);
        let specs = refined_fields(refinement, &seed, self.schema.as_ref());
        self.fields.truncate(self.base_field_count);
        self.labels.truncate(self.base_field_count);
        let options = self.options.clone();
        let kind_id = self.kind_id.clone();
        let output_name_keys = self.output_name_keys.clone();
        let copy = FieldBuildContext {
            kind_id: &kind_id,
            output_name_keys: &output_name_keys,
            options_map: &options,
        };
        let mut refined = Vec::new();
        let mut labels = Vec::new();
        push_form_fields(&specs, &seed, &copy, &mut refined, &mut labels, cx);
        self.fields.append(&mut refined);
        self.labels.append(&mut labels);
        self.watch_delivered_content(cx);
        if let Some(key) = self.select_picker.as_ref().map(|form| form.key.clone())
            && select_entries(&self.fields, &key).is_none()
        {
            self.select_picker = None;
        }
    }

    fn resolve_dependent_selects(&mut self, cx: &App) {
        let values = self.current_values(cx);
        let Self {
            fields, options, ..
        } = self;
        for field in fields.iter_mut() {
            if let ConfigField::Choice {
                options: opts,
                dependency: Some(dependency),
                ..
            } = field
            {
                let sibling = values
                    .get(&dependency.depends_on)
                    .map(forge_form_kit::editable_line)
                    .unwrap_or_default();
                *opts = dependent_options(options, &dependency.options_prefix, &sibling);
            }
        }
    }

    fn current_values(&self, cx: &App) -> SubActionConfig {
        let mut values = self.launch_config.clone();
        for field in &self.fields {
            values.extend(field_entries(field, cx));
        }
        values
    }

    pub(super) fn apply_options(
        &mut self,
        map: &HashMap<String, Vec<ChoiceOption>>,
        cx: &mut Context<Self>,
    ) {
        self.options = map.clone();
        for field in &mut self.fields {
            if let ConfigField::Choice {
                options_key: Some(ok),
                options,
                ..
            } = field
                && let Some(opts) = map.get(ok)
            {
                *options = opts.clone();
            }
        }
        self.resolve_dependent_selects(cx);
        if let Some(picker_form) = self.select_picker.as_ref() {
            let key = picker_form.key.clone();
            if let Some(ConfigField::Choice { options, .. }) = self
                .fields
                .iter()
                .find(|field| matches!(field, ConfigField::Choice { key: k, .. } if *k == key))
            {
                let items = select_picker_items(options);
                picker_form
                    .picker
                    .update(cx, |picker, cx| picker.set_items(items, cx));
            }
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(SubFormEvent::Cancel);
    }

    pub(super) fn field_keys(&self) -> Vec<String> {
        self.fields
            .iter()
            .flat_map(ConfigField::stored_keys)
            .map(str::to_owned)
            .collect()
    }
}

impl Render for EditSubActionForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();

        drive_overlay_focus(
            self.datetime_picker.is_some(),
            &self.datetime_focus,
            &mut self.datetime_focus_restore,
            window,
            cx,
        );

        let modal = self.render_modal(&palette, cx);
        let datetime_popover = self
            .datetime_picker
            .as_ref()
            .map(|form| self.render_datetime_popover(form, cx));

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(modal)
            .children(datetime_popover)
    }
}
