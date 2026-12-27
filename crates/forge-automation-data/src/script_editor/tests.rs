use super::console::{LogTag, ScriptConsole};
use super::document::ScriptDocument;
use super::document::input_parsing::{
    ARRAY_INPUT_EXAMPLE, DATETIME_INPUT_EXAMPLE, OBJECT_INPUT_EXAMPLE, ScriptInputReason,
    ScriptInputRejection, input_syntax_example, parse_input_to_variant,
};
use super::list::{PendingRename, RowMenu, ScriptList};
use super::*;
use crate::script_lifecycle::delete_hint;
use forge_components::ToastKind;
use forge_storage::Language;
use forge_storage::{ScriptRecord, ScriptReferences, ScriptRepo};
use forge_types::{ActionId, ScriptContract, ScriptId, Variant, VariantKind};
use forge_ui_base::Loadable;
use forge_ui_base::RepoFailure;
use forge_ui_base::Screen;
use gpui::TestAppContext;
use std::collections::BTreeMap;
use time::OffsetDateTime;

fn list_of(view: &Entity<ScriptEditorView>, cx: &TestAppContext) -> Entity<ScriptList> {
    view.read_with(cx, |view, _| view.parts().0)
}

fn document_of(view: &Entity<ScriptEditorView>, cx: &TestAppContext) -> Entity<ScriptDocument> {
    view.read_with(cx, |view, _| view.parts().1)
}

fn console_lines(
    view: &Entity<ScriptEditorView>,
    tag: fn(&LogTag) -> bool,
    cx: &TestAppContext,
) -> usize {
    let console: Entity<ScriptConsole> =
        document_of(view, cx).read_with(cx, |document, _| document.console());
    console.read_with(cx, |console, _| {
        console.lines.iter().filter(|line| tag(&line.tag)).count()
    })
}

fn parse(kind: VariantKind, raw: &str) -> Result<Variant, String> {
    crate::test_support::install_language(forge_storage::Language::En);
    parse_input_to_variant("amount", kind, raw).map_err(|e| e.user_message())
}

fn rejection(kind: VariantKind, raw: &str, language: forge_storage::Language) -> String {
    crate::test_support::install_language(language);
    without_isolates(
        &parse_input_to_variant("amount", kind, raw)
            .unwrap_err()
            .user_message(),
    )
}

fn without_isolates(text: &str) -> String {
    text.replace(crate::test_support::FORMAT_ISOLATES, "")
}

mod input_parsing {
    use rstest::rstest;

    use super::*;

    fn object_of_one() -> Variant {
        Variant::Object(BTreeMap::from([(
            "key".to_owned(),
            Variant::String("value".into()),
        )]))
    }

