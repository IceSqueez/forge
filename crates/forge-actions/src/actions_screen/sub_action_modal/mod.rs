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

#[cfg(test)]
mod tests {
    use forge_components::{ThemeId, bind_picker_keys, bind_text_input_keys};
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::actions_screen::overlay_schema::OverlayContentSchema;
    use crate::test_support::runtime;
    use forge_components::Presentation;
    use forge_form_kit::AmountScale;
    use forge_registry::{CodeKind, CodeLanguage, UnitAmountBounds};
    use rstest::rstest;

    const REWARD_FIELD: &str = "reward_id";
    const OWNED_REWARDS: &str = "collections.twitch.rewards.manageable";
    const MODE_FIELD: &str = "mode";

    fn specs() -> Vec<FormField> {
        vec![
            FormField::DynamicSelect {
                key: REWARD_FIELD,
                label: "Reward",
                options_key: OWNED_REWARDS,
            },
            FormField::Select {
                key: MODE_FIELD,
                label: "Mode",
                options: &["on", "off"],
            },
        ]
    }

    fn launch(stored_reward: Option<&str>) -> SubFormLaunch {
        let config: SubActionConfig = stored_reward
            .map(|id| (REWARD_FIELD.to_owned(), Variant::String(id.to_owned())))
            .into_iter()
            .collect();
        launch_with(specs(), config)
    }

    pub(super) fn launch_with(specs: Vec<FormField>, config: SubActionConfig) -> SubFormLaunch {
        SubFormLaunch {
            kind_id: "twitch.channel_points.enable_reward".to_owned(),
            target: SubFormTarget::Add,
            specs,
            output_name_keys: Vec::new(),
            config,
            name_value: String::new(),
            condition_value: String::new(),
            continue_on_error: false,
            kind_label: "Enable reward".to_owned(),
            icon_name: "gift".to_owned(),
            group: None,
            chain_len: 0,
            options_seed: HashMap::new(),
            refinement: None,
            schema: Arc::new(OverlayContentSchema::new(Arc::new(
                OverlayKindRegistry::new(),
            ))) as Arc<dyn FormSchemaSource>,
        }
    }

