use forge_components::design_rems;
use gpui::Rems;
use std::collections::HashSet;

use forge_components::{
    ActivePresentation, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated, MenuPlacement, badge,
    icon, icon_button, menu_button, menu_item, spinner, toggle, tooltip_builder, tr,
};
use forge_platform_core::{CollectionItem, CollectionItemAccess, CollectionItemId};
use gpui::{
    AnyElement, App, ClickEvent, Context, EventEmitter, Pixels, Point, SharedString, Window, div,
    prelude::*, px,
};

use crate::collection_links::LinkedActions;

use forge_components::{FONT_FIELD, failure_note, failure_with_retry, field_frame};
use forge_ui_base::RepoFailure;
use forge_ui_base::copy_to_clipboard;
use forge_ui_base::user_text_string;

const LIST_GAP: Rems = design_rems(6.0);
const ROW_GAP: Rems = design_rems(10.0);
const CONTROL_GAP: Rems = design_rems(8.0);
const TOGGLE_LABEL_GAP: Rems = design_rems(6.0);
const TITLE_GAP: Rems = design_rems(2.0);
const REASON_GAP: Rems = design_rems(5.0);
const REASON_FONT: Rems = design_rems(11.0);
const EMPTY_FONT: Rems = design_rems(12.5);
const LINKED_INLINE_LIMIT: usize = 42;
const LINKED_JOIN: &str = ", ";

pub(crate) enum CollectionListEvent {
    Edit(CollectionItemId),
    Delete(CollectionItemId),
    Toggle {
        item: CollectionItemId,
        toggle: String,
        on: bool,
    },
    Operation {
        item: CollectionItemId,
        operation: String,
    },
    Retry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListLoad {
    Loading,
    Ready,
    Failed(String),
    Unavailable(String),
}

struct ToggleColumn {
    key: String,
    label: String,
}

pub(crate) struct RowOperation {
    pub(crate) key: String,
    pub(crate) idle: String,
    pub(crate) busy: String,
}

#[derive(Default)]
struct RowMenu {
    open: Option<CollectionItemId>,
    click_pos: Option<Point<Pixels>>,
}

pub(crate) struct CollectionList {
    toggles: Vec<ToggleColumn>,
    operations: Vec<RowOperation>,
    items: Vec<CollectionItem>,
    load: ListLoad,
    busy: HashSet<CollectionItemId>,
    running: HashSet<(CollectionItemId, String)>,
    links: Option<LinkedActions>,
    empty: Option<String>,
    menu: RowMenu,
}

impl EventEmitter<CollectionListEvent> for CollectionList {}

impl CollectionList {
    pub(crate) fn new(toggles: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            toggles: toggles
                .into_iter()
                .map(|(key, label)| ToggleColumn { key, label })
                .collect(),
            operations: Vec::new(),
            items: Vec::new(),
            load: ListLoad::Loading,
            busy: HashSet::new(),
            running: HashSet::new(),
            links: None,
            empty: None,
            menu: RowMenu::default(),
        }
    }

    pub(crate) fn with_operations(mut self, operations: Vec<RowOperation>) -> Self {
        self.operations = operations;
        self
    }

    pub(crate) fn tracking_links(mut self) -> Self {
        self.links = Some(LinkedActions::new());
        self
    }

    pub(crate) fn with_empty_text(mut self, empty: String) -> Self {
        self.empty = Some(empty);
        self
    }