    #[rstest]
    #[case::int(VariantKind::Int, " 42 ", Variant::Int(42))]
    #[case::negative_int(VariantKind::Int, "-7", Variant::Int(-7))]
    #[case::float(VariantKind::Float, " 1.5", Variant::float(1.5).unwrap())]
    #[case::bool_true(VariantKind::Bool, "true", Variant::Bool(true))]
    #[case::bool_false_padded(VariantKind::Bool, " false ", Variant::Bool(false))]
    #[case::array(
        VariantKind::Array,
        " [12, 13, 14] ",
        Variant::Array(vec![Variant::Int(12), Variant::Int(13), Variant::Int(14)])
    )]
    #[case::empty_array(VariantKind::Array, "[]", Variant::Array(vec![]))]
    #[case::object(VariantKind::Object, r#"{"key": "value"}"#, object_of_one())]
    #[case::empty_object(VariantKind::Object, "{}", Variant::Object(BTreeMap::new()))]
    #[case::datetime(
        VariantKind::Datetime,
        " 1970-01-01T00:00:00Z ",
        Variant::Datetime(OffsetDateTime::UNIX_EPOCH)
    )]
    fn accepts_well_formed_value(
        #[case] kind: VariantKind,
        #[case] raw: &str,
        #[case] expected: Variant,
    ) {
        assert_eq!(parse(kind, raw), Ok(expected));
    }

    #[test]
    fn keeps_string_whitespace() {
        assert_eq!(
            parse(VariantKind::String, "  padded  "),
            Ok(Variant::String("  padded  ".into()))
        );
    }

    #[rstest]
    #[case::int_empty(VariantKind::Int, "")]
    #[case::int_fraction(VariantKind::Int, "1.5")]
    #[case::int_overflow(VariantKind::Int, "9223372036854775808")]
    #[case::float_comma(VariantKind::Float, "1,5")]
    #[case::float_empty(VariantKind::Float, "")]
    #[case::bool_uppercase(VariantKind::Bool, "TRUE")]
    #[case::bool_digit(VariantKind::Bool, "1")]
    #[case::array_unclosed(VariantKind::Array, "[1,")]
    #[case::array_scalar(VariantKind::Array, "12")]
    #[case::array_trailing_text(VariantKind::Array, "[1, 2] trailing")]
    #[case::object_not_json(VariantKind::Object, "not json")]
    #[case::object_array(VariantKind::Object, "[1, 2]")]
    #[case::datetime_no_offset(VariantKind::Datetime, "2026-01-31T18:04:00")]
    fn rejection_names_field(#[case] kind: VariantKind, #[case] raw: &str) {
        let err = parse(kind, raw).unwrap_err();

        assert!(err.contains("amount"), "{err}");
    }

    #[rstest]
    #[case::nan("NaN")]
    #[case::inf("inf")]
    #[case::neg_inf("-inf")]
    fn rejects_non_finite_float(#[case] raw: &str) {
        let err = parse(VariantKind::Float, raw).unwrap_err();

        assert!(err.contains("invalid float"), "{err}");
    }

    #[rstest]
    #[case::object_for_array(
        VariantKind::Array,
        r#"{"key": "value"}"#,
        "a JSON array",
        ARRAY_INPUT_EXAMPLE
    )]
    #[case::array_for_object(
        VariantKind::Object,
        "[12, 13, 14]",
        "a JSON object",
        OBJECT_INPUT_EXAMPLE
    )]
    fn wrong_json_kind_names_shape_with_example(
        #[case] kind: VariantKind,
        #[case] raw: &str,
        #[case] shape: &str,
        #[case] example: &str,
    ) {
        let err = parse(kind, raw).unwrap_err();

        assert!(err.contains(shape) && err.contains(example), "{err}");
    }

    #[test]
    fn reports_value_rejection_instead_of_syntax_example() {
        let err = parse(VariantKind::Array, "[1, null]").unwrap_err();

        assert!(
            err.contains("null is not a supported Variant value")
                && !err.contains(ARRAY_INPUT_EXAMPLE),
            "{err}"
        );
    }

    #[test]
    fn keeps_type_value_keyed_object_as_plain_object() {
        let parsed = parse(VariantKind::Object, r#"{"type": "int", "value": 7}"#).unwrap();

        assert_eq!(parsed.as_object().map(BTreeMap::len), Some(2), "{parsed:?}");
    }

    #[test]
    fn syntax_example_parses_as_its_kind() {
        for kind in VariantKind::ALL {
            let Some(example) = input_syntax_example(kind) else {
                continue;
            };
            let parsed = parse(kind, example).unwrap();
            assert_eq!(VariantKind::from_variant(&parsed), kind, "{example}");
        }
    }

    fn datetime_en() -> String {
        format!("`amount` must be an RFC3339 timestamp, e.g. `{DATETIME_INPUT_EXAMPLE}`")
    }

    fn datetime_uk() -> String {
        format!("`amount` має бути часовою позначкою RFC3339, наприклад `{DATETIME_INPUT_EXAMPLE}`")
    }

    fn array_en() -> String {
        format!("`amount` must be a JSON array, e.g. `{ARRAY_INPUT_EXAMPLE}`")
    }

    fn array_uk() -> String {
        format!("`amount` має бути масивом JSON, наприклад `{ARRAY_INPUT_EXAMPLE}`")
    }

    fn object_en() -> String {
        format!("`amount` must be a JSON object, e.g. `{OBJECT_INPUT_EXAMPLE}`")
    }

    fn object_uk() -> String {
        format!("`amount` має бути об'єктом JSON, наприклад `{OBJECT_INPUT_EXAMPLE}`")
    }

    #[rstest]
    #[case::int_en(VariantKind::Int, "x", Language::En, "`amount` must be an integer".to_owned())]
    #[case::int_uk(VariantKind::Int, "x", Language::Uk, "`amount` має бути цілим числом".to_owned())]
    #[case::float_en(VariantKind::Float, "x", Language::En, "`amount` must be a number".to_owned())]
    #[case::float_uk(VariantKind::Float, "x", Language::Uk, "`amount` має бути числом".to_owned())]
    #[case::bool_en(
        VariantKind::Bool,
        "x",
        Language::En,
        "`amount` must be `true` or `false`".to_owned()
    )]
    #[case::bool_uk(
        VariantKind::Bool,
        "x",
        Language::Uk,
        "`amount` має бути `true` або `false`".to_owned()
    )]
    #[case::datetime_en(VariantKind::Datetime, "x", Language::En, datetime_en())]
    #[case::datetime_uk(VariantKind::Datetime, "x", Language::Uk, datetime_uk())]
    #[case::array_en(VariantKind::Array, "{}", Language::En, array_en())]
    #[case::array_uk(VariantKind::Array, "{}", Language::Uk, array_uk())]
    #[case::object_en(VariantKind::Object, "x", Language::En, object_en())]
    #[case::object_uk(VariantKind::Object, "x", Language::Uk, object_uk())]
    fn rejection_reads_in_active_language(
        #[case] kind: VariantKind,
        #[case] raw: &str,
        #[case] language: Language,
        #[case] expected: String,
    ) {
        assert_eq!(rejection(kind, raw, language), expected);
    }

    #[rstest]
    #[case::en(Language::En)]
    #[case::uk(Language::Uk)]
    fn invalid_reason_shown_verbatim(#[case] language: Language) {
        crate::test_support::install_language(language);

        let shown = ScriptInputRejection::new(
            "amount",
            ScriptInputReason::Invalid("float is not finite".to_owned()),
        )
        .user_message();

        assert_eq!(without_isolates(&shown), "`amount`: float is not finite");
    }
}

