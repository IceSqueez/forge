use forge_components::design_rems;
use forge_run_kit::ActionChoice;
use std::collections::BTreeSet;

use forge_components::OverflowRevealingFocus;
use forge_components::focus_inside_modal;
use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, InputEvent,
    KeyActivated, ModalSize, Radius, SearchState, Spacing, TextInput, checkbox, failure_note,
    field_column, field_frame, ghost_button, icon, modal, modal_width, overlay, primary_button,
    radius, section_label, spacing, tr,
};
use forge_transfer::{PackInventory, PackMetadata, PackSelection, resolve_pack_closure};
use forge_types::ActionId;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, Rems, SharedString, Subscription,
    Window, div, prelude::*, px,
};

use crate::maintenance_failure::transfer_failure;
use crate::pack_services::{PackServices, PackSource};
use forge_ui_base::RepoFailure;
use forge_ui_base::integration_name;
use forge_ui_base::{Generation, Loadable};

const ACTION_LIST_H: Rems = design_rems(320.0);
const COUNT_COLUMNS: usize = 2;

pub(crate) enum PackExportModalEvent {
    Confirmed,
    Cancelled,
}

pub(crate) struct PackDraft {
    pub(crate) inventory: PackInventory,
    pub(crate) selection: PackSelection,
    pub(crate) metadata: PackMetadata,
}

#[derive(Clone, Copy, Debug)]
enum PackItemCount {
    Actions,
    Triggers,
    Queues,
    Scripts,
    Globals,
    Clips,
    Overlays,
    Media,
}

impl PackItemCount {
    const ALL: [PackItemCount; 8] = [
        PackItemCount::Actions,
        PackItemCount::Triggers,
        PackItemCount::Queues,
        PackItemCount::Scripts,
        PackItemCount::Globals,
        PackItemCount::Clips,
        PackItemCount::Overlays,
        PackItemCount::Media,
    ];

    fn count(self, selection: &PackSelection) -> usize {
        match self {
            Self::Actions => selection.actions.len(),
            Self::Triggers => selection.triggers.len(),
            Self::Queues => selection.queues.len(),
            Self::Scripts => selection.scripts.len(),
            Self::Globals => selection.globals.len(),
            Self::Clips => selection.clips.len(),
            Self::Overlays => selection.overlays.len(),
            Self::Media => selection.media.len(),
        }
    }

    fn label(self) -> String {
        match self {
            Self::Actions => tr!("pack_export_kind_actions"),
            Self::Triggers => tr!("pack_export_kind_triggers"),
            Self::Queues => tr!("pack_export_kind_queues"),
            Self::Scripts => tr!("pack_export_kind_scripts"),
            Self::Globals => tr!("pack_export_kind_globals"),
            Self::Clips => tr!("pack_export_kind_clips"),
            Self::Overlays => tr!("pack_export_kind_overlays"),
            Self::Media => tr!("pack_export_kind_media"),
        }
    }
}

fn action_choices(inventory: &PackInventory) -> Vec<ActionChoice> {
    let mut choices: Vec<ActionChoice> = inventory
        .actions()
        .map(|action| ActionChoice {
            id: action.id,
            name: action.name.clone(),
        })
        .collect();
    choices.sort_by_key(|choice| choice.name.to_lowercase());
    choices
}

fn ordered_roots(choices: &[ActionChoice], selected: &BTreeSet<ActionId>) -> Vec<ActionId> {
    choices
        .iter()
        .filter(|choice| selected.contains(&choice.id))
        .map(|choice| choice.id)
        .collect()
}

struct Ready {
    source: PackSource,
    choices: Vec<ActionChoice>,
}

