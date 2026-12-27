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
    use forge_storage::Language;
    use gpui::{Entity, Subscription, TestAppContext};
    use rstest::rstest;

    use super::*;
    use crate::test_support::{in_test_app, install_language};

    const ENABLED: &str = "enabled";
    const TEST_POST: &str = "test_post";

    #[derive(Debug, PartialEq, Eq)]
    enum Seen {
        Edit(String),
        Delete(String),
        Toggle(String, String, bool),
        Operation(String, String),
        Retry,
    }

    struct Recorder {
        seen: Vec<Seen>,
        _sub: Subscription,
    }

    fn item(id: &str, access: CollectionItemAccess) -> CollectionItem {
        CollectionItem {
            id: CollectionItemId::new(id),
            title: id.to_owned(),
            values: BTreeMap::new(),
            toggles: BTreeMap::from([(ENABLED.to_owned(), true)]),
            access,
        }
    }

    fn manageable(id: &str) -> CollectionItem {
        item(id, CollectionItemAccess::Manageable)
    }

    fn read_only(id: &str) -> CollectionItem {
        item(
            id,
            CollectionItemAccess::ReadOnly {
                reason: forge_types::VerbatimText::new("elsewhere").into(),
            },
        )
    }

    fn id(id: &str) -> CollectionItemId {
        CollectionItemId::new(id)
    }

    fn mount_list(
        cx: &mut TestAppContext,
        list: CollectionList,
    ) -> (Entity<CollectionList>, Entity<Recorder>) {
        let list = cx.update(|cx| cx.new(|_| list));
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
                        CollectionListEvent::Operation { item, operation } => {
                            Seen::Operation(item.to_string(), operation.clone())
                        }
                        CollectionListEvent::Retry => Seen::Retry,
                    });
                }),
            })
        });
        (list, recorder)
    }

    fn plain_list() -> CollectionList {
        CollectionList::new([(ENABLED.to_owned(), "Enabled".to_owned())])
    }

    fn operating_list() -> CollectionList {
        plain_list().with_operations(vec![RowOperation {
            key: TEST_POST.to_owned(),
            idle: "Test post".to_owned(),
            busy: "Posting".to_owned(),
        }])
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<CollectionList>, Entity<Recorder>) {
        mount_list(cx, plain_list())
    }

    fn listed_in(
        cx: &mut TestAppContext,
        list: CollectionList,
        items: Vec<CollectionItem>,
    ) -> (Entity<CollectionList>, Entity<Recorder>) {
        let (list, recorder) = mount_list(cx, list);
        cx.update(|cx| list.update(cx, |list, cx| list.apply_listing(Ok(items), cx)));
        (list, recorder)
    }

    fn listed(cx: &mut TestAppContext, items: Vec<CollectionItem>) -> Entity<CollectionList> {
        listed_in(cx, plain_list(), items).0
    }

    fn update(
        cx: &mut TestAppContext,
        list: &Entity<CollectionList>,
        change: impl FnOnce(&mut CollectionList, &mut Context<CollectionList>),
    ) {
        cx.update(|cx| list.update(cx, change));
        cx.run_until_parked();
    }

    fn poke_every_control(cx: &mut TestAppContext, list: &Entity<CollectionList>) {
        update(cx, list, |list, cx| {
            list.emit_toggle(0, 0, cx);
            list.emit_for(0, CollectionListEvent::Edit, cx);
            list.emit_for(0, CollectionListEvent::Delete, cx);
            list.emit_operation(0, 0, cx);
        });
    }

    fn seen(cx: &mut TestAppContext, recorder: &Entity<Recorder>) -> Vec<Seen> {
        cx.update(|cx| recorder.update(cx, |recorder, _| std::mem::take(&mut recorder.seen)))
    }

    fn load(cx: &mut TestAppContext, list: &Entity<CollectionList>) -> ListLoad {
        cx.update(|cx| list.read(cx).load().clone())
    }

    mod loading {
        use super::*;

        #[gpui::test]
        fn reload_over_ready_listing_keeps_rows_on_screen(cx: &mut TestAppContext) {
            let list = listed(cx, vec![manageable("a")]);

            update(cx, &list, |list, cx| list.begin_loading(cx));

            assert_eq!(load(cx, &list), ListLoad::Ready);
        }

        #[gpui::test]
        fn reload_over_failed_listing_shows_loading(cx: &mut TestAppContext) {
            let (list, _) = mount(cx);

            update(cx, &list, |list, cx| {
                list.apply_listing(Err(RepoFailure::operation("offline")), cx);
                list.begin_loading(cx);
            });

            assert_eq!(load(cx, &list), ListLoad::Loading);
        }

        #[gpui::test]
        fn unavailable_clears_rows(cx: &mut TestAppContext) {
            let list = listed(cx, vec![manageable("a")]);

            update(cx, &list, |list, cx| {
                list.mark_unavailable("offline".to_owned(), cx)
            });

            assert_eq!(cx.update(|cx| list.read(cx).count()), 0);
        }
    }

    mod row_controls {
        use super::*;

        #[gpui::test]
        fn manageable_row_emits_every_control(cx: &mut TestAppContext) {
            let (list, recorder) = listed_in(cx, operating_list(), vec![manageable("a")]);

            poke_every_control(cx, &list);

            assert_eq!(
                seen(cx, &recorder),
                vec![
                    Seen::Toggle("a".to_owned(), ENABLED.to_owned(), false),
                    Seen::Edit("a".to_owned()),
                    Seen::Delete("a".to_owned()),
                    Seen::Operation("a".to_owned(), TEST_POST.to_owned()),
                ]
            );
        }

        #[gpui::test]
        fn read_only_row_emits_nothing(cx: &mut TestAppContext) {
            let (list, recorder) = listed_in(cx, operating_list(), vec![read_only("a")]);

            poke_every_control(cx, &list);

            assert_eq!(seen(cx, &recorder), Vec::new());
        }

        #[gpui::test]
        fn busy_row_emits_nothing(cx: &mut TestAppContext) {
            let (list, recorder) = listed_in(cx, operating_list(), vec![manageable("a")]);
            update(cx, &list, |list, cx| list.set_busy(&id("a"), true, cx));

            poke_every_control(cx, &list);

            assert_eq!(seen(cx, &recorder), Vec::new());
        }

        #[gpui::test]
        fn fresh_listing_drops_busy_markers_only_for_vanished_rows(cx: &mut TestAppContext) {
            let (list, recorder) = mount(cx);

            update(cx, &list, |list, cx| {
                list.apply_listing(Ok(vec![manageable("a"), manageable("b")]), cx);
                list.set_busy(&id("a"), true, cx);
                list.set_busy(&id("b"), true, cx);
                list.apply_listing(Ok(vec![manageable("a")]), cx);
                list.upsert(manageable("b"), cx);
                list.emit_for(0, CollectionListEvent::Edit, cx);
                list.emit_for(1, CollectionListEvent::Edit, cx);
            });

            assert_eq!(seen(cx, &recorder), vec![Seen::Edit("b".to_owned())]);
        }

        #[gpui::test]
        fn removing_row_clears_its_busy_marker(cx: &mut TestAppContext) {
            let (list, recorder) = mount(cx);

            update(cx, &list, |list, cx| {
                list.apply_listing(Ok(vec![manageable("a")]), cx);
                list.set_busy(&id("a"), true, cx);
                list.remove(&id("a"), cx);
                list.upsert(manageable("a"), cx);
                list.emit_for(0, CollectionListEvent::Delete, cx);
            });

            assert_eq!(seen(cx, &recorder), vec![Seen::Delete("a".to_owned())]);
        }
    }

    mod row_operation {
        use super::*;

        fn run_twice(
            cx: &mut TestAppContext,
            between: impl FnOnce(&mut CollectionList, &mut Context<CollectionList>),
        ) -> Vec<Seen> {
            let (list, recorder) =
                listed_in(cx, operating_list(), vec![manageable("a"), manageable("b")]);
            update(cx, &list, |list, cx| {
                list.emit_operation(0, 0, cx);
                list.set_operation_running(&id("a"), TEST_POST, true, cx);
                between(list, cx);
            });
            seen(cx, &recorder)
        }

        #[gpui::test]
        fn running_operation_ignores_repeat_on_same_row(cx: &mut TestAppContext) {
            let seen = run_twice(cx, |list, cx| list.emit_operation(0, 0, cx));

            assert_eq!(
                seen,
                vec![Seen::Operation("a".to_owned(), TEST_POST.to_owned())]
            );
        }

        #[gpui::test]
        fn settled_operation_runs_again(cx: &mut TestAppContext) {
            let seen = run_twice(cx, |list, cx| {
                list.set_operation_running(&id("a"), TEST_POST, false, cx);
                list.emit_operation(0, 0, cx);
            });

            assert_eq!(seen.len(), 2);
        }

        #[gpui::test]
        fn running_operation_leaves_other_row_free(cx: &mut TestAppContext) {
            let seen = run_twice(cx, |list, cx| list.emit_operation(1, 0, cx));

            assert_eq!(
                seen,
                vec![
                    Seen::Operation("a".to_owned(), TEST_POST.to_owned()),
                    Seen::Operation("b".to_owned(), TEST_POST.to_owned()),
                ]
            );
        }

        #[gpui::test]
        fn removing_row_clears_its_running_operation(cx: &mut TestAppContext) {
            let seen = run_twice(cx, |list, cx| {
                list.remove(&id("a"), cx);
                list.upsert(manageable("a"), cx);
                list.emit_operation(1, 0, cx);
            });

            assert_eq!(seen.len(), 2);
        }

        #[gpui::test]
        fn choosing_operation_closes_row_menu(cx: &mut TestAppContext) {
            let (list, _) = listed_in(cx, operating_list(), vec![manageable("a")]);

            update(cx, &list, |list, cx| {
                list.toggle_menu(0, Point::default(), cx);
                list.emit_operation(0, 0, cx);
            });

            assert_eq!(cx.update(|cx| list.read(cx).menu.open.clone()), None);
        }
    }

    mod upsert {
        use super::*;

        #[gpui::test]
        fn replaces_known_row_in_place(cx: &mut TestAppContext) {
            let list = listed(cx, vec![manageable("a"), manageable("b")]);
            let mut renamed = manageable("a");
            renamed.title = "Hydrate".to_owned();

            update(cx, &list, |list, cx| list.upsert(renamed, cx));

            let titles: Vec<String> = cx.update(|cx| {
                list.read(cx)
                    .items
                    .iter()
                    .map(|item| item.title.clone())
                    .collect()
            });
            assert_eq!(titles, ["Hydrate", "b"]);
        }

        #[gpui::test]
        fn appends_unknown_row(cx: &mut TestAppContext) {
            let list = listed(cx, vec![manageable("a")]);

            update(cx, &list, |list, cx| list.upsert(manageable("c"), cx));

            assert_eq!(cx.update(|cx| list.read(cx).count()), 2);
        }
    }

    mod linked_actions {
        use super::*;

        fn summary_of(
            cx: &mut TestAppContext,
            list: CollectionList,
            linked: &[&str],
        ) -> Option<String> {
            install_language(Language::En);
            let (list, _) = listed_in(cx, list, vec![manageable("a")]);
            let links = LinkedActions::from([(
                id("a"),
                linked.iter().map(|name| (*name).to_owned()).collect(),
            )]);
            update(cx, &list, |list, cx| list.apply_links(links, cx));
            cx.update(|cx| list.read(cx).linked_summary(&id("a")))
        }

        #[gpui::test]
        fn untracked_list_shows_no_summary(cx: &mut TestAppContext) {
            assert_eq!(summary_of(cx, plain_list(), &["Announce"]), None);
        }

        #[gpui::test]
        fn unlinked_row_says_no_action_uses_it(cx: &mut TestAppContext) {
            let shown = summary_of(cx, plain_list().tracking_links(), &[]);

            assert_eq!(shown, Some(tr!("collection_linked_none")));
        }

        #[rstest]
        #[case::at_limit(LINKED_INLINE_LIMIT, true)]
        #[case::one_over_limit(LINKED_INLINE_LIMIT + 1, false)]
        fn names_show_inline_up_to_limit(#[case] chars: usize, #[case] inline: bool) {
            in_test_app(move |cx| {
                let first = "a".repeat(chars - LINKED_JOIN.len() - 1);
                let names = [first.as_str(), "b"];

                let shown = summary_of(cx, plain_list().tracking_links(), &names);

                assert_eq!(shown == Some(names.join(LINKED_JOIN)), inline);
            });
        }

        #[gpui::test]
        fn names_past_limit_show_count(cx: &mut TestAppContext) {
            let long = "a".repeat(LINKED_INLINE_LIMIT);

            let shown = summary_of(cx, plain_list().tracking_links(), &[&long, "b"]);

            assert_eq!(shown, Some(tr!("collection_linked_count", count = 2_i64)));
        }

        #[gpui::test]
        fn limit_counts_characters_not_bytes(cx: &mut TestAppContext) {
            let names = ["ї".repeat(LINKED_INLINE_LIMIT)];
            let names: Vec<&str> = names.iter().map(String::as_str).collect();

            let shown = summary_of(cx, plain_list().tracking_links(), &names);

            assert_eq!(shown, Some(names.join(LINKED_JOIN)));
        }
    }
}