    fn open<'a>(
        cx: &'a mut TestAppContext,
        stored_reward: Option<&str>,
    ) -> (
        Entity<EditSubActionForm>,
        &'a mut VisualTestContext,
        tokio::runtime::Runtime,
    ) {
        open_launch(cx, launch(stored_reward))
    }

    fn open_launch(
        cx: &mut TestAppContext,
        launch: SubFormLaunch,
    ) -> (
        Entity<EditSubActionForm>,
        &mut VisualTestContext,
        tokio::runtime::Runtime,
    ) {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            bind_picker_keys(cx);
            bind_text_input_keys(cx);
        });
        let rt = runtime();
        let handle = rt.handle().clone();
        let (form, vcx) =
            cx.add_window_view(move |_window, cx| EditSubActionForm::new(launch, handle, cx));
        vcx.run_until_parked();
        (form, vcx, rt)
    }

    fn select(
        form: &Entity<EditSubActionForm>,
        vcx: &mut VisualTestContext,
        key: &str,
    ) -> (String, Vec<String>) {
        vcx.update(|_window, cx| {
            form.read(cx)
                .fields
                .iter()
                .find_map(|field| match field {
                    ConfigField::Choice {
                        key: k,
                        selected,
                        options,
                        ..
                    } if k == key => Some((
                        selected.clone(),
                        options.iter().map(|option| option.value.clone()).collect(),
                    )),
                    _ => None,
                })
                .unwrap()
        })
    }

    fn deliver_rewards(form: &Entity<EditSubActionForm>, vcx: &mut VisualTestContext) {
        let map = HashMap::from([(
            OWNED_REWARDS.to_owned(),
            vec![ChoiceOption::new("r-1", "Hydrate")],
        )]);
        vcx.update(|_window, cx| form.update(cx, |form, cx| form.apply_options(&map, cx)));
    }

    fn type_into_picker(
        form: &Entity<EditSubActionForm>,
        vcx: &mut VisualTestContext,
        key: &str,
        typed: &str,
    ) {
        vcx.update(|window, cx| {
            form.update(cx, |form, cx| {
                form.open_select_picker(key.to_owned(), window, cx)
            })
        });
        vcx.run_until_parked();
        vcx.simulate_input(typed);
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
    }

    mod select_field {
        use super::*;

        #[gpui::test]
        fn fills_from_arriving_options(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, None);

            deliver_rewards(&form, vcx);

            assert_eq!(select(&form, vcx, REWARD_FIELD).1, ["r-1"]);
        }

        #[gpui::test]
        fn keeps_stored_variable_selected_after_options_arrive(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, Some("%reward.id%"));

            deliver_rewards(&form, vcx);

            assert_eq!(select(&form, vcx, REWARD_FIELD).0, "%reward.id%");
        }

        #[gpui::test]
        fn accepts_typed_variable(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, None);
            deliver_rewards(&form, vcx);

            type_into_picker(&form, vcx, REWARD_FIELD, "%reward.id%");

            assert_eq!(select(&form, vcx, REWARD_FIELD).0, "%reward.id%");
        }

        #[gpui::test]
        fn fixed_option_select_rejects_typed_text(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, None);

            type_into_picker(&form, vcx, MODE_FIELD, "sideways");

            assert_ne!(select(&form, vcx, MODE_FIELD).0, "sideways");
        }
    }

    const CODE_FIELD: &str = "body";
    const GATE_FIELD: &str = "use_body";
    const RHAI_BODY: &str = "let n = 1;\r\nif n > 0 {\n\tprint(\"привіт 🚀\");\n}\n";
    const JSON_BODY: &str = "{\n  \"items\": [1, 2.5, null],\n  \"name\": \"ü\"\n}";

    fn code_spec(language: CodeLanguage) -> FormField {
        FormField::Code {
            key: CODE_FIELD,
            label: "Body",
            language,
            kind: CodeKind::Script,
        }
    }

    fn committed_overrides(
        specs: Vec<FormField>,
        config: SubActionConfig,
        cx: &mut TestAppContext,
    ) -> Vec<(String, Variant)> {
        submitted_overrides(specs, config, cx).unwrap()
    }

    fn submitted_overrides(
        specs: Vec<FormField>,
        config: SubActionConfig,
        cx: &mut TestAppContext,
    ) -> Option<Vec<(String, Variant)>> {
        let (form, vcx, _rt) = open_launch(cx, launch_with(specs, config));
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let sink = std::rc::Rc::clone(&heard);
        let _subscription = vcx.update(|_window, cx| {
            cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                if let SubFormEvent::Commit(commit) = event {
                    *sink.borrow_mut() = Some(commit.overrides.clone());
                }
            })
        });
        vcx.update(|_window, cx| form.update(cx, |form, cx| form.submit(cx)));
        heard.borrow_mut().take()
    }

    fn override_for<'a>(overrides: &'a [(String, Variant)], key: &str) -> Option<&'a Variant> {
        overrides
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    mod code_field {
        use super::*;

        #[rstest]
        #[case::rhai(CodeLanguage::Rhai, Some(RHAI_BODY), RHAI_BODY)]
        #[case::json(CodeLanguage::Json, Some(JSON_BODY), JSON_BODY)]
        #[case::absent_rhai(CodeLanguage::Rhai, None, "")]
        #[case::empty_json(CodeLanguage::Json, Some(""), "")]
        fn commits_stored_body_verbatim(
            #[case] language: CodeLanguage,
            #[case] stored: Option<&str>,
            #[case] expected: &str,
        ) {
            let mut cx = TestAppContext::single();
            let config: SubActionConfig = stored
                .map(|body| (CODE_FIELD.to_owned(), Variant::String(body.to_owned())))
                .into_iter()
                .collect();

            let overrides = committed_overrides(vec![code_spec(language)], config, &mut cx);

            assert_eq!(
                override_for(&overrides, CODE_FIELD),
                Some(&Variant::String(expected.to_owned()))
            );
        }

        #[rstest]
        #[case::toggle_on(true, Some(Variant::String(RHAI_BODY.to_owned())))]
        #[case::toggle_off(false, None)]
        fn gated_field_commits_only_when_toggle_on(
            #[case] toggle: bool,
            #[case] expected: Option<Variant>,
        ) {
            let mut cx = TestAppContext::single();
            let spec = FormField::Optional {
                key: GATE_FIELD,
                label: "Use body",
                inner: Box::new(code_spec(CodeLanguage::Rhai)),
            };
            let config: SubActionConfig = [
                (GATE_FIELD.to_owned(), Variant::Bool(toggle)),
                (CODE_FIELD.to_owned(), Variant::String(RHAI_BODY.to_owned())),
            ]
            .into_iter()
            .collect();

            let overrides = committed_overrides(vec![spec], config, &mut cx);

            assert_eq!(override_for(&overrides, CODE_FIELD), expected.as_ref());
        }
    }

    mod submit {
        use super::*;

        #[rstest]
        #[case::text_area(FormField::TextArea { key: CODE_FIELD, label: "Payload" })]
        #[case::json_code(code_spec(CodeLanguage::Json))]
        #[case::text(FormField::Text { key: CODE_FIELD, label: "Payload", placeholder: "" })]
        fn unedited_text_field_keeps_stored_object(#[case] spec: FormField) {
            let mut cx = TestAppContext::single();
            let stored = Variant::Object(
                [
                    ("amount".to_owned(), Variant::Int(5)),
                    (
                        "tags".to_owned(),
                        Variant::Array(vec![Variant::String("a".to_owned()), Variant::Bool(true)]),
                    ),
                    (
                        "nested".to_owned(),
                        Variant::Object(
                            [("k".to_owned(), Variant::String("v".to_owned()))]
                                .into_iter()
                                .collect(),
                        ),
                    ),
                ]
                .into_iter()
                .collect(),
            );
            let config: SubActionConfig = [(CODE_FIELD.to_owned(), stored.clone())]
                .into_iter()
                .collect();

            let overrides = committed_overrides(vec![spec], config, &mut cx);

            let saved = match override_for(&overrides, CODE_FIELD) {
                Some(Variant::String(saved)) => serde_json::from_str(saved).ok(),
                _ => None,
            };
            assert_eq!(
                saved.and_then(|json| Variant::from_plain_json(json).ok()),
                Some(stored)
            );
        }

        #[rstest]
        #[case::at_max(None, Variant::Int(127), true)]
        #[case::at_min(None, Variant::Int(0), true)]
        #[case::over_max(None, Variant::Int(128), false)]
        #[case::under_min(None, Variant::Int(-1), false)]
        #[case::non_numeric(None, Variant::String("abc".to_owned()), false)]
        #[case::empty(None, Variant::String(String::new()), true)]
        #[case::gate_on_out_of_range(Some(true), Variant::Int(200), false)]
        #[case::gate_off_out_of_range(Some(false), Variant::Int(200), true)]
        fn integer_out_of_range_blocks_when_in_use(
            #[case] toggle: Option<bool>,
            #[case] stored: Variant,
            #[case] commits: bool,
        ) {
            let mut cx = TestAppContext::single();
            let mut config: SubActionConfig =
                [(COUNT_FIELD.to_owned(), stored)].into_iter().collect();
            if let Some(on) = toggle {
                config.insert(COUNT_GATE.to_owned(), Variant::Bool(on));
            }

            let outcome = submitted_overrides(vec![count_spec(toggle.is_some())], config, &mut cx);

            assert_eq!(outcome.is_some(), commits);
        }

        #[rstest]
        #[case::seconds_at_bound(None, Variant::Int(120), Some("seconds"), true)]
        #[case::seconds_over_bound(None, Variant::Int(121), Some("seconds"), false)]
        #[case::minutes_at_bound(None, Variant::Int(2), Some("minutes"), true)]
        #[case::minutes_over_bound(None, Variant::Int(3), Some("minutes"), false)]
        #[case::under_min(None, Variant::Int(0), Some("minutes"), false)]
        #[case::unknown_unit_over_bound(None, Variant::Int(121), Some("weeks"), false)]
        #[case::non_numeric(None, Variant::String("soon".to_owned()), Some("seconds"), false)]
        #[case::empty(None, Variant::String(String::new()), Some("seconds"), true)]
        #[case::gate_on_over_bound(Some(true), Variant::Int(3), Some("minutes"), false)]
        #[case::gate_off_over_bound(Some(false), Variant::Int(3), Some("minutes"), true)]
        fn unit_amount_past_bound_blocks_when_in_use(
            #[case] toggle: Option<bool>,
            #[case] amount: Variant,
            #[case] unit: Option<&str>,
            #[case] commits: bool,
        ) {
            let mut cx = TestAppContext::single();
            let mut config = stored_amount(amount, unit);
            if let Some(on) = toggle {
                config.insert(AMOUNT_GATE.to_owned(), Variant::Bool(on));
            }

            let outcome =
                submitted_overrides(vec![unit_amount_spec(toggle.is_some())], config, &mut cx);

            assert_eq!(outcome.is_some(), commits);
        }

        #[rstest]
        #[case::known_unit(Some("minutes"), "minutes")]
        #[case::unknown_unit(Some("weeks"), "seconds")]
        #[case::no_unit(None, "seconds")]
        fn unit_amount_commits_each_part_under_own_key(
            #[case] unit: Option<&str>,
            #[case] committed_unit: &str,
        ) {
            let mut cx = TestAppContext::single();

            let overrides = committed_overrides(
                vec![unit_amount_spec(false)],
                stored_amount(Variant::Int(2), unit),
                &mut cx,
            );

            assert_eq!(
                (
                    override_for(&overrides, AMOUNT_FIELD),
                    override_for(&overrides, UNIT_FIELD)
                ),
                (
                    Some(&Variant::Int(2)),
                    Some(&Variant::String(committed_unit.to_owned()))
                )
            );
        }

        #[gpui::test]
        fn smaller_unit_admits_amount_too_large_for_old_unit(cx: &mut TestAppContext) {
            let launch = launch_with(
                vec![unit_amount_spec(false)],
                stored_amount(Variant::Int(100), Some("minutes")),
            );
            let (form, vcx, _rt) = open_launch(cx, launch);
            let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = vcx.update(|_window, cx| {
                cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                    if let SubFormEvent::Commit(commit) = event {
                        *sink.borrow_mut() = Some(commit.overrides.clone());
                    }
                })
            });

            vcx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    form.open_select_picker(UNIT_FIELD.to_owned(), window, cx);
                    form.pick_select_option("seconds".to_owned(), cx);
                })
            });
            vcx.update(|_window, cx| form.update(cx, |form, cx| form.submit(cx)));

            let overrides = heard.borrow_mut().take().unwrap_or_default();
            assert_eq!(
                (
                    override_for(&overrides, AMOUNT_FIELD),
                    override_for(&overrides, UNIT_FIELD)
                ),
                (
                    Some(&Variant::Int(100)),
                    Some(&Variant::String("seconds".to_owned()))
                )
            );
        }

        #[rstest]
        #[case::at_min(Variant::Int(100), true)]
        #[case::under_min(Variant::Int(99), false)]
        #[case::at_max(Variant::Int(600_000), true)]
        #[case::over_max_whole_minutes(Variant::Int(660_000), false)]
        #[case::over_max_seconds(Variant::Int(601_000), false)]
        #[case::zero(Variant::Int(0), false)]
        #[case::non_numeric(Variant::String("soon".to_owned()), false)]
        #[case::empty(Variant::String(String::new()), true)]
        fn duration_past_bounds_blocks(#[case] stored: Variant, #[case] commits: bool) {
            let mut cx = TestAppContext::single();

            let outcome =
                submitted_overrides(vec![duration_spec()], stored_millis(stored), &mut cx);

            assert_eq!(outcome.is_some(), commits);
        }

        #[rstest]
        #[case::kept_on(true, false, true)]
        #[case::kept_off(false, false, false)]
        #[case::switched_off(true, true, false)]
        #[case::switched_on(false, true, true)]
        fn distinct_key_toggle_commits_own_bool_clearing_nothing(
            #[case] stored_toggle: bool,
            #[case] flipped: bool,
            #[case] committed_toggle: bool,
        ) {
            let mut cx = TestAppContext::single();
            let config: SubActionConfig = [
                (COUNT_GATE.to_owned(), Variant::Bool(stored_toggle)),
                (COUNT_FIELD.to_owned(), Variant::Int(5)),
            ]
            .into_iter()
            .collect();

            let commit = submitted_commit(
                vec![count_spec(true)],
                config,
                flipped.then_some(COUNT_GATE),
                &mut cx,
            );

            assert_eq!(
                commit.map(|commit| (
                    override_for(&commit.overrides, COUNT_GATE).cloned(),
                    commit.cleared.is_empty()
                )),
                Some((Some(Variant::Bool(committed_toggle)), true))
            );
        }

        #[gpui::test]
        fn duration_typed_in_minutes_commits_as_millis(cx: &mut TestAppContext) {
            let launch = launch_with(vec![duration_spec()], stored_millis(Variant::Int(30_000)));
            let (form, vcx, _rt) = open_launch(cx, launch);
            let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = vcx.update(|_window, cx| {
                cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                    if let SubFormEvent::Commit(commit) = event {
                        *sink.borrow_mut() = Some(commit.overrides.clone());
                    }
                })
            });

            vcx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    form.open_select_picker(duration_unit_picker(), window, cx);
                    form.pick_select_option(forge_registry::DURATION_UNIT_MINUTES.to_owned(), cx);
                })
            });
            vcx.update(|_window, cx| {
                let input = form
                    .read(cx)
                    .fields
                    .iter()
                    .find_map(|field| match field {
                        ConfigField::UnitAmount { input, .. } => Some(input.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("a duration spec builds an amount field"));
                input.update(cx, |input, cx| input.set_content("2".to_owned(), cx));
            });
            vcx.update(|_window, cx| form.update(cx, |form, cx| form.submit(cx)));

            assert_eq!(
                heard.borrow_mut().take(),
                Some(vec![(DURATION_FIELD.to_owned(), Variant::Int(120_000))])
            );
        }
    }

    const COUNT_FIELD: &str = "count";
    const COUNT_GATE: &str = "use_count";

    fn count_spec(gated: bool) -> FormField {
        let count = FormField::Integer {
            key: COUNT_FIELD,
            label: "Count",
            min: 0,
            max: 127,
        };
        if gated {
            FormField::Optional {
                key: COUNT_GATE,
                label: "Use count",
                inner: Box::new(count),
            }
        } else {
            count
        }
    }

    const AMOUNT_FIELD: &str = "delay_amount";
    const UNIT_FIELD: &str = "delay_unit";
    const AMOUNT_GATE: &str = "use_delay";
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

    fn unit_amount_spec(gated: bool) -> FormField {
        let amount = FormField::UnitAmount {
            key: AMOUNT_FIELD,
            label: "Run after",
            unit_key: UNIT_FIELD,
            bounds: AMOUNT_BOUNDS,
        };
        if gated {
            FormField::Optional {
                key: AMOUNT_GATE,
                label: "Delay",
                inner: Box::new(amount),
            }
        } else {
            amount
        }
    }

    fn stored_amount(amount: Variant, unit: Option<&str>) -> SubActionConfig {
        let mut config: SubActionConfig = [(AMOUNT_FIELD.to_owned(), amount)].into_iter().collect();
        if let Some(unit) = unit {
            config.insert(UNIT_FIELD.to_owned(), Variant::String(unit.to_owned()));
        }
        config
    }

    const DURATION_FIELD: &str = "timeout_ms";

    fn duration_spec() -> FormField {
        FormField::Duration {
            key: DURATION_FIELD,
            label: "Timeout",
            bounds: forge_registry::DurationBounds::in_millis(100, 600_000),
        }
    }

    fn duration_unit_picker() -> String {
        AmountScale::of(&duration_spec())
            .map(|scale| forge_form_kit::test_support::unit_picker_key(&scale, DURATION_FIELD))
            .unwrap_or_else(|| panic!("a duration spec has an amount scale"))
    }

    fn stored_millis(millis: Variant) -> SubActionConfig {
        [(DURATION_FIELD.to_owned(), millis)].into_iter().collect()
    }

    const COOLDOWN_FIELD: &str = "global_cooldown_seconds";

    fn same_key_optional(inner: FormField) -> FormField {
        FormField::Optional {
            key: COOLDOWN_FIELD,
            label: "Global Cooldown Seconds",
            inner: Box::new(inner),
        }
    }

    fn cooldown_integer() -> FormField {
        FormField::Integer {
            key: COOLDOWN_FIELD,
            label: "Global Cooldown Seconds",
            min: 1,
            max: i64::MAX,
        }
    }

    fn cooldown_duration() -> FormField {
        FormField::Duration {
            key: COOLDOWN_FIELD,
            label: "Global Cooldown",
            bounds: forge_registry::DurationBounds::in_seconds(0, i64::MAX),
        }
    }

    fn cooldown_text() -> FormField {
        FormField::Text {
            key: COOLDOWN_FIELD,
            label: "Global Cooldown",
            placeholder: "",
        }
    }

    fn same_key_amount() -> FormField {
        FormField::Optional {
            key: AMOUNT_FIELD,
            label: "Delay",
            inner: Box::new(unit_amount_spec(false)),
        }
    }

    fn stored_cooldown(stored: Option<Variant>) -> SubActionConfig {
        stored
            .map(|value| (COOLDOWN_FIELD.to_owned(), value))
            .into_iter()
            .collect()
    }

    fn submitted_commit(
        specs: Vec<FormField>,
        config: SubActionConfig,
        flipped_toggle: Option<&str>,
        cx: &mut TestAppContext,
    ) -> Option<SubFormCommit> {
        let (form, vcx, _rt) = open_launch(cx, launch_with(specs, config));
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let sink = std::rc::Rc::clone(&heard);
        let _subscription = vcx.update(|_window, cx| {
            cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                if let SubFormEvent::Commit(commit) = event {
                    *sink.borrow_mut() = Some(commit.clone());
                }
            })
        });
        if let Some(flipped) = flipped_toggle {
            vcx.update(|_window, cx| {
                form.update(cx, |form, _| {
                    for field in &mut form.fields {
                        if let ConfigField::Bool { key, value, .. } = field
                            && key == flipped
                        {
                            *value = !*value;
                        }
                    }
                })
            });
        }
        vcx.update(|_window, cx| form.update(cx, |form, cx| form.submit(cx)));
        heard.borrow_mut().take()
    }

    fn opened_state(
        spec: FormField,
        config: SubActionConfig,
        key: &str,
        cx: &mut TestAppContext,
    ) -> (bool, String) {
        let (form, vcx, _rt) = open_launch(cx, launch_with(vec![spec], config));
        vcx.update(|_window, cx| {
            let fields = &form.read(cx).fields;
            let toggle = fields
                .iter()
                .find_map(|field| match field {
                    ConfigField::Bool { key: k, value, .. } if k == key => Some(*value),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("an optional builds its toggle"));
            let shown = fields
                .iter()
                .find_map(|field| match field {
                    ConfigField::Input { key: k, input, .. }
                    | ConfigField::UnitAmount { key: k, input, .. }
                        if k == key =>
                    {
                        Some(input.read(cx).content().to_owned())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("an optional builds its inner field"));
            (toggle, shown)
        })
    }

    mod same_key_optional {
        use super::*;

        #[rstest]
        #[case::integer(cooldown_integer(), Variant::Int(300), "300")]
        #[case::integer_at_min(cooldown_integer(), Variant::Int(1), "1")]
        #[case::zero_duration(cooldown_duration(), Variant::Int(0), "0")]
        #[case::text(cooldown_text(), Variant::String("Launchkey".to_owned()), "Launchkey")]
        #[case::empty_text(cooldown_text(), Variant::String(String::new()), "")]
        fn opens_on_showing_stored_value(
            #[case] inner: FormField,
            #[case] stored: Variant,
            #[case] shown: &str,
        ) {
            let mut cx = TestAppContext::single();

            let opened = opened_state(
                same_key_optional(inner),
                stored_cooldown(Some(stored)),
                COOLDOWN_FIELD,
                &mut cx,
            );

            assert_eq!(opened, (true, shown.to_owned()));
        }

        #[rstest]
        #[case::integer(cooldown_integer(), Variant::Int(300))]
        #[case::zero_duration(cooldown_duration(), Variant::Int(0))]
        #[case::hour_duration(cooldown_duration(), Variant::Int(3_600))]
        #[case::odd_duration(cooldown_duration(), Variant::Int(90))]
        #[case::text(cooldown_text(), Variant::String("Launchkey".to_owned()))]
        fn commits_stored_value_back_unchanged(#[case] inner: FormField, #[case] stored: Variant) {
            let mut cx = TestAppContext::single();

            let commit = submitted_commit(
                vec![same_key_optional(inner)],
                stored_cooldown(Some(stored.clone())),
                None,
                &mut cx,
            )
            .map(|commit| (commit.overrides, commit.cleared));

            assert_eq!(
                commit,
                Some((vec![(COOLDOWN_FIELD.to_owned(), stored)], Vec::new()))
            );
        }

        #[rstest]
        fn opens_off_with_empty_field_without_stored_value(
            #[values(cooldown_integer(), cooldown_duration(), cooldown_text())] inner: FormField,
            #[values(None, Some(Variant::Bool(true)), Some(Variant::Bool(false)))] stored: Option<
                Variant,
            >,
        ) {
            let mut cx = TestAppContext::single();

            let opened = opened_state(
                same_key_optional(inner),
                stored_cooldown(stored),
                COOLDOWN_FIELD,
                &mut cx,
            );

            assert_eq!(opened, (false, String::new()));
        }

        #[rstest]
        fn save_clears_stored_toggle_instead_of_blocking(
            #[values(cooldown_integer(), cooldown_duration(), cooldown_text())] inner: FormField,
            #[values(true, false)] stored: bool,
        ) {
            let mut cx = TestAppContext::single();

            let commit = submitted_commit(
                vec![same_key_optional(inner)],
                stored_cooldown(Some(Variant::Bool(stored))),
                None,
                &mut cx,
            )
            .map(|commit| (commit.overrides, commit.cleared));

            assert_eq!(commit, Some((Vec::new(), vec![COOLDOWN_FIELD.to_owned()])));
        }

        #[rstest]
        #[case::integer(
            same_key_optional(cooldown_integer()),
            stored_cooldown(Some(Variant::Int(300))),
            vec![COOLDOWN_FIELD]
        )]
        #[case::duration(
            same_key_optional(cooldown_duration()),
            stored_cooldown(Some(Variant::Int(3_600))),
            vec![COOLDOWN_FIELD]
        )]
        #[case::unit_amount(
            same_key_amount(),
            stored_amount(Variant::Int(2), Some("minutes")),
            vec![AMOUNT_FIELD, UNIT_FIELD]
        )]
        fn switching_off_clears_keys_without_toggle(
            #[case] spec: FormField,
            #[case] stored: SubActionConfig,
            #[case] cleared: Vec<&str>,
        ) {
            let mut cx = TestAppContext::single();
            let gate = spec.key().to_owned();

            let commit = submitted_commit(vec![spec], stored, Some(&gate), &mut cx)
                .map(|commit| (commit.overrides, commit.cleared));

            assert_eq!(
                commit,
                Some((
                    Vec::new(),
                    cleared.iter().map(|key| (*key).to_owned()).collect()
                ))
            );
        }

        #[gpui::test]
        fn switching_on_commits_typed_value(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open_launch(
                cx,
                launch_with(
                    vec![same_key_optional(cooldown_integer())],
                    stored_cooldown(Some(Variant::Bool(false))),
                ),
            );
            let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
            let sink = std::rc::Rc::clone(&heard);
            let _subscription = vcx.update(|_window, cx| {
                cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                    if let SubFormEvent::Commit(commit) = event {
                        *sink.borrow_mut() = Some(commit.clone());
                    }
                })
            });
            vcx.update(|_window, cx| {
                form.update(cx, |form, cx| {
                    for field in &mut form.fields {
                        match field {
                            ConfigField::Bool { value, .. } => *value = true,
                            ConfigField::Input { input, .. } => {
                                input
                                    .update(cx, |input, cx| input.set_content("45".to_owned(), cx));
                            }
                            _ => {}
                        }
                    }
                    form.submit(cx);
                })
            });

            let commit = heard
                .borrow_mut()
                .take()
                .map(|commit| (commit.overrides, commit.cleared));
            assert_eq!(
                commit,
                Some((
                    vec![(COOLDOWN_FIELD.to_owned(), Variant::Int(45))],
                    Vec::new()
                ))
            );
        }
    }

    const NAME_FIELD: &str = "name";

    fn name_spec() -> FormField {
        FormField::Text {
            key: NAME_FIELD,
            label: "Name",
            placeholder: "",
        }
    }

    fn submitted_name(
        output_name_keys: &[&str],
        typed: &str,
        cx: &mut TestAppContext,
    ) -> Option<Vec<(String, Variant)>> {
        let mut launch = launch_with(
            vec![name_spec()],
            [(NAME_FIELD.to_owned(), Variant::String(typed.to_owned()))]
                .into_iter()
                .collect(),
        );
        launch.output_name_keys = output_name_keys
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        let (form, vcx, _rt) = open_launch(cx, launch);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let sink = std::rc::Rc::clone(&heard);
        let _subscription = vcx.update(|_window, cx| {
            cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                if let SubFormEvent::Commit(commit) = event {
                    *sink.borrow_mut() = Some(commit.overrides.clone());
                }
            })
        });
        vcx.update(|_window, cx| form.update(cx, |form, cx| form.submit(cx)));
        heard.borrow_mut().take()
    }

    mod output_name {
        use super::*;

        #[rstest]
        #[case::declared_output(&[NAME_FIELD], "winner")]
        #[case::other_output(&["other_output"], "%winner%")]
        #[case::no_output(&[], "%winner%")]
        fn saves_bare_name_only_for_declared_output(
            #[case] outputs: &[&str],
            #[case] expected: &str,
        ) {
            let mut cx = TestAppContext::single();

            let overrides = submitted_name(outputs, "%winner%", &mut cx).unwrap_or_default();

            assert_eq!(
                override_for(&overrides, NAME_FIELD),
                Some(&Variant::String(expected.to_owned()))
            );
        }

        #[rstest]
        #[case::space_in_declared_output(&[NAME_FIELD], "my winner", false)]
        #[case::empty_token_in_declared_output(&[NAME_FIELD], "%%", false)]
        #[case::blank_declared_output(&[NAME_FIELD], "", true)]
        #[case::valid_declared_output(&[NAME_FIELD], "my_winner_2", true)]
        #[case::space_in_plain_field(&[], "my winner", true)]
        fn invalid_name_blocks_save_only_in_declared_output(
            #[case] outputs: &[&str],
            #[case] typed: &str,
            #[case] commits: bool,
        ) {
            let mut cx = TestAppContext::single();

            assert_eq!(submitted_name(outputs, typed, &mut cx).is_some(), commits);
        }
    }

    const ONE_BASED_FIELD: &str = "channel";

    fn one_based_spec() -> FormField {
        FormField::OneBasedInteger {
            key: ONE_BASED_FIELD,
            label: "Channel",
            count: 16,
        }
    }

    fn stored_one_based(stored: i64) -> SubActionConfig {
        SubActionConfig::from([(ONE_BASED_FIELD.to_owned(), Variant::Int(stored))])
    }

    fn typed_one_based(typed: &str, cx: &mut TestAppContext) -> Option<Vec<(String, Variant)>> {
        let (form, vcx, _rt) =
            open_launch(cx, launch_with(vec![one_based_spec()], stored_one_based(4)));
        let heard = std::rc::Rc::new(std::cell::RefCell::new(None));
        let sink = std::rc::Rc::clone(&heard);
        let _subscription = vcx.update(|_window, cx| {
            cx.subscribe(&form, move |_, event: &SubFormEvent, _| {
                if let SubFormEvent::Commit(commit) = event {
                    *sink.borrow_mut() = Some(commit.overrides.clone());
                }
            })
        });
        vcx.update(|_window, cx| {
            let input = form.read(cx).fields.iter().find_map(|field| match field {
                ConfigField::Input { input, .. } => Some(input.clone()),
                _ => None,
            });
            input
                .unwrap_or_else(|| panic!("the field builds an input"))
                .update(cx, |input, cx| input.set_content(typed.to_owned(), cx));
            form.update(cx, |form, cx| form.submit(cx));
        });
        heard.borrow_mut().take()
    }

    mod one_based_field {
        use super::*;

        #[rstest]
        #[case::first(0)]
        #[case::last(15)]
        fn keeps_stored_value_through_untouched_save(#[case] stored: i64) {
            let mut cx = TestAppContext::single();

            let overrides =
                committed_overrides(vec![one_based_spec()], stored_one_based(stored), &mut cx);

            assert_eq!(
                override_for(&overrides, ONE_BASED_FIELD),
                Some(&Variant::Int(stored))
            );
        }

        #[rstest]
        #[case::first("1", 0)]
        #[case::last("16", 15)]
        fn saves_typed_value_minus_one(#[case] typed: &str, #[case] saved: i64) {
            let mut cx = TestAppContext::single();

            let overrides = typed_one_based(typed, &mut cx).unwrap_or_default();

            assert_eq!(
                override_for(&overrides, ONE_BASED_FIELD),
                Some(&Variant::Int(saved))
            );
        }

        #[rstest]
        #[case::below_first("0")]
        #[case::past_last("17")]
        fn refuses_value_outside_shown_range(#[case] typed: &str) {
            let mut cx = TestAppContext::single();

            assert_eq!(typed_one_based(typed, &mut cx), None);
        }
    }
}