pub(crate) struct PackExportModal {
    services: PackServices,
    source: Loadable<Ready>,
    selected: BTreeSet<ActionId>,
    closure: Option<PackSelection>,
    closure_failure: Option<String>,
    resolving: Option<u64>,
    generation: Generation,
    search: SearchState,
    name: Entity<TextInput>,
    author: Entity<TextInput>,
    description: Entity<TextInput>,
    focus_pending: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PackExportModalEvent> for PackExportModal {}

impl PackExportModal {
    pub(crate) fn new(
        services: PackServices,
        preselected: Vec<ActionId>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = SearchState::new(cx, tr!("pack_export_search_placeholder"));
        let text_field = |placeholder: String, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextInput::new(placeholder, cx)
                    .with_font_size(FONT_XS)
                    .plain()
            })
        };
        let name = text_field(tr!("pack_export_name_placeholder"), cx);
        let author = text_field(tr!("pack_export_author_placeholder"), cx);
        let description = text_field(tr!("pack_export_description_placeholder"), cx);
        let subs = vec![
            cx.subscribe(search.field(), Self::on_search_event),
            cx.subscribe(&name, Self::on_field_event),
            cx.subscribe(&author, Self::on_field_event),
            cx.subscribe(&description, Self::on_field_event),
        ];
        let loader = services.clone();
        forge_ui_base::run_async(
            &services.rt_handle,
            async move { loader.load_source().await },
            |this, result, cx| this.source_loaded(result, cx),
            cx,
        );
        Self {
            services,
            source: Loadable::Loading,
            selected: preselected.into_iter().collect(),
            closure: None,
            closure_failure: None,
            resolving: None,
            generation: Generation::default(),
            search,
            name,
            author,
            description,
            focus_pending: true,
            _subs: subs,
        }
    }

    fn source_loaded(&mut self, result: Result<PackSource, RepoFailure>, cx: &mut Context<Self>) {
        self.source = match result {
            Ok(source) => {
                let choices = action_choices(&source.inventory);
                self.selected
                    .retain(|id| choices.iter().any(|choice| choice.id == *id));
                Loadable::Loaded(Ready { source, choices })
            }
            Err(message) => {
                tracing::warn!(error = %message, "pack inventory failed to load");
                Loadable::Failed(message)
            }
        };
        self.resolve(cx);
        cx.notify();
    }

    fn toggle(&mut self, id: ActionId, cx: &mut Context<Self>) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        self.resolve(cx);
        cx.notify();
    }

    fn resolve(&mut self, cx: &mut Context<Self>) {
        let ticket = self.generation.next();
        self.closure_failure = None;
        let Loadable::Loaded(ready) = &self.source else {
            self.closure = None;
            self.resolving = None;
            return;
        };
        let roots = ordered_roots(&ready.choices, &self.selected);
        if roots.is_empty() {
            self.closure = None;
            self.resolving = None;
            return;
        }
        self.resolving = Some(ticket);
        let services = self.services.clone();
        let source = ready.source.clone();
        forge_ui_base::run_blocking(
            &self.services.rt_handle,
            move || {
                resolve_pack_closure(&source.inventory, services.registries(), &roots)
                    .map_err(transfer_failure)
            },
            move |this, result, cx| this.resolved(ticket, result, cx),
            cx,
        );
    }

    fn resolved(
        &mut self,
        ticket: u64,
        result: Result<PackSelection, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        if self.resolving != Some(ticket) {
            return;
        }
        self.resolving = None;
        match result {
            Ok(selection) => self.closure = Some(selection),
            Err(message) => {
                self.closure = None;
                self.closure_failure = Some(message.text());
            }
        }
        cx.notify();
    }

    fn pack_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).content().trim().to_owned()
    }

    fn can_export(&self, cx: &Context<Self>) -> bool {
        self.resolving.is_none() && self.closure.is_some() && !self.pack_name(cx).is_empty()
    }

    pub(crate) fn take_draft(&mut self, cx: &mut Context<Self>) -> Option<PackDraft> {
        if !self.can_export(cx) {
            return None;
        }
        let Loadable::Loaded(ready) = &self.source else {
            return None;
        };
        let selection = self.closure.clone()?;
        Some(PackDraft {
            inventory: PackInventory::clone(&ready.source.inventory),
            selection,
            metadata: PackMetadata {
                name: self.pack_name(cx),
                author: self.author.read(cx).content().trim().to_owned(),
                description: self.description.read(cx).content().trim().to_owned(),
            },
        })
    }

    fn on_search_event(
        &mut self,
        _field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Cancelled) {
            self.cancel(cx);
            return;
        }
        if self.search.on_changed(event) {
            cx.notify();
        }
    }

    fn on_field_event(
        &mut self,
        _field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Cancelled => self.cancel(cx),
            InputEvent::Submitted(_) => self.confirm(cx),
            InputEvent::Changed(_) => cx.notify(),
            InputEvent::Blurred(_) => {}
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.can_export(cx) {
            cx.emit(PackExportModalEvent::Confirmed);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(PackExportModalEvent::Cancelled);
    }

    fn render_actions(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = match &self.source {
            Loadable::Loading => list_message(tr!("pack_export_loading"), palette, density, cx),
            Loadable::Failed(failure) => {
                let reason = failure.text();
                list_message(
                    tr!("pack_export_load_failed", error = reason.as_str()),
                    palette,
                    density,
                    cx,
                )
            }
            Loadable::Loaded(ready) if ready.choices.is_empty() => {
                list_message(tr!("pack_export_no_actions"), palette, density, cx)
            }
            Loadable::Loaded(ready) => {
                let rows: Vec<AnyElement> = ready
                    .choices
                    .iter()
                    .filter(|choice| self.search.matches(&choice.name))
                    .map(|choice| self.render_action_row(choice, palette, density, cx))
                    .collect();
                if rows.is_empty() {
                    list_message(tr!("pack_export_no_matches"), palette, density, cx)
                } else {
                    div().w_full().flex().flex_col().children(rows)
                }
            }
        };
        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(section_label(
                tr!("pack_export_actions_label").to_uppercase(),
                palette,
                cx,
            ))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "pack_export_selected_count",
                        count = self.selected.len().to_string()
                    )),
            );
        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(header)
            .child(self.search.field().clone())
            .child(
                div()
                    .id("pack-export-actions")
                    .w_full()
                    .h(ACTION_LIST_H)
                    .overflow_y_revealing_focus()
                    .p(spacing(Spacing::Xxs, density))
                    .rounded(radius(Radius::Md))
                    .border(BORDER_THIN)
                    .border_color(palette.border_regular)
                    .bg(palette.shell)
                    .child(list),
            )
            .into_any_element()
    }

    fn render_action_row(
        &self,
        choice: &ActionChoice,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = self.selected.contains(&choice.id);
        let id = choice.id;
        let hover_bg = palette.base;
        let check = checkbox(checked, palette);
        div()
            .id((
                gpui::ElementId::from("pack-export-action"),
                SharedString::from(id.to_string()),
            ))
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .py(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xs, density))
            .rounded(radius(Radius::Sm))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle(id, cx)))
            .child(check)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(if checked {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    })
                    .child(choice.name.clone()),
            )
            .into_any_element()
    }

    fn render_details(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &Context<Self>,
    ) -> AnyElement {
        let name_missing = self.pack_name(cx).is_empty();
        let required = tr!("pack_export_name_required");
        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .child(field_column(
                palette,
                &tr!("pack_export_name_label"),
                name_missing.then_some(required.as_str()),
                None,
                field_frame(palette, density)
                    .child(self.name.clone())
                    .into_any_element(),
                density,
                cx,
            ))
            .child(field_column(
                palette,
                &tr!("pack_export_author_label"),
                None,
                None,
                field_frame(palette, density)
                    .child(self.author.clone())
                    .into_any_element(),
                density,
                cx,
            ))
            .child(field_column(
                palette,
                &tr!("pack_export_description_label"),
                None,
                None,
                field_frame(palette, density)
                    .child(self.description.clone())
                    .into_any_element(),
                density,
                cx,
            ))
            .child(self.render_summary(palette, density, cx))
            .into_any_element()
    }

    fn render_summary(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let body: AnyElement = match (&self.closure, &self.closure_failure) {
            (_, Some(message)) => failure_note(
                &tr!("pack_export_summary_failed", error = message.as_str()),
                palette,
                density,
                cx,
            ),
            (Some(selection), None) => self.render_closure(selection, palette, density, cx),
            (None, None) if self.resolving.is_some() => summary_line(
                tr!("pack_export_summary_resolving"),
                palette.text_muted,
                Icon::Refresh,
                density,
                cx,
            ),
            (None, None) => summary_line(
                tr!("pack_export_summary_empty"),
                palette.text_muted,
                Icon::InfoCircle,
                density,
                cx,
            ),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .p(spacing(Spacing::Sm, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.shell)
            .child(section_label(
                tr!("pack_export_summary_label").to_uppercase(),
                palette,
                cx,
            ))
            .child(body)
            .into_any_element()
    }

    fn render_closure(
        &self,
        selection: &PackSelection,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let counts = PackItemCount::ALL.chunks(COUNT_COLUMNS).map(|pair| {
            div()
                .w_full()
                .flex()
                .gap(spacing(Spacing::Md, density))
                .children(
                    pair.iter()
                        .map(|kind| count_cell(kind.label(), kind.count(selection), palette, cx)),
                )
        });
        let integrations = if selection.required_integrations.is_empty() {
            tr!("pack_export_integrations_none")
        } else {
            selection
                .required_integrations
                .iter()
                .map(|id| integration_name(id).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut column = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .children(counts)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(spacing(Spacing::Xxs, density))
                    .child(section_label(
                        tr!("pack_export_integrations_label").to_uppercase(),
                        palette,
                        cx,
                    ))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.text_primary)
                            .child(integrations),
                    ),
            );
        if !selection.unresolved_references.is_empty() {
            column = column.child(summary_line(
                tr!(
                    "pack_export_unresolved",
                    count = selection.unresolved_references.len().to_string()
                ),
                palette.warning,
                Icon::AlertTriangle,
                density,
                cx,
            ));
        }
        column
            .child(summary_line(
                tr!("pack_export_names_not_followed"),
                palette.text_muted,
                Icon::InfoCircle,
                density,
                cx,
            ))
            .into_any_element()
    }

    fn footer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(spacing(Spacing::Xs, density))
            .child(ghost_button(tr!("common_cancel"), palette).on_click(
                "pack-export-cancel",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            ))
            .child(
                primary_button(tr!("pack_export_confirm_btn"), palette)
                    .disabled(!self.can_export(cx))
                    .on_click(
                        "pack-export-confirm",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
                    ),
            )
            .into_any_element()
    }
}

