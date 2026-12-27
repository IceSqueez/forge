use super::choice_feed::{ChoiceFeed, ChoiceHost, start_option_choices};
use super::{TriggerInstanceRow, TriggerScreenDeps, on_repo_error, save_then_list};
use forge_components::focus_inside_modal;
use forge_components::{
    ActivePresentation, ForgePalette, GridPicker, GridPickerArt, GridPickerConfig, GridPickerEvent,
    GridPickerSubtitle, Icon, overlay, tr,
};
use forge_form_kit::build_kind_groups;
use forge_form_kit::{StoredFavorites, bind_picker, follow_picker_event};
use forge_form_kit::{TriggerFillForm, TriggerFillFormEvent, TriggerFillIds, TriggerFillSeed};
use forge_host::BuiltinRegistry;
use forge_types::TriggerInstanceId;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, SharedString, Subscription, Window, prelude::*,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

const FILL_IDS: TriggerFillIds = TriggerFillIds {
    field: "triggers-create-field",
    back: "triggers-create-back",
    cancel: "triggers-create-cancel",
    submit: "triggers-create-submit",
    close: "triggers-create-close",
    scrim: "triggers-create-scrim",
};

enum CreateStage {
    PickKind(KindPickerForm),
    Fill(CreateFillForm),
}

struct KindPickerForm {
    picker: Entity<GridPicker>,
    picks: HashMap<SharedString, String>,
    _sub: Subscription,
    _favorites: Subscription,
}

struct CreateFillForm {
    form: Entity<TriggerFillForm>,
    _sub: Subscription,
}

pub(super) enum TriggerCreateEvent {
    Created {
        id: TriggerInstanceId,
        rows: Vec<TriggerInstanceRow>,
    },
}

impl EventEmitter<TriggerCreateEvent> for TriggerCreateFlow {}

pub(super) struct TriggerCreateFlow {
    deps: TriggerScreenDeps,
    favorites: Entity<StoredFavorites>,
    stage: Option<CreateStage>,
    claims_focus: bool,
    choice_feed: ChoiceFeed,
}

impl TriggerCreateFlow {
    pub(super) fn new(deps: TriggerScreenDeps, favorites: Entity<StoredFavorites>) -> Self {
        let choice_feed = ChoiceFeed::new(deps.rt_handle.clone());
        Self {
            deps,
            favorites,
            stage: None,
            claims_focus: false,
            choice_feed,
        }
    }

    pub(super) fn set_builtins(&mut self, builtins: BuiltinRegistry) {
        self.choice_feed.set_builtins(builtins);
    }

    pub(super) fn is_open(&self) -> bool {
        self.stage.is_some()
    }