mod editing {
    use forge_components::{Density, ThemeId};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_storage::MockScriptRepo;
    use forge_storage::{Language, StorageError};
    use forge_types::IntegrationId;
    use gpui::{AnyWindowHandle, AppContext, TestAppContext};

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        NullEventLogRepo, pump, pump_until, runtime, test_backend_with_scripts,
        test_backend_with_scripts_and_actions,
    };
    use forge_components::Presentation;
    use forge_ui_base::ScreenShortcuts;
    use forge_ui_base::UnsavedWorkHandle;
    use forge_ui_base::{LeaveTarget, NavigationGuard};

    const SAVED_BODY: &str = "let greeting = \"hi\";";
    const EDITED_BODY: &str = "let greeting = \"hello\";";
    const BROKEN_BODY: &str = "let greeting = ;";

    struct NothingDisabled;

    impl IntegrationAvailability for NothingDisabled {
        fn is_disabled(&self, _: &IntegrationId) -> bool {
            false
        }
    }

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    enum Store {
        Accepts,
        Fails,
        NeverCalled,
        Counted(Arc<AtomicUsize>),
    }

    fn repo(store: Store) -> MockScriptRepo {
        let mut repo = MockScriptRepo::new();
        repo.expect_list().returning(|| Ok(Vec::new()));
        repo.expect_telemetry().returning(|_| {
            Err(StorageError::NotFound {
                key: "telemetry".to_owned(),
            })
        });
        match store {
            Store::Accepts => {
                repo.expect_save().times(1).returning(|_| Ok(()));
            }
            Store::Fails => {
                repo.expect_save().times(1).returning(|_| {
                    Err(StorageError::Connection {
                        reason: "disk full".to_owned(),
                    })
                });
            }
            Store::NeverCalled => {
                repo.expect_save().never();
            }
            Store::Counted(stores) => {
                repo.expect_save().returning(move |_| {
                    stores.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                });
            }
        }
        repo
    }

    fn record() -> ScriptRecord {
        let now = OffsetDateTime::now_utc();
        ScriptRecord {
            id: ScriptId::new(),
            name: "greet".to_owned(),
            body: SAVED_BODY.to_owned(),
            contract: ScriptContract::default(),
            enabled: true,
            created_at: now,
            last_modified: now,
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        view: Entity<ScriptEditorView>,
        guard: NavigationGuard,
    }

    impl Rig {
        fn mount(cx: &mut TestAppContext, store: Store) -> Self {
            install_language(Language::En);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = runtime();
            let bus = {
                let _entered = rt.enter();
                EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                )
            };
            let backend = test_backend_with_scripts(Arc::new(repo(store))).with_stub_actions();
            let handle = rt.handle().clone();
            let view = cx.new(|cx| {
                ScriptEditorView::new(
                    backend,
                    Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
                    bus,
                    Arc::new(NothingDisabled),
                    handle,
                    cx,
                )
            });
            document_of(&view, cx).update(cx, |document, cx| {
                document.apply_script_opened(Ok(record()), cx);
            });
            let window: AnyWindowHandle = cx.add_window(|_, _| Blank).into();
            let mut guard = NavigationGuard::new(window);
            guard.watch(Some(UnsavedWorkHandle::new(view.clone())));
            let rig = Self { rt, view, guard };
            rig.settle(cx);
            rig
        }

        fn settle(&self, cx: &mut TestAppContext) {
            pump(&self.rt);
            pump_until(&self.rt, || {
                cx.run_until_parked();
                !self.saving(cx)
            });
        }

        fn type_body(&self, body: &str, cx: &mut TestAppContext) {
            let body = body.to_owned();
            document_of(&self.view, cx).update(cx, |view, cx| {
                view.code_input
                    .update(cx, |area, cx| area.set_content(body, cx));
            });
            cx.run_until_parked();
        }

        fn body(&self, cx: &mut TestAppContext) -> String {
            document_of(&self.view, cx)
                .read_with(cx, |view, cx| view.code_input.read(cx).content().to_owned())
        }

        fn unsaved(&self, cx: &mut TestAppContext) -> bool {
            self.view
                .read_with(cx, |view, cx| view.has_unsaved_work(cx))
        }

        fn saving(&self, cx: &mut TestAppContext) -> bool {
            self.view
                .read_with(cx, |view, cx| view.is_saving_unsaved_work(cx))
        }

        fn save_and_leave(&mut self, cx: &mut TestAppContext) -> Option<LeaveTarget> {
            self.guard.ask(LeaveTarget::Screen(Screen::Home));
            cx.update(|cx| self.guard.save(cx))
        }
    }

    struct ShellHosting {
        editor: Entity<ScriptEditorView>,
        focus: gpui::FocusHandle,
        shell_saves: Arc<AtomicUsize>,
    }

    impl Render for ShellHosting {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let shell_saves = Arc::clone(&self.shell_saves);
            div()
                .key_context(forge_ui_base::SHELL_CONTEXT)
                .track_focus(&self.focus)
                .on_action(move |_: &forge_ui_base::SaveFocused, _, _| {
                    shell_saves.fetch_add(1, Ordering::SeqCst);
                })
                .size_full()
                .child(self.editor.clone())
        }
    }

    fn press_save_chord(
        rig: &Rig,
        cx: &mut TestAppContext,
        in_code_editor: bool,
    ) -> Arc<AtomicUsize> {
        cx.update(forge_ui_base::register_key_bindings);
        let shell_saves = Arc::new(AtomicUsize::new(0));
        let hosted = rig.view.clone();
        let counted = Arc::clone(&shell_saves);
        let window = cx.add_window(|_, cx| ShellHosting {
            editor: hosted,
            focus: cx.focus_handle(),
            shell_saves: counted,
        });
        let vcx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            if in_code_editor {
                let document = rig.view.read(cx).parts().1;
                let editor = document.read(cx).code_input.clone();
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            } else {
                let focus = window
                    .root::<ShellHosting>()
                    .flatten()
                    .map(|host| host.read(cx).focus.clone());
                if let Some(focus) = focus {
                    window.focus(&focus, cx);
                }
            }
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("secondary-s");
        rig.settle(cx);
        shell_saves
    }

    fn started_runs(rig: &Rig, cx: &mut TestAppContext) -> usize {
        console_lines(&rig.view, |tag| matches!(tag, LogTag::Run), cx)
    }

    mod list_load {
        use super::*;

        #[gpui::test]
        fn logs_failure_when_action_list_fails(cx: &mut TestAppContext) {
            install_language(Language::En);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = runtime();
            let bus = {
                let _entered = rt.enter();
                EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                )
            };
            let mut actions = forge_storage::MockActionRepo::new();
            actions.expect_list().returning(|| {
                Err(StorageError::Connection {
                    reason: "disk full".to_owned(),
                })
            });
            let backend = test_backend_with_scripts_and_actions(
                Arc::new(repo(Store::NeverCalled)),
                Arc::new(actions),
            );
            let handle = rt.handle().clone();
            let view = cx.new(|cx| {
                ScriptEditorView::new(
                    backend,
                    Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default())),
                    bus,
                    Arc::new(NothingDisabled),
                    handle,
                    cx,
                )
            });

            pump_until(&rt, || {
                cx.run_until_parked();
                !list_of(&view, cx)
                    .read_with(cx, |list, _| matches!(list.list_load, Loadable::Loading))
            });

            let failures = console_lines(&view, |tag| matches!(tag, LogTag::Err), cx);
            assert_eq!(failures, 1);
        }
    }

    mod unsaved {
        use super::*;

        #[gpui::test]
        fn reports_nothing_unsaved_after_open(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, Store::NeverCalled);

            assert!(!rig.unsaved(cx));
        }

        #[gpui::test]
        fn reports_edit_of_open_script_as_unsaved(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, Store::NeverCalled);

            rig.type_body(EDITED_BODY, cx);

            assert!(rig.unsaved(cx));
        }
    }

    mod discard {
        use super::*;

        #[gpui::test]
        fn restores_saved_body(cx: &mut TestAppContext) {
            let mut rig = Rig::mount(cx, Store::NeverCalled);
            rig.type_body(EDITED_BODY, cx);
            rig.guard.ask(LeaveTarget::Screen(Screen::Home));

            let released = cx.update(|cx| rig.guard.discard(cx));
            cx.run_until_parked();

            assert_eq!(
                (released, rig.body(cx), rig.unsaved(cx)),
                (
                    Some(LeaveTarget::Screen(Screen::Home)),
                    SAVED_BODY.to_owned(),
                    false
                )
            );
        }
    }

    mod save_and_leave {
        use super::*;
        use rstest::rstest;

        #[gpui::test]
        fn refuses_when_syntax_error(cx: &mut TestAppContext) {
            let mut rig = Rig::mount(cx, Store::NeverCalled);
            rig.type_body(BROKEN_BODY, cx);

            let released = rig.save_and_leave(cx);
            rig.settle(cx);

            assert_eq!(
                (released, rig.unsaved(cx), rig.body(cx)),
                (None, true, BROKEN_BODY.to_owned())
            );
        }

        #[rstest]
        #[case::accepted(Store::Accepts, Some(LeaveTarget::Screen(Screen::Home)))]
        #[case::failed(Store::Fails, None)]
        fn releases_by_store_outcome(#[case] store: Store, #[case] expected: Option<LeaveTarget>) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let mut rig = Rig::mount(cx, store);
            rig.type_body(EDITED_BODY, cx);

            let on_click = rig.save_and_leave(cx);
            let storing = rig.saving(cx);
            let while_storing = cx.update(|cx| rig.guard.settle(cx));
            rig.settle(cx);
            let settled = cx.update(|cx| rig.guard.settle(cx));

            assert_eq!(
                (on_click, storing, while_storing, rig.saving(cx), settled),
                (None, true, None, false, expected)
            );
        }
    }

    mod start_saving {
        use super::*;

        #[gpui::test]
        fn ignores_request_while_storing(cx: &mut TestAppContext) {
            let stores = Arc::new(AtomicUsize::new(0));
            let rig = Rig::mount(cx, Store::Counted(Arc::clone(&stores)));
            rig.type_body(EDITED_BODY, cx);

            let asked = [(); 2].map(|()| {
                rig.view
                    .update(cx, |view, cx| view.start_saving_unsaved_work(cx))
            });
            rig.settle(cx);

            assert_eq!(
                (asked, stores.load(Ordering::SeqCst), rig.unsaved(cx)),
                ([true, true], 1, false)
            );
        }
    }

    mod save_chord {
        use super::*;

        #[gpui::test]
        fn code_editor_saves_script_not_shell(cx: &mut TestAppContext) {
            let stores = Arc::new(AtomicUsize::new(0));
            let rig = Rig::mount(cx, Store::Counted(Arc::clone(&stores)));
            rig.type_body(EDITED_BODY, cx);

            let shell_saves = press_save_chord(&rig, cx, true);

            assert_eq!(
                (
                    shell_saves.load(Ordering::SeqCst),
                    stores.load(Ordering::SeqCst)
                ),
                (0, 1)
            );
        }

        #[gpui::test]
        fn outside_editor_reaches_shell(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, Store::NeverCalled);

            let shell_saves = press_save_chord(&rig, cx, false);

            assert_eq!(shell_saves.load(Ordering::SeqCst), 1);
        }
    }

    mod save_shortcut {
        use super::*;

        fn stores_after_shortcut(cx: &mut TestAppContext, delete_prompt: bool) -> usize {
            let stores = Arc::new(AtomicUsize::new(0));
            let rig = Rig::mount(cx, Store::Counted(Arc::clone(&stores)));
            rig.type_body(EDITED_BODY, cx);
            if delete_prompt {
                list_of(&rig.view, cx)
                    .update(cx, |list, _| list.pending_delete.request(ScriptId::new()));
            }

            rig.view.update(cx, |view, cx| view.save_shortcut(cx));
            rig.settle(cx);

            stores.load(Ordering::SeqCst)
        }

        #[gpui::test]
        fn stores_edited_script(cx: &mut TestAppContext) {
            assert_eq!(stores_after_shortcut(cx, false), 1);
        }

        #[gpui::test]
        fn stores_nothing_while_delete_prompt_shows(cx: &mut TestAppContext) {
            assert_eq!(stores_after_shortcut(cx, true), 0);
        }
    }

    mod run_shortcut {
        use super::*;

        fn runs_after_shortcut(cx: &mut TestAppContext, delete_prompt: bool) -> usize {
            let rig = Rig::mount(cx, Store::NeverCalled);
            if delete_prompt {
                list_of(&rig.view, cx)
                    .update(cx, |list, _| list.pending_delete.request(ScriptId::new()));
            }

            rig.view.update(cx, |view, cx| view.run_shortcut(cx));

            started_runs(&rig, cx)
        }

        #[gpui::test]
        fn runs_open_script(cx: &mut TestAppContext) {
            assert_eq!(runs_after_shortcut(cx, false), 1);
        }

        #[gpui::test]
        fn runs_nothing_while_delete_prompt_shows(cx: &mut TestAppContext) {
            assert_eq!(runs_after_shortcut(cx, true), 0);
        }

        #[gpui::test]
        fn ignores_run_while_in_flight(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, Store::NeverCalled);

            rig.view.update(cx, |view, cx| {
                view.run_shortcut(cx);
                view.run_shortcut(cx);
            });

            assert_eq!(started_runs(&rig, cx), 1);
        }

        #[gpui::test]
        fn accepts_run_after_finish(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, Store::NeverCalled);
            rig.view.update(cx, |view, cx| view.run_shortcut(cx));
            document_of(&rig.view, cx).update(cx, |document, cx| {
                document.apply_run_finished(Err(RepoFailure::operation("stopped")), cx);
            });

            rig.view.update(cx, |view, cx| view.run_shortcut(cx));

            assert_eq!(started_runs(&rig, cx), 2);
        }
    }
}