fn list_message(message: String, palette: &ForgePalette, density: Density, cx: &App) -> gpui::Div {
    div()
        .w_full()
        .py(spacing(Spacing::Lg, density))
        .flex()
        .justify_center()
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .text_color(palette.text_muted)
        .child(message)
}

fn count_cell(label: String, count: usize, palette: &ForgePalette, cx: &App) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(label),
        )
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(if count == 0 {
                    palette.text_faint
                } else {
                    palette.text_primary
                })
                .child(count.to_string()),
        )
        .into_any_element()
}

fn summary_line(
    text: String,
    color: gpui::Rgba,
    glyph: Icon,
    density: Density,
    cx: &App,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Xs, density))
        .child(icon(glyph, FONT_XS, color))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(color)
                .child(SharedString::from(text)),
        )
        .into_any_element()
}

impl Render for PackExportModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        if self.focus_pending {
            self.focus_pending = false;
            focus_inside_modal(window, cx, |window, cx| {
                self.name.update(cx, |input, cx| input.focus(window, cx))
            });
        }

        let body = div()
            .w_full()
            .flex()
            .items_start()
            .gap(spacing(Spacing::Md, density))
            .child(self.render_actions(&palette, density, cx))
            .child(self.render_details(&palette, density, cx));

        let card = modal(tr!("pack_export_title"), body, &palette)
            .header_icon(Icon::Category, palette.brand)
            .subtitle(tr!("pack_export_subtitle"))
            .width(modal_width(ModalSize::Lg))
            .footer(self.footer(&palette, density, cx))
            .on_close(
                "pack-export-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                overlay(card, &palette).on_dismiss("pack-export-scrim", move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel(cx));
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::in_test_app;
    use std::collections::BTreeSet;

    use forge_storage::{Language, StorageError};
    use forge_transfer::{PackSelection, load_pack_inventory, resolve_pack_closure};
    use forge_types::ActionId;
    use gpui::{AppContext, Entity, TestAppContext};

    use super::{Loadable, PackDraft, PackExportModal, action_choices, ordered_roots};
    use crate::test_support::install_language;
    use crate::test_support::pack_flow::{PackWorld, pack_world, queue_named, seed_queued_action};
    use crate::test_support::{install_presentation, runtime};

    struct Rig {
        rt: tokio::runtime::Runtime,
        world: PackWorld,
        greeter: ActionId,
        farewell: ActionId,
        modal: Entity<PackExportModal>,
    }

    fn rig(cx: &mut TestAppContext, preselect: impl FnOnce(ActionId) -> Vec<ActionId>) -> Rig {
        install_language(Language::En);
        install_presentation(cx);
        let rt = runtime();
        let world = pack_world(&rt);
        let greeter = seed_queued_action(&rt, &world, "Greeter", &queue_named("Alerts"));
        let farewell = seed_queued_action(&rt, &world, "Farewell", &queue_named("Outro"));
        let stopped = runtime();
        let detached = world.with_runtime(&stopped);
        drop(stopped);
        let preselected = preselect(greeter);
        let modal = cx.new(|cx| PackExportModal::new(detached, preselected, cx));
        let source = rt.block_on(world.services.load_source());
        modal.update(cx, |modal, cx| modal.source_loaded(source, cx));
        let rig = Rig {
            rt,
            world,
            greeter,
            farewell,
            modal,
        };
        deliver_closure(cx, &rig);
        rig
    }

    fn in_flight_ticket(cx: &mut TestAppContext, rig: &Rig) -> u64 {
        rig.modal
            .read_with(cx, |modal, _| modal.resolving)
            .expect("a resolve is in flight")
    }

    fn deliver_closure(cx: &mut TestAppContext, rig: &Rig) {
        let (ticket, roots) = rig.modal.read_with(cx, |modal, _| {
            let Loadable::Loaded(ready) = &modal.source else {
                panic!("the inventory is not loaded");
            };
            (
                modal.resolving,
                ordered_roots(&ready.choices, &modal.selected),
            )
        });
        let Some(ticket) = ticket else {
            return;
        };
        let source = rig.rt.block_on(rig.world.services.load_source()).unwrap();
        let closure =
            resolve_pack_closure(&source.inventory, rig.world.services.registries(), &roots)
                .map_err(crate::maintenance_failure::transfer_failure);
        rig.modal
            .update(cx, |modal, cx| modal.resolved(ticket, closure, cx));
    }

    fn closure_actions(cx: &mut TestAppContext, rig: &Rig) -> Option<BTreeSet<ActionId>> {
        rig.modal.read_with(cx, |modal, _| {
            modal
                .closure
                .as_ref()
                .map(|closure| closure.actions.clone())
        })
    }

    fn name_pack(cx: &mut TestAppContext, rig: &Rig, name: &str) {
        let field = rig.modal.read_with(cx, |modal, _| modal.name.clone());
        field.update(cx, |field, cx| field.set_content(name.to_owned(), cx));
    }

    fn can_export(cx: &mut TestAppContext, rig: &Rig) -> bool {
        rig.modal.update(cx, |modal, cx| modal.can_export(cx))
    }

    fn failed_source(cx: &mut TestAppContext, rig: &Rig) {
        let failure = forge_ui_base::RepoFailure::from(StorageError::Connection {
            reason: "disk gone".to_owned(),
        });
        rig.modal
            .update(cx, |modal, cx| modal.source_loaded(Err(failure), cx));
    }

    mod action_choices {
        use super::*;

        #[test]
        fn sorted_case_insensitively() {
            let rt = runtime();
            let world = pack_world(&rt);
            let queue = queue_named("Alerts");
            for name in ["beta", "Alpha", "gamma", "Delta"] {
                seed_queued_action(&rt, &world, name, &queue);
            }
            let inventory = rt
                .block_on(load_pack_inventory(world.provider().as_ref()))
                .unwrap();

            let names: Vec<String> = action_choices(&inventory)
                .into_iter()
                .map(|choice| choice.name)
                .collect();

            assert_eq!(names, ["Alpha", "beta", "Delta", "gamma"]);
        }
    }

    mod preselect {
        use super::*;

        #[gpui::test]
        fn resolves_closure_of_preselected_action(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            assert_eq!(
                closure_actions(cx, &rig),
                Some(BTreeSet::from([rig.greeter]))
            );
        }

        #[gpui::test]
        fn drops_missing_action(cx: &mut TestAppContext) {
            let rig = rig(cx, |_| vec![ActionId::new()]);

            let state = rig.modal.read_with(cx, |modal, _| {
                (
                    modal.selected.is_empty(),
                    modal.closure.is_none(),
                    modal.resolving.is_some(),
                )
            });
            assert_eq!(state, (true, true, false));
        }
    }

    mod failed_inventory {
        use super::*;

        #[gpui::test]
        fn blocks_export(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);
            name_pack(cx, &rig, "Pack");
            assert!(can_export(cx, &rig));

            failed_source(cx, &rig);

            assert!(!can_export(cx, &rig));
        }

        #[gpui::test]
        fn clears_closure(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            failed_source(cx, &rig);

            assert_eq!(closure_actions(cx, &rig), None);
        }

        #[gpui::test]
        fn keeps_shown_text(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            failed_source(cx, &rig);

            let shown = crate::test_support::shown_in_english(StorageError::Connection {
                reason: "disk gone".to_owned(),
            });
            assert_eq!(
                rig.modal.read_with(cx, |modal, _| modal.source.failure()),
                Some(shown)
            );
        }
    }

    mod selection {
        use super::*;

        #[gpui::test]
        fn holds_export_until_closure_arrives(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);
            name_pack(cx, &rig, "Alerts pack");

            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.farewell, cx));

            assert!(!can_export(cx, &rig));
        }

        #[gpui::test]
        fn grows_closure_on_select(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.farewell, cx));
            deliver_closure(cx, &rig);

            assert_eq!(
                closure_actions(cx, &rig),
                Some(BTreeSet::from([rig.greeter, rig.farewell]))
            );
        }

        #[gpui::test]
        fn clears_closure_when_last_deselected(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.greeter, cx));

            let state = rig.modal.read_with(cx, |modal, _| {
                (modal.closure.is_none(), modal.resolving.is_some())
            });
            assert_eq!(state, (true, false));
        }
    }

    mod closure {
        use super::*;

        #[gpui::test]
        fn discards_result_of_earlier_selection(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);
            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.farewell, cx));
            let earlier = in_flight_ticket(cx, &rig);
            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.greeter, cx));
            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.greeter, cx));
            let stale = PackSelection {
                actions: BTreeSet::from([rig.greeter]),
                ..PackSelection::default()
            };

            rig.modal
                .update(cx, |modal, cx| modal.resolved(earlier, Ok(stale), cx));
            let still_resolving = rig
                .modal
                .read_with(cx, |modal, _| modal.resolving.is_some());
            deliver_closure(cx, &rig);

            assert_eq!(
                (still_resolving, closure_actions(cx, &rig)),
                (true, Some(BTreeSet::from([rig.greeter, rig.farewell])))
            );
        }

        fn fail_closure(cx: &mut TestAppContext, rig: &Rig) -> forge_ui_base::RepoFailure {
            name_pack(cx, rig, "Alerts pack");
            rig.modal
                .update(cx, |modal, cx| modal.toggle(rig.farewell, cx));
            let ticket = in_flight_ticket(cx, rig);
            let failure = forge_ui_base::RepoFailure::operation("unreadable action");
            rig.modal.update(cx, |modal, cx| {
                modal.resolved(ticket, Err(failure.clone()), cx)
            });
            failure
        }

        #[gpui::test]
        fn failure_blocks_export(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            fail_closure(cx, &rig);

            assert!(!can_export(cx, &rig));
        }

        #[gpui::test]
        fn failure_keeps_reason(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            let failure = fail_closure(cx, &rig);

            let kept = rig
                .modal
                .read_with(cx, |modal, _| modal.closure_failure.clone());
            assert_eq!(kept, Some(crate::test_support::shown_in_english(failure)));
        }
    }

    mod can_export {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::blank_name(true, "   ")]
        #[case::no_action_selected(false, "Alerts pack")]
        fn refused(#[case] preselect_greeter: bool, #[case] name: &'static str) {
            in_test_app(move |cx| {
                let rig = rig(cx, |greeter| {
                    if preselect_greeter {
                        vec![greeter]
                    } else {
                        Vec::new()
                    }
                });

                name_pack(cx, &rig, name);

                assert!(!can_export(cx, &rig));
            });
        }
    }

    mod take_draft {
        use super::*;

        fn take_named_draft(cx: &mut TestAppContext, rig: &Rig) -> PackDraft {
            name_pack(cx, rig, "  Alerts pack  ");
            rig.modal
                .update(cx, |modal, cx| modal.take_draft(cx))
                .expect("a named pack with a selected action exports")
        }

        #[gpui::test]
        fn trims_name(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            let draft = take_named_draft(cx, &rig);

            assert_eq!(draft.metadata.name, "Alerts pack");
        }

        #[gpui::test]
        fn carries_closure(cx: &mut TestAppContext) {
            let rig = rig(cx, |greeter| vec![greeter]);

            let draft = take_named_draft(cx, &rig);

            assert_eq!(draft.selection.actions, BTreeSet::from([rig.greeter]));
        }
    }
}