    pub(super) fn is_filling(&self) -> bool {
        matches!(self.stage, Some(CreateStage::Fill(_)))
    }

    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
        let palette = cx.palette();
        let (groups, picks) = build_kind_groups(&self.deps.registry, &palette);
        let count: usize = groups.iter().map(|g| g.items.len()).sum();
        let config = GridPickerConfig {
            accent: palette.brand,
            art: GridPickerArt::default(),
            header_icon: Icon::Bolt,
            title: tr!("triggers_new_trigger").into(),
            subtitle: GridPickerSubtitle::Plain(
                tr!(
                    "triggers_create_type_count",
                    count = i64::try_from(count).unwrap_or(i64::MAX)
                )
                .into(),
            ),
            footer_hint: tr!("triggers_create_footer_hint").into(),
            search_placeholder: tr!(
                "triggers_create_search_types",
                count = i64::try_from(count).unwrap_or(i64::MAX)
            )
            .into(),
            favorites_label: tr!("picker_favorites").into(),
            favorites_empty: tr!("picker_favorites_empty").into(),
        };
        let favorites = self.favorites.read(cx).ids().cloned().unwrap_or_default();
        let picker = cx.new(|cx| GridPicker::new(config, groups, favorites, cx));
        let sub = cx.subscribe(&picker, Self::on_create_picker_event);
        let favorites_sub = bind_picker(&self.favorites, &picker, cx);
        self.claims_focus = true;
        self.stage = Some(CreateStage::PickKind(KindPickerForm {
            picker,
            picks,
            _sub: sub,
            _favorites: favorites_sub,
        }));
        cx.notify();
    }

    fn on_create_picker_event(
        &mut self,
        _picker: Entity<GridPicker>,
        event: &GridPickerEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            GridPickerEvent::Picked(id) => {
                let kind_id = match self.stage.as_ref() {
                    Some(CreateStage::PickKind(form)) => form.picks.get(id).cloned(),
                    _ => None,
                };
                if let Some(kind_id) = kind_id {
                    self.enter_fill(kind_id, cx);
                }
            }
            GridPickerEvent::FavoriteToggled(_) | GridPickerEvent::FavoritesRetry => {
                follow_picker_event(&self.favorites, event, cx);
            }
            GridPickerEvent::Dismissed => self.cancel_create(cx),
        }
    }

    fn enter_fill(&mut self, kind_id: String, cx: &mut Context<Self>) {
        let flow = cx.entity().downgrade();
        let seed = TriggerFillSeed {
            registry: Arc::clone(&self.deps.registry),
            kind_id,
            ids: FILL_IDS,
            on_back: Rc::new(move |_window, cx| {
                if let Err(closed) = flow.update(cx, |flow, cx| flow.open(cx)) {
                    tracing::debug!(error = %closed, "the trigger flow closed under its form");
                }
            }),
        };
        let form = cx.new(|cx| TriggerFillForm::new(seed, cx));
        let sub = cx.subscribe(&form, Self::on_fill_event);
        self.stage = Some(CreateStage::Fill(CreateFillForm { form, _sub: sub }));
        start_option_choices(self, cx);
        cx.notify();
    }

    fn on_fill_event(
        &mut self,
        _form: Entity<TriggerFillForm>,
        event: &TriggerFillFormEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TriggerFillFormEvent::Cancelled => self.cancel_create(cx),
            TriggerFillFormEvent::SubmitRequested => self.submit_create(cx),
        }
    }

    fn cancel_create(&mut self, cx: &mut Context<Self>) {
        self.stage = None;
        cx.notify();
    }

    pub(super) fn submit_create(&mut self, cx: &mut Context<Self>) {
        let Some(CreateStage::Fill(CreateFillForm { form, .. })) = self.stage.as_ref() else {
            return;
        };
        let form = form.clone();
        let Some(instance) = form.update(cx, |form, cx| form.instance_to_save(cx)) else {
            return;
        };
        let new_id = instance.id;
        form.update(cx, |form, cx| form.set_saving(true, cx));

        let repo = Arc::clone(&self.deps.repo);
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move { save_then_list(&*repo, &instance).await },
            move |this, result, cx| match result {
                Ok(rows) => {
                    this.stage = None;
                    cx.emit(TriggerCreateEvent::Created { id: new_id, rows });
                    cx.notify();
                }
                Err(message) => {
                    form.update(cx, |form, cx| form.set_saving(false, cx));
                    on_repo_error(&message, cx);
                }
            },
            cx,
        );
    }

    pub(super) fn render_layer(
        &mut self,
        palette: &ForgePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if std::mem::take(&mut self.claims_focus)
            && let Some(CreateStage::PickKind(form)) = self.stage.as_ref()
        {
            let picker = form.picker.clone();
            focus_inside_modal(window, cx, |window, cx| {
                picker.update(cx, |f, cx| f.focus(window, cx))
            });
        }
        let stage = self.stage.as_ref()?;
        Some(self.render_stage(stage, palette, cx))
    }

    fn render_stage(
        &self,
        stage: &CreateStage,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match stage {
            CreateStage::PickKind(form) => {
                let view = cx.entity();
                overlay(form.picker.clone(), palette)
                    .on_dismiss("triggers-create-kind-scrim", move |_window, cx| {
                        view.update(cx, |this, cx| this.cancel_create(cx));
                    })
                    .into_any_element()
            }
            CreateStage::Fill(fill) => fill.form.clone().into_any_element(),
        }
    }
}