    pub(crate) fn linked(&self, id: &CollectionItemId) -> &[String] {
        self.links
            .as_ref()
            .and_then(|links| links.get(id))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn apply_links(&mut self, links: LinkedActions, cx: &mut Context<Self>) {
        if self.links.is_some() {
            self.links = Some(links);
            cx.notify();
        }
    }

    pub(crate) fn set_operation_running(
        &mut self,
        id: &CollectionItemId,
        operation: &str,
        running: bool,
        cx: &mut Context<Self>,
    ) {
        let entry = (id.clone(), operation.to_owned());
        if running {
            self.running.insert(entry);
        } else {
            self.running.remove(&entry);
        }
        cx.notify();
    }

    fn operation_running(&self, id: &CollectionItemId, operation: &str) -> bool {
        self.running
            .iter()
            .any(|(item, key)| item == id && key == operation)
    }

    pub(crate) fn load(&self) -> &ListLoad {
        &self.load
    }

    pub(crate) fn count(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn item(&self, id: &CollectionItemId) -> Option<&CollectionItem> {
        self.items.iter().find(|item| &item.id == id)
    }

    pub(crate) fn begin_loading(&mut self, cx: &mut Context<Self>) {
        if self.load != ListLoad::Ready {
            self.load = ListLoad::Loading;
            cx.notify();
        }
    }

    pub(crate) fn apply_listing(
        &mut self,
        listing: Result<Vec<CollectionItem>, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        match listing {
            Ok(items) => {
                self.busy
                    .retain(|id| items.iter().any(|item| &item.id == id));
                self.items = items;
                self.load = ListLoad::Ready;
            }
            Err(reason) => self.load = ListLoad::Failed(reason.text()),
        }
        cx.notify();
    }

    pub(crate) fn mark_unavailable(&mut self, reason: String, cx: &mut Context<Self>) {
        self.items.clear();
        self.busy.clear();
        self.load = ListLoad::Unavailable(reason);
        cx.notify();
    }

    pub(crate) fn upsert(&mut self, item: CollectionItem, cx: &mut Context<Self>) {
        match self
            .items
            .iter_mut()
            .find(|existing| existing.id == item.id)
        {
            Some(existing) => *existing = item,
            None => self.items.push(item),
        }
        cx.notify();
    }

    pub(crate) fn remove(&mut self, id: &CollectionItemId, cx: &mut Context<Self>) {
        self.items.retain(|item| &item.id != id);
        self.busy.remove(id);
        self.running.retain(|(item, _)| item != id);
        if self.menu.open.as_ref() == Some(id) {
            self.menu.open = None;
        }
        cx.notify();
    }

    fn toggle_menu(&mut self, index: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        self.menu.open = if self.menu.open.as_ref() == Some(&item.id) {
            None
        } else {
            self.menu.click_pos = Some(position);
            Some(item.id.clone())
        };
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu.open = None;
        cx.notify();
    }

    fn emit_operation(&mut self, index: usize, operation: usize, cx: &mut Context<Self>) {
        self.menu.open = None;
        let (Some(item), Some(declared)) = (self.items.get(index), self.operations.get(operation))
        else {
            cx.notify();
            return;
        };
        if self.busy.contains(&item.id)
            || item.access != CollectionItemAccess::Manageable
            || self.operation_running(&item.id, &declared.key)
        {
            cx.notify();
            return;
        }
        cx.emit(CollectionListEvent::Operation {
            item: item.id.clone(),
            operation: declared.key.clone(),
        });
        cx.notify();
    }

    fn linked_summary(&self, id: &CollectionItemId) -> Option<String> {
        self.links.as_ref()?;
        let linked = self.linked(id);
        if linked.is_empty() {
            return Some(tr!("collection_linked_none"));
        }
        let joined = linked.join(LINKED_JOIN);
        if joined.chars().count() <= LINKED_INLINE_LIMIT {
            Some(joined)
        } else {
            Some(tr!(
                "collection_linked_count",
                count = i64::try_from(linked.len()).unwrap_or(i64::MAX)
            ))
        }
    }

    pub(crate) fn set_busy(&mut self, id: &CollectionItemId, busy: bool, cx: &mut Context<Self>) {
        if busy {
            self.busy.insert(id.clone());
        } else {
            self.busy.remove(id);
        }
        cx.notify();
    }

    fn emit_toggle(&mut self, index: usize, toggle_index: usize, cx: &mut Context<Self>) {
        let (Some(item), Some(column)) = (self.items.get(index), self.toggles.get(toggle_index))
        else {
            return;
        };
        if self.busy.contains(&item.id) || item.access != CollectionItemAccess::Manageable {
            return;
        }
        let on = !item.toggles.get(&column.key).copied().unwrap_or(false);
        cx.emit(CollectionListEvent::Toggle {
            item: item.id.clone(),
            toggle: column.key.clone(),
            on,
        });
    }

    fn emit_for(
        &mut self,
        index: usize,
        event: fn(CollectionItemId) -> CollectionListEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if self.busy.contains(&item.id) || item.access != CollectionItemAccess::Manageable {
            return;
        }
        cx.emit(event(item.id.clone()));
    }

    fn render_row(
        &self,
        index: usize,
        item: &CollectionItem,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let mut titles = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(TITLE_GAP)
            .child(
                div()
                    .truncate()
                    .font_family(cx.body_family())
                    .text_size(FONT_FIELD)
                    .text_color(palette.text_primary)
                    .child(item.title.clone()),
            );
        if item.id.as_str() != item.title {
            titles = titles.child(id_line(index, item, palette, cx));
        }
        if let Some(summary) = self.linked_summary(&item.id) {
            let ink = if self.linked(&item.id).is_empty() {
                palette.text_faint
            } else {
                palette.text_muted
            };
            titles = titles.child(
                div()
                    .truncate()
                    .font_family(cx.body_family())
                    .text_size(REASON_FONT)
                    .text_color(ink)
                    .child(summary),
            );
        }
        let controls = match &item.access {
            CollectionItemAccess::ReadOnly { reason } => {
                titles = titles.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(REASON_GAP)
                        .child(icon(Icon::Lock, FONT_XXS, palette.text_faint))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .font_family(cx.body_family())
                                .text_size(REASON_FONT)
                                .text_color(palette.text_faint)
                                .child(user_text_string(reason)),
                        ),
                );
                badge(
                    palette.surface_overlay,
                    palette.text_muted,
                    tr!("collection_read_only"),
                    true,
                    FONT_XXS,
                )
                .flex_none()
                .into_any_element()
            }
            CollectionItemAccess::Manageable if self.busy.contains(&item.id) => {
                spinner(Icon::Refresh, FONT_XS, palette.text_muted).into_any_element()
            }
            CollectionItemAccess::Manageable => self.render_controls(index, item, palette, cx),
        };
        field_frame(palette, density)
            .gap(ROW_GAP)
            .child(titles)
            .child(controls)
            .into_any_element()
    }