mod lifecycle {
    use forge_components::{Density, Presentation, ThemeId, Toasts};
    use forge_storage::{Language, ScriptReferrer};
    use forge_types::IntegrationId;
    use gpui::{AnyWindowHandle, AppContext, TestAppContext};

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        MemoryScripts, NullEventLogRepo, runtime, test_backend_with_scripts,
    };

    const OLD_NAME: &str = "greet";
    const NEW_NAME: &str = "welcome";
    const BODY: &str = "let greeting = 1;";

    struct NothingDisabled;

    impl IntegrationAvailability for NothingDisabled {
        fn is_disabled(&self, _: &IntegrationId) -> bool {
            false
        }
    }

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct EditorHost(Entity<ScriptEditorView>);

    impl Render for EditorHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    fn referrer(name: &str) -> ScriptReferrer {
        ScriptReferrer {
            action_id: ActionId::new(),
            action_name: name.to_owned(),
        }
    }

    fn references(literal: &[&str], templated: &[&str]) -> ScriptReferences {
        ScriptReferences {
            literal: literal.iter().map(|n| referrer(n)).collect(),
            templated: templated.iter().map(|n| referrer(n)).collect(),
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        view: Entity<ScriptEditorView>,
        scripts: Arc<MemoryScripts>,
        registry: Arc<ScriptCatalog>,
        id: ScriptId,
    }

    impl Rig {
        fn mount(cx: &mut TestAppContext, uses: ScriptReferences) -> Self {
            install_language(Language::En);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
                cx.set_global(Toasts::new());
            });
            let rt = runtime();
            let now = OffsetDateTime::now_utc();
            let id = ScriptId::new();
            let scripts = Arc::new(
                MemoryScripts::holding([ScriptRecord {
                    id,
                    name: OLD_NAME.to_owned(),
                    body: BODY.to_owned(),
                    contract: ScriptContract::default(),
                    enabled: true,
                    created_at: now,
                    last_modified: now,
                }])
                .referenced_by(OLD_NAME, uses),
            );
            let registry = Arc::new(ScriptCatalog::new(forge_engine::ScriptApiDeps::default()));
            rt.block_on(registry.load_all(scripts.as_ref())).unwrap();
            let bus = {
                let _entered = rt.enter();
                EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                )
            };
            let backend = test_backend_with_scripts(Arc::clone(&scripts) as Arc<dyn ScriptRepo>)
                .with_stub_actions();
            let handle = rt.handle().clone();
            let shared = Arc::clone(&registry);
            let view = cx.new(|cx| {
                ScriptEditorView::new(backend, shared, bus, Arc::new(NothingDisabled), handle, cx)
            });
            let rig = Self {
                rt,
                view,
                scripts,
                registry,
                id,
            };
            rig.settle(cx);
            rig
        }

        fn settle(&self, cx: &mut TestAppContext) {
            crate::test_support::settle_runtime_work(cx, &self.rt);
        }

        fn open_row_menu(&self, cx: &mut TestAppContext) -> gpui::VisualTestContext {
            let hosted = self.view.clone();
            let window = cx.add_window(|_, _| EditorHost(hosted));
            let mut vcx = gpui::VisualTestContext::from_window(window.into(), cx);
            let list = self.view.read_with(&vcx, |view, _| view.parts().0);
            list.update(&mut vcx, |view, cx| {
                view.row_menu = Some(RowMenu {
                    id: self.id,
                    position: gpui::Point::default(),
                });
                cx.notify();
            });
            vcx.run_until_parked();
            vcx
        }

        fn row_menu_is_open(&self, cx: &mut TestAppContext) -> bool {
            list_of(&self.view, cx).read_with(cx, |view, _| view.row_menu.is_some())
        }

        fn runnable(&self, name: &str) -> bool {
            self.rt.block_on(self.registry.get_by_name(name)).is_some()
        }

        fn listed(&self, cx: &mut TestAppContext) -> Vec<String> {
            list_of(&self.view, cx).read_with(cx, |view, _| {
                view.scripts.iter().map(|e| e.name.clone()).collect()
            })
        }

        fn stage(&self, found: ScriptReferences, cx: &mut TestAppContext) {
            let id = self.id;
            list_of(&self.view, cx).update(cx, |view, cx| {
                view.stage_rename(
                    PendingRename {
                        id,
                        old_name: OLD_NAME.to_owned(),
                        new_name: NEW_NAME.to_owned(),
                        references: ScriptReferences::default(),
                    },
                    Ok(found),
                    cx,
                );
            });
            self.settle(cx);
        }

        fn prompting_rename(&self, cx: &mut TestAppContext) -> bool {
            list_of(&self.view, cx).read_with(cx, |view, _| view.pending_rename.is_some())
        }
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| (t.kind, t.message.to_string()))
                .collect()
        })
    }

    fn press_undo(cx: &mut TestAppContext) {
        let action = cx.update(|cx| {
            let toasts = cx.global_mut::<Toasts>();
            let id = toasts
                .items()
                .iter()
                .find(|t| t.kind == ToastKind::Undo)
                .map(|t| t.id)
                .expect("an undo toast");
            toasts
                .take(id)
                .and_then(|t| t.action)
                .expect("an undo action")
        });
        let window: AnyWindowHandle = cx.add_window(|_, _| Blank).into();
        cx.update(|cx| {
            cx.update_window(window, |_, window, cx| (action.on_action)(window, cx))
                .unwrap();
        });
    }

    mod row_menu {
        use super::*;

        #[gpui::test]
        fn escape_closes_menu(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, ScriptReferences::default());
            let mut vcx = rig.open_row_menu(cx);

            vcx.simulate_keystrokes("escape");

            assert!(!rig.row_menu_is_open(cx));
        }

        #[gpui::test]
        fn keeps_focus_moved_by_command_on_close(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, ScriptReferences::default());
            let mut vcx = rig.open_row_menu(cx);
            let command_focus = vcx.update(|_, cx| cx.focus_handle());

            vcx.update(|window, cx| window.focus(&command_focus, cx));
            let list = rig.view.read_with(&vcx, |view, _| view.parts().0);
            list.update(&mut vcx, |view, cx| {
                view.row_menu = None;
                cx.notify();
            });
            vcx.run_until_parked();

            assert!(vcx.update(|window, _| command_focus.is_focused(window)));
        }
    }

    mod rename {
        use super::*;
        use rstest::rstest;

        #[gpui::test]
        fn cancel_keeps_old_name(cx: &mut TestAppContext) {
            let uses = references(&["Greeter"], &[]);
            let rig = Rig::mount(cx, uses.clone());
            rig.stage(uses, cx);

            list_of(&rig.view, cx).update(cx, |view, cx| view.cancel_pending_rename(cx));
            rig.settle(cx);

            assert_eq!(
                (
                    rig.prompting_rename(cx),
                    rig.scripts.live_names(),
                    rig.runnable(OLD_NAME)
                ),
                (false, vec![OLD_NAME.to_owned()], true)
            );
        }

        #[gpui::test]
        fn applies_immediately_when_unused(cx: &mut TestAppContext) {
            let uses = references(&[], &[]);
            let rig = Rig::mount(cx, uses.clone());

            rig.stage(uses, cx);

            assert_eq!(
                (rig.prompting_rename(cx), rig.scripts.live_names()),
                (false, vec![NEW_NAME.to_owned()])
            );
        }

        #[rstest]
        #[case::named_by_action(references(&["Greeter"], &[]))]
        #[case::picked_by_variable(references(&[], &["Picker"]))]
        fn prompts_when_used(#[case] uses: ScriptReferences) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rig = Rig::mount(cx, uses.clone());

            rig.stage(uses, cx);

            assert_eq!(
                (rig.prompting_rename(cx), rig.scripts.live_names()),
                (true, vec![OLD_NAME.to_owned()])
            );
        }

        fn confirmed(cx: &mut TestAppContext) -> Rig {
            let uses = references(&["Greeter", "Welcomer"], &["Picker"]);
            let rig = Rig::mount(cx, uses.clone());
            rig.stage(uses, cx);

            list_of(&rig.view, cx).update(cx, |view, cx| view.confirm_pending_rename(cx));
            rig.settle(cx);
            rig
        }

        #[gpui::test]
        fn confirm_renames_everywhere(cx: &mut TestAppContext) {
            let rig = confirmed(cx);

            assert_eq!(
                (
                    rig.scripts.live_names(),
                    rig.listed(cx),
                    rig.runnable(NEW_NAME),
                    rig.runnable(OLD_NAME),
                ),
                (
                    vec![NEW_NAME.to_owned()],
                    vec![NEW_NAME.to_owned()],
                    true,
                    false
                )
            );
        }

        #[gpui::test]
        fn confirm_toasts_updated_count_with_hand_check_names(cx: &mut TestAppContext) {
            let _rig = confirmed(cx);

            let raised = toasts(cx);

            assert_eq!(
                raised.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
                vec![ToastKind::Success, ToastKind::Warn]
            );
            assert!(
                raised[0].1.contains('2') && raised[1].1.contains("Picker"),
                "{raised:?}"
            );
        }
    }

    mod delete {
        use super::*;

        #[gpui::test]
        fn prompt_names_every_referrer(cx: &mut TestAppContext) {
            let rig = Rig::mount(cx, references(&["Greeter", "Welcomer"], &["Picker"]));
            let id = rig.id;

            list_of(&rig.view, cx).update(cx, |view, cx| view.request_delete(id, cx));
            rig.settle(cx);

            let hint = list_of(&rig.view, cx)
                .read_with(cx, |view, _| delete_hint(view.delete_referrers.as_ref()));
            for name in ["Greeter", "Welcomer", "Picker"] {
                assert!(hint.contains(name), "{name} missing from {hint:?}");
            }
        }

        fn deleted(cx: &mut TestAppContext) -> Rig {
            let rig = Rig::mount(cx, ScriptReferences::default());
            let id = rig.id;
            list_of(&rig.view, cx).update(cx, |view, cx| view.request_delete(id, cx));
            rig.settle(cx);

            list_of(&rig.view, cx).update(cx, |view, cx| view.confirm_delete(cx));
            rig.settle(cx);
            rig
        }

        #[gpui::test]
        fn archives_script_out_of_reach(cx: &mut TestAppContext) {
            let rig = deleted(cx);

            assert_eq!(
                (
                    rig.scripts.archived_ids(),
                    rig.listed(cx),
                    rig.runnable(OLD_NAME)
                ),
                (vec![rig.id], Vec::new(), false)
            );
        }

        #[gpui::test]
        fn undo_restores_script(cx: &mut TestAppContext) {
            let rig = deleted(cx);

            press_undo(cx);
            rig.settle(cx);

            assert_eq!(
                (
                    rig.scripts.archived_ids(),
                    rig.listed(cx),
                    rig.runnable(OLD_NAME)
                ),
                (Vec::new(), vec![OLD_NAME.to_owned()], true)
            );
        }
    }
}