impl ChoiceHost for TriggerCreateFlow {
    fn feed(&mut self) -> &mut ChoiceFeed {
        &mut self.choice_feed
    }

    fn option_keys(&self, cx: &App) -> Vec<String> {
        match self.stage.as_ref() {
            Some(CreateStage::Fill(fill)) => fill.form.read(cx).option_keys(),
            _ => Vec::new(),
        }
    }

    fn refresh_choices(&mut self, blank: &str, cx: &mut Context<Self>) {
        if let Some(CreateStage::Fill(fill)) = self.stage.as_ref() {
            let options = self.choice_feed.options();
            fill.form
                .update(cx, |form, cx| form.refresh_choices(options, blank, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_components::Toasts;
    use forge_types::TriggerConfig;
    use gpui::TestAppContext;

    use super::super::detail::tests::{
        Fixture, GREETING_FIELD, KIND, REFUSED_GREETING, refusing_registry,
    };
    use super::*;
    use crate::test_support::{
        StubActions, error_toasts, owned_triggers, pump_until, runtime, test_backend,
    };
    use crate::triggers_screen::TriggersRegistryView;
    use forge_components::{Density, Presentation, ThemeId};
    use forge_form_kit::ConfigField;
    use forge_form_kit::TRIGGER_FAVORITES;
    use forge_storage::MockTriggerInstanceRepo;

    const TWITCH_CHAT: &str = "twitch.chat";

    fn fill_form(cx: &mut TestAppContext, greeting: &str) -> Fixture {
        crate::test_support::install_language(forge_storage::Language::En);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let fixture = Fixture::build(
            cx,
            refusing_registry(TriggerConfig::new()),
            KIND,
            TriggerConfig::new(),
            BuiltinRegistry::default(),
        );
        fixture.flow().update(cx, |view, cx| {
            view.enter_fill(KIND.to_owned(), cx);
            let Some(CreateStage::Fill(CreateFillForm { form, .. })) = view.stage.as_ref() else {
                panic!("the fill stage must be open");
            };
            let form = form.read(cx);
            let name = forge_form_kit::test_support::fill_name_field(form);
            let field = forge_form_kit::test_support::fill_fields(form)
                .iter()
                .find_map(|field| match field {
                    ConfigField::Input { key, input, .. } if key == GREETING_FIELD => {
                        Some(input.clone())
                    }
                    _ => None,
                })
                .unwrap();
            name.update(cx, |input, cx| input.set_content("New".to_owned(), cx));
            field.update(cx, |input, cx| input.set_content(greeting.to_owned(), cx));
        });
        fixture
    }

    mod kind_groups {
        use super::*;

        #[tokio::test]
        async fn item_keywords_match_descriptor_search_text() {
            crate::test_support::install_language(forge_storage::Language::En);
            let (triggers, _) = crate::test_support::every_registry_entry().await;

            let (groups, _) = build_kind_groups(&triggers, &forge_components::FORGE_DEFAULT);

            let carried: std::collections::HashMap<String, String> = groups
                .iter()
                .flat_map(|group| group.items.iter())
                .map(|item| (item.id.to_string(), item.keywords.to_string()))
                .collect();
            for descriptor in triggers.all() {
                assert_eq!(
                    carried
                        .get(&format!("kind-{}", descriptor.id()))
                        .map(String::as_str),
                    Some(descriptor.search_text()),
                    "{}",
                    descriptor.id()
                );
            }
        }

        #[tokio::test]
        async fn subbed_query_matches_new_subscriber_only_through_keywords() {
            crate::test_support::install_language(forge_storage::Language::En);
            let (triggers, _) = crate::test_support::every_registry_entry().await;
            let (groups, _) = build_kind_groups(&triggers, &forge_components::FORGE_DEFAULT);

            let item = groups
                .iter()
                .flat_map(|group| group.items.iter())
                .find(|item| item.name.as_ref() == "New subscriber")
                .expect("the New subscriber kind is registered");

            let query = "subbed";
            assert!(forge_components::contains_folded(&item.keywords, query));
            assert!(!forge_components::contains_folded(&item.name, query));
            assert!(!forge_components::contains_folded(&item.desc, query));
        }
    }

    mod submit_create {
        use super::*;

        fn submitted_refused(cx: &mut TestAppContext) -> Fixture {
            let mut fixture = fill_form(cx, REFUSED_GREETING);
            fixture.flow().update(cx, |view, cx| view.submit_create(cx));
            fixture.settle(cx);
            fixture
        }

        #[gpui::test]
        fn refused_value_saves_nothing(cx: &mut TestAppContext) {
            let fixture = submitted_refused(cx);

            assert_eq!(fixture.repo.last_saved_overrides(), None);
        }

        #[gpui::test]
        fn refused_value_keeps_fill_form_open(cx: &mut TestAppContext) {
            let fixture = submitted_refused(cx);

            let still_filling = fixture.flow().read_with(
                cx,
                |view, cx| matches!(&view.stage, Some(CreateStage::Fill(fill)) if !forge_form_kit::test_support::fill_saving(fill.form.read(cx))),
            );
            assert!(still_filling);
        }

        #[gpui::test]
        fn refused_value_raises_one_error_toast(cx: &mut TestAppContext) {
            let _fixture = submitted_refused(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }

        #[gpui::test]
        fn saves_accepted_value(cx: &mut TestAppContext) {
            let mut fixture = fill_form(cx, "accepted");

            fixture.flow().update(cx, |view, cx| view.submit_create(cx));
            pump_until(&fixture.rt, || {
                cx.run_until_parked();
                fixture.repo.last_saved_overrides().is_some()
            });
            fixture.settle(cx);

            assert_eq!(
                fixture
                    .repo
                    .last_saved_overrides()
                    .and_then(|saved| saved.get(GREETING_FIELD).cloned()),
                Some(forge_types::Variant::String("accepted".to_owned()))
            );
        }

        #[gpui::test]
        fn moves_cursor_to_created_trigger(cx: &mut TestAppContext) {
            let mut fixture = fill_form(cx, "accepted");

            fixture.flow().update(cx, |view, cx| view.submit_create(cx));
            pump_until(&fixture.rt, || {
                cx.run_until_parked();
                fixture.flow().read_with(cx, |view, _| view.stage.is_none())
            });
            fixture.settle(cx);

            let (selected, cursor) = fixture
                .list()
                .read_with(cx, |list, _| (list.selected, list.list_cursor));
            assert_eq!(cursor, selected);
        }
    }

    mod create_picker {
        use super::*;

        #[gpui::test]
        fn shares_app_wide_trigger_favorites(cx: &mut gpui::TestAppContext) {
            cx.update(|cx| cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy)));
            let rt = runtime();
            let mut repo = MockTriggerInstanceRepo::new();
            repo.expect_list_all().returning(|| Ok(Vec::new()));
            let (settings, _writes) = test_backend();
            let handle = rt.handle().clone();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    TriggersRegistryView::new(
                        Arc::new(repo),
                        Arc::new(StubActions),
                        Arc::new(owned_triggers(&[(TWITCH_CHAT, "twitch")])),
                        settings.settings_repo(),
                        handle.clone(),
                        None,
                        cx,
                    )
                })
            });

            let app_wide = cx.update(|cx| {
                StoredFavorites::shared(TRIGGER_FAVORITES, settings.settings_repo(), &handle, cx)
                    .entity_id()
            });

            let flow = view.read_with(cx, |view, _| view.create.clone());
            assert_eq!(
                flow.read_with(cx, |flow, _| flow.favorites.entity_id()),
                app_wide
            );
        }
    }
}