    fn render_controls(
        &self,
        index: usize,
        item: &CollectionItem,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut controls = div().flex_none().flex().items_center().gap(CONTROL_GAP);
        for (toggle_index, column) in self.toggles.iter().enumerate() {
            let on = item.toggles.get(&column.key).copied().unwrap_or(false);
            let id: SharedString = format!("collection-toggle-{toggle_index}").into();
            controls = controls.child(
                div()
                    .flex()
                    .items_center()
                    .gap(TOGGLE_LABEL_GAP)
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_size(FONT_XXS)
                            .text_color(palette.text_faint)
                            .child(column.label.to_uppercase()),
                    )
                    .child(toggle(on, palette).on_color(palette.success).on_click(
                        (id, index),
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.emit_toggle(index, toggle_index, cx)
                        }),
                    )),
            );
        }
        if !self.operations.is_empty() {
            controls = controls.child(self.render_operations_menu(index, item, palette, cx));
        }
        controls
            .child(icon_button(Icon::Pencil, palette).on_click(
                ("collection-row-edit", index),
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.emit_for(index, CollectionListEvent::Edit, cx)
                }),
            ))
            .child(
                icon_button(Icon::Trash, palette)
                    .ink(palette.danger)
                    .on_click(
                        ("collection-row-delete", index),
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.emit_for(index, CollectionListEvent::Delete, cx)
                        }),
                    ),
            )
            .into_any_element()
    }
}

impl CollectionList {
    fn render_operations_menu(
        &self,
        index: usize,
        item: &CollectionItem,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.menu.open.as_ref() == Some(&item.id);
        let items = self
            .operations
            .iter()
            .enumerate()
            .map(|(operation, declared)| {
                let running = self.operation_running(&item.id, &declared.key);
                let label = if running {
                    declared.busy.clone()
                } else {
                    declared.idle.clone()
                };
                let id: SharedString = format!("collection-row-operation-{operation}").into();
                menu_item(
                    (id, index),
                    label,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.emit_operation(index, operation, cx)
                    }),
                )
                .disabled(running)
                .into()
            })
            .collect();
        let view = cx.entity();
        menu_button(Icon::DotsVertical, open, palette)
            .placement(MenuPlacement::BottomRight)
            .open_at(self.menu.click_pos)
            .items(items)
            .on_toggle(
                ("collection-row-operations", index),
                cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.toggle_menu(index, event.position(), cx)
                }),
            )
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_menu(cx));
            })
            .into_any_element()
    }
}

fn id_line(index: usize, item: &CollectionItem, palette: &ForgePalette, cx: &App) -> AnyElement {
    let id = item.id.as_str().to_owned();
    let hover = palette.text_secondary;
    div()
        .id(("collection-row-copy-id", index))
        .flex()
        .items_center()
        .gap(REASON_GAP)
        .min_w(px(0.0))
        .cursor_pointer()
        .text_color(palette.text_faint)
        .hover(move |style| style.text_color(hover))
        .tooltip(tooltip_builder(tr!("common_copy")))
        .key_activated(palette.text_primary)
        .on_click(move |_: &ClickEvent, _, cx| copy_to_clipboard(id.clone(), cx))
        .child(
            div()
                .truncate()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .child(item.id.as_str().to_owned()),
        )
        .child(icon(Icon::Copy, FONT_XXS, palette.text_faint))
        .into_any_element()
}

