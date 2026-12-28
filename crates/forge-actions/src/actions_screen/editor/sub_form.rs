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

#[cfg(test)]
mod tests {
    use forge_storage::MockMediaRepo;
    use forge_types::{ClipId, Variant};
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::super::tests::{screen_parts, view_with};
    use super::*;
    use crate::test_support::runtime;

    const PLAY_SOUND: &str = "soundboard.sound.play";
    const CLIP_FIELD: &str = "clip_id";

    #[derive(Default)]
    struct SavedActions(std::sync::Mutex<Vec<Action>>);

    impl SavedActions {
        fn saved(&self) -> Vec<Action> {
            self.0.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl ActionRepo for SavedActions {
        async fn list(&self) -> Result<Vec<Action>, forge_storage::StorageError> {
            Ok(Vec::new())
        }

        async fn get(&self, _: ActionId) -> Result<Option<Action>, forge_storage::StorageError> {
            Ok(None)
        }

        async fn save(&self, action: &Action) -> Result<(), forge_storage::StorageError> {
            self.0.lock().unwrap().push(action.clone());
            Ok(())
        }
        async fn telemetry(
            &self,
            _: ActionId,
        ) -> Result<forge_storage::ActionTelemetry, forge_storage::StorageError> {
            Ok(forge_storage::ActionTelemetry::default())
        }
        async fn prune_executions_before(
            &self,
            _: OffsetDateTime,
            _chunk_rows: u32,
        ) -> Result<u64, forge_storage::StorageError> {
            Ok(0)
        }

        async fn count(&self) -> Result<usize, forge_storage::StorageError> {
            Ok(forge_storage::ActionRepo::list(self).await?.len())
        }

        async fn ids_named(
            &self,
            name: &str,
        ) -> Result<Vec<forge_types::ActionId>, forge_storage::StorageError> {
            Ok(forge_storage::ActionRepo::list(self)
                .await?
                .into_iter()
                .filter(|action| action.name == name)
                .map(|action| action.id)
                .collect())
        }

        async fn record_executions(
            &self,
            _executions: &[forge_storage::ActionExecution],
        ) -> Result<(), forge_storage::StorageError> {
            Ok(())
        }

        async fn set_enabled(
            &self,
            _id: forge_types::ActionId,
            _enabled: bool,
        ) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn toggle_enabled(
            &self,
            _id: forge_types::ActionId,
        ) -> Result<Option<bool>, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn duplicate(
            &self,
            _source_id: forge_types::ActionId,
            _new_id: forge_types::ActionId,
            _new_name: &str,
        ) -> Result<(), forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn archive_reporting_cancelled_runs(
            &self,
            _id: forge_types::ActionId,
        ) -> Result<Option<u64>, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn restore(
            &self,
            _id: forge_types::ActionId,
        ) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn list_archived(
            &self,
        ) -> Result<Vec<forge_types::Action>, forge_storage::StorageError> {
            Ok(Vec::new())
        }
    }

    struct PlaySoundEditor {
        view: Entity<ActionEditor>,
        _host: Entity<ScreenActionsView>,
        saves: Arc<SavedActions>,
        rt: tokio::runtime::Runtime,
    }

    impl PlaySoundEditor {
        fn open(cx: &mut gpui::TestAppContext) -> Self {
            Self::open_storing(cx, SubActionConfig::new())
        }

        fn open_storing(cx: &mut gpui::TestAppContext, stored: SubActionConfig) -> Self {
            crate::test_support::install_language(forge_storage::Language::En);
            let rt = runtime();
            let mut sub_actions = SubActionRegistry::new();
            sub_actions
                .register(Box::new(forge_soundboard::PlaySoundRunner::new(Arc::new(
                    forge_host::test_support::SilentSoundboard,
                ))))
                .unwrap();
            let saves = Arc::new(SavedActions::default());
            let mut media = MockMediaRepo::new();
            media.expect_blob_of().returning(|_| Ok(None));
            let host = view_with(
                cx,
                &rt,
                Vec::new(),
                media,
                sub_actions,
                Arc::clone(&saves) as Arc<dyn ActionRepo>,
            );
            let view = screen_parts(cx, &host).0;
            view.update(cx, |view, cx| {
                let mut step = crate::test_support::toggled_step(PLAY_SOUND, true);
                step.config = stored;
                view.detail = Some(
                    crate::actions_screen::editor::integration_gating::tests::detail(vec![step]),
                );
                view.open_edit_sub_action(0, cx);
            });
            Self {
                view,
                _host: host,
                saves,
                rt,
            }
        }

        fn form(&self, cx: &mut gpui::TestAppContext) -> Option<Entity<EditSubActionForm>> {
            self.view
                .read_with(cx, |view, _| view.modals.sub_form.clone())
        }

        fn save(&self, cx: &mut gpui::TestAppContext, target: SubFormTarget, clip: &str) {
            self.commit(
                cx,
                SubFormCommit {
                    target,
                    kind_id: PLAY_SOUND.to_owned(),
                    overrides: vec![(CLIP_FIELD.to_owned(), Variant::String(clip.to_owned()))],
                    cleared: Vec::new(),
                    continue_on_error: false,
                    condition: None,
                    label: None,
                },
            );
        }

        fn commit(&self, cx: &mut gpui::TestAppContext, commit: SubFormCommit) {
            let form = self.form(cx).unwrap();
            form.update(cx, |_, cx| cx.emit(SubFormEvent::Commit(commit)));
            crate::test_support::settle_runtime_work(cx, &self.rt);
        }
    }

    mod commit {
        use super::*;

        #[rstest]
        #[case::edit(SubFormTarget::Edit(0))]
        #[case::add(SubFormTarget::Add)]
        fn rejected_save_keeps_dialog_open_unsaved(#[case] target: SubFormTarget) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let editor = PlaySoundEditor::open(cx);

            editor.save(cx, target, "");

            assert_eq!(
                (editor.form(cx).is_some(), editor.saves.saved().len()),
                (true, 0)
            );
        }

        #[gpui::test]
        fn accepted_save_closes_dialog_storing_clip(cx: &mut gpui::TestAppContext) {
            let editor = PlaySoundEditor::open(cx);
            let clip = ClipId::new().to_string();

            editor.save(cx, SubFormTarget::Edit(0), &clip);

            let stored = editor
                .saves
                .saved()
                .first()
                .and_then(|action| action.sub_actions.first().cloned())
                .and_then(|step| step.config.get(CLIP_FIELD).cloned());
            assert_eq!(
                (editor.form(cx).is_none(), stored),
                (true, Some(Variant::String(clip)))
            );
        }

        #[rstest]
        #[case::edit(SubFormTarget::Edit(0))]
        #[case::add(SubFormTarget::Add)]
        fn drops_cleared_keys_from_saved_step(#[case] target: SubFormTarget) {
            const COOLDOWN: &str = "cooldown_amount";
            const COOLDOWN_UNIT: &str = "cooldown_unit";
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let stored: SubActionConfig = [
                (COOLDOWN.to_owned(), Variant::Int(300)),
                (
                    COOLDOWN_UNIT.to_owned(),
                    Variant::String("minutes".to_owned()),
                ),
            ]
            .into_iter()
            .collect();
            let editor = PlaySoundEditor::open_storing(cx, stored);
            let clip = Variant::String(ClipId::new().to_string());

            editor.commit(
                cx,
                SubFormCommit {
                    target,
                    kind_id: PLAY_SOUND.to_owned(),
                    overrides: vec![
                        (CLIP_FIELD.to_owned(), clip.clone()),
                        (COOLDOWN.to_owned(), Variant::Int(5)),
                    ],
                    cleared: vec![COOLDOWN.to_owned(), COOLDOWN_UNIT.to_owned()],
                    continue_on_error: false,
                    condition: None,
                    label: None,
                },
            );

            let saved = editor
                .saves
                .saved()
                .last()
                .and_then(|action| action.sub_actions.last().cloned())
                .map(|step| step.config);
            assert_eq!(
                saved,
                Some([(CLIP_FIELD.to_owned(), clip)].into_iter().collect())
            );
        }
    }

    #[gpui::test]
    fn sub_commit_rejection_attributes_problem_to_form_field(cx: &mut gpui::TestAppContext) {
        let editor = PlaySoundEditor::open(cx);
        let form = editor.form(cx).unwrap();
        let commit = SubFormCommit {
            target: SubFormTarget::Edit(0),
            kind_id: PLAY_SOUND.to_owned(),
            overrides: vec![(CLIP_FIELD.to_owned(), Variant::String(String::new()))],
            cleared: Vec::new(),
            continue_on_error: false,
            condition: None,
            label: None,
        };

        let rejection = editor.view.read_with(cx, |view, cx| {
            view.sub_commit_rejection(&commit, &form.read(cx).field_keys())
        });

        assert_eq!(
            rejection,
            Some(StepRejection {
                field_key: Some(CLIP_FIELD.to_owned()),
                message: "Required".to_owned(),
            })
        );
    }

    fn settle(editor: &PlaySoundEditor, cx: &mut gpui::TestAppContext) {
        crate::test_support::settle_runtime_work(cx, &editor.rt);
    }

    mod save_shortcut {
        use super::*;

        fn press_save(cx: &mut gpui::TestAppContext, stored: SubActionConfig) -> PlaySoundEditor {
            let editor = PlaySoundEditor::open_storing(cx, stored);
            editor.view.update(cx, |view, cx| view.save_open_form(cx));
            settle(&editor, cx);
            editor
        }

        fn picked_clip() -> SubActionConfig {
            [(
                CLIP_FIELD.to_owned(),
                Variant::String(ClipId::new().to_string()),
            )]
            .into_iter()
            .collect()
        }

        #[gpui::test]
        fn keeps_dialog_open_when_validation_rejects(cx: &mut gpui::TestAppContext) {
            let editor = press_save(cx, SubActionConfig::new());

            assert!(editor.form(cx).is_some());
        }

        #[gpui::test]
        fn closes_dialog_when_validation_accepts(cx: &mut gpui::TestAppContext) {
            let editor = press_save(cx, picked_clip());

            assert!(editor.form(cx).is_none());
        }

        #[gpui::test]
        fn saves_nothing_for_unchanged_step(cx: &mut gpui::TestAppContext) {
            let editor = press_save(cx, picked_clip());

            assert!(editor.saves.saved().is_empty());
        }
    }

    const SENDER_OPTIONS: &[&str] = &["default", "streamer", "bot"];
    const COLOR_OPTIONS: &[&str] = &["primary", "blue"];

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn config(entries: &[(&str, &str)]) -> SubActionConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), text(value)))
            .collect()
    }

    fn choice_specs() -> Vec<FormField> {
        vec![
            FormField::Select {
                key: "sender",
                label: "Send As",
                options: SENDER_OPTIONS,
            },
            FormField::Swatch {
                key: "color",
                label: "Color",
                options: COLOR_OPTIONS,
            },
        ]
    }

    mod seed_absent_choices {
        use super::*;

        #[test]
        fn fills_absent_choices_from_defaults() {
            let defaults = config(&[("sender", "default"), ("color", "primary")]);
            let mut stored = config(&[("message", "hello")]);

            seed_absent_choices(&choice_specs(), &defaults, &mut stored);

            assert_eq!(
                stored,
                config(&[
                    ("message", "hello"),
                    ("sender", "default"),
                    ("color", "primary")
                ])
            );
        }

        #[test]
        fn keeps_stored_choices() {
            let defaults = config(&[("sender", "default"), ("color", "primary")]);
            let mut stored = config(&[("sender", "bot"), ("color", "blue")]);

            seed_absent_choices(&choice_specs(), &defaults, &mut stored);

            assert_eq!(stored, config(&[("sender", "bot"), ("color", "blue")]));
        }

        #[test]
        fn leaves_choice_without_default_absent() {
            let mut stored = SubActionConfig::new();

            seed_absent_choices(&choice_specs(), &SubActionConfig::new(), &mut stored);

            assert!(stored.is_empty());
        }

        #[test]
        fn ignores_every_non_static_choice_field() {
            let fields = [
                FormField::Text {
                    key: "text",
                    label: "Field",
                    placeholder: "",
                },
                FormField::DynamicSelect {
                    key: "dynamic",
                    label: "Field",
                    options_key: "rewards",
                },
                FormField::DependentSelect {
                    key: "dependent",
                    label: "Field",
                    options_prefix: "sources",
                    depends_on: "scene",
                },
                FormField::Optional {
                    key: "optional",
                    label: "Field",
                    inner: Box::new(FormField::Select {
                        key: "field",
                        label: "Field",
                        options: SENDER_OPTIONS,
                    }),
                },
            ];
            let defaults = config(&[
                ("text", "default"),
                ("dynamic", "default"),
                ("dependent", "default"),
                ("optional", "default"),
                ("field", "default"),
            ]);
            let mut stored = SubActionConfig::new();

            seed_absent_choices(&fields, &defaults, &mut stored);

            assert!(stored.is_empty(), "{stored:?}");
        }
    }
}