impl Render for CollectionList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        let mut column = div().w_full().flex().flex_col().gap(LIST_GAP);
        match &self.load {
            ListLoad::Loading => {
                column = column.child(
                    field_frame(&palette, density)
                        .gap(CONTROL_GAP)
                        .child(spinner(Icon::Refresh, FONT_XS, palette.text_muted))
                        .child(
                            div()
                                .font_family(cx.body_family())
                                .text_size(FONT_FIELD)
                                .text_color(palette.text_muted)
                                .child(tr!("collection_loading")),
                        ),
                );
            }
            ListLoad::Failed(reason) => {
                column = column.child(failure_with_retry(
                    "collection-list-retry",
                    reason,
                    &palette,
                    cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(CollectionListEvent::Retry)),
                    density,
                    cx,
                ));
            }
            ListLoad::Unavailable(reason) => {
                column = column.child(failure_note(reason, &palette, density, cx));
            }
            ListLoad::Ready if self.items.is_empty() => {
                column = column.child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(EMPTY_FONT)
                        .text_color(palette.text_muted)
                        .child(
                            self.empty
                                .clone()
                                .unwrap_or_else(|| tr!("collection_empty")),
                        ),
                );
            }
            ListLoad::Ready => {
                for (index, item) in self.items.iter().enumerate() {
                    column = column.child(self.render_row(index, item, &palette, cx));
                }
            }
        }
        column
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_platform_core::CollectionItemAccess;
    use gpui::{Entity, Subscription, TestAppContext};

    use super::*;

    const ENABLED: &str = "enabled";

    #[derive(Debug, PartialEq, Eq)]
    enum Seen {
        Edit(String),
        Delete(String),
        Toggle(String, String, bool),
        Retry,
    }

    struct Recorder {
        seen: Vec<Seen>,
        _sub: Subscription,
    }

    fn item(id: &str, enabled: bool, access: CollectionItemAccess) -> CollectionItem {
        CollectionItem {
            id: CollectionItemId::new(id),
            title: id.to_owned(),
            values: BTreeMap::new(),
            toggles: BTreeMap::from([(ENABLED.to_owned(), enabled)]),
            access,
        }
    }

    fn manageable(id: &str) -> CollectionItem {
        item(id, true, CollectionItemAccess::Manageable)
    }

    fn read_only(id: &str) -> CollectionItem {
        item(
            id,
            true,
            CollectionItemAccess::ReadOnly {
                reason: forge_types::VerbatimText::new("elsewhere").into(),
            },
        )
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<CollectionList>, Entity<Recorder>) {
        let list = cx.update(|cx| {
            cx.new(|_| CollectionList::new([(ENABLED.to_owned(), "Enabled".to_owned())]))
        });
        let recorder = cx.update(|cx| {
            cx.new(|cx| Recorder {
                seen: Vec::new(),
                _sub: cx.subscribe(&list, |this: &mut Recorder, _, event, _| {
                    this.seen.push(match event {
                        CollectionListEvent::Edit(id) => Seen::Edit(id.to_string()),
                        CollectionListEvent::Delete(id) => Seen::Delete(id.to_string()),
                        CollectionListEvent::Toggle { item, toggle, on } => {
                            Seen::Toggle(item.to_string(), toggle.clone(), *on)
                        }
                        CollectionListEvent::Retry => Seen::Retry,
                    });
                }),
            })
        });
        (list, recorder)
    }

    fn listed(cx: &mut TestAppContext, items: Vec<CollectionItem>) -> Entity<CollectionList> {
        let (list, _) = mount(cx);
        cx.update(|cx| list.update(cx, |list, cx| list.apply_listing(Ok(items), cx)));
        list
    }

    fn poke_every_control(cx: &mut TestAppContext, list: &Entity<CollectionList>) {
        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.emit_toggle(0, 0, cx);
                list.emit_for(0, CollectionListEvent::Edit, cx);
                list.emit_for(0, CollectionListEvent::Delete, cx);
            })
        });
        cx.run_until_parked();
    }

    fn seen(cx: &mut TestAppContext, recorder: &Entity<Recorder>) -> Vec<Seen> {
        cx.update(|cx| recorder.update(cx, |recorder, _| std::mem::take(&mut recorder.seen)))
    }

    #[gpui::test]
    fn a_reload_over_a_ready_listing_keeps_the_rows_on_screen(cx: &mut TestAppContext) {
        let list = listed(cx, vec![manageable("a")]);

        cx.update(|cx| list.update(cx, |list, cx| list.begin_loading(cx)));

        assert_eq!(
            cx.update(|cx| list.read(cx).load().clone()),
            ListLoad::Ready
        );
    }

    #[gpui::test]
    fn a_reload_over_a_failed_listing_shows_loading_again(cx: &mut TestAppContext) {
        let (list, _) = mount(cx);
        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.apply_listing(Err(RepoFailure::operation("offline")), cx);
                list.begin_loading(cx);
            })
        });

        assert_eq!(
            cx.update(|cx| list.read(cx).load().clone()),
            ListLoad::Loading
        );
    }

    #[gpui::test]
    fn a_manageable_row_emits_edit_delete_and_the_flipped_toggle(cx: &mut TestAppContext) {
        let (list, recorder) = mount(cx);
        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.apply_listing(Ok(vec![manageable("a")]), cx)
            })
        });

        poke_every_control(cx, &list);

        assert_eq!(
            seen(cx, &recorder),
            vec![
                Seen::Toggle("a".to_owned(), ENABLED.to_owned(), false),
                Seen::Edit("a".to_owned()),
                Seen::Delete("a".to_owned()),
            ]
        );
    }

    #[gpui::test]
    fn read_only_and_busy_rows_emit_nothing(cx: &mut TestAppContext) {
        for busy in [false, true] {
            let (list, recorder) = mount(cx);
            let row = if busy {
                manageable("a")
            } else {
                read_only("a")
            };
            cx.update(|cx| {
                list.update(cx, |list, cx| {
                    list.apply_listing(Ok(vec![row]), cx);
                    if busy {
                        list.set_busy(&CollectionItemId::new("a"), true, cx);
                    }
                })
            });

            poke_every_control(cx, &list);

            assert_eq!(seen(cx, &recorder), Vec::new(), "busy={busy}");
        }
    }

    #[gpui::test]
    fn a_fresh_listing_drops_busy_markers_only_for_rows_that_vanished(cx: &mut TestAppContext) {
        let (list, recorder) = mount(cx);
        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.apply_listing(Ok(vec![manageable("a"), manageable("b")]), cx);
                list.set_busy(&CollectionItemId::new("a"), true, cx);
                list.set_busy(&CollectionItemId::new("b"), true, cx);
                list.apply_listing(Ok(vec![manageable("a")]), cx);
                list.upsert(manageable("b"), cx);
                list.emit_for(0, CollectionListEvent::Edit, cx);
                list.emit_for(1, CollectionListEvent::Edit, cx);
            })
        });
        cx.run_until_parked();

        assert_eq!(seen(cx, &recorder), vec![Seen::Edit("b".to_owned())]);
    }

    #[gpui::test]
    fn upsert_replaces_a_known_row_in_place_and_appends_a_new_one(cx: &mut TestAppContext) {
        let list = listed(cx, vec![manageable("a"), manageable("b")]);
        let mut renamed = manageable("a");
        renamed.title = "Hydrate".to_owned();

        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.upsert(renamed, cx);
                list.upsert(manageable("c"), cx);
            })
        });

        let titles: Vec<String> = cx.update(|cx| {
            ["a", "b", "c"]
                .iter()
                .filter_map(|id| list.read(cx).item(&CollectionItemId::new(*id)))
                .map(|item| item.title.clone())
                .collect()
        });
        assert_eq!(
            (titles, cx.update(|cx| list.read(cx).count())),
            (
                vec!["Hydrate".to_owned(), "b".to_owned(), "c".to_owned()],
                3
            )
        );
    }

    #[gpui::test]
    fn removing_a_row_clears_its_busy_marker(cx: &mut TestAppContext) {
        let (list, recorder) = mount(cx);
        cx.update(|cx| {
            list.update(cx, |list, cx| {
                list.apply_listing(Ok(vec![manageable("a")]), cx);
                list.set_busy(&CollectionItemId::new("a"), true, cx);
                list.remove(&CollectionItemId::new("a"), cx);
                list.upsert(manageable("a"), cx);
                list.emit_for(0, CollectionListEvent::Delete, cx);
            })
        });
        cx.run_until_parked();

        assert_eq!(seen(cx, &recorder), vec![Seen::Delete("a".to_owned())]);
    }
}
