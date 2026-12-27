use forge_components::design_rems;
use gpui::Rems;
use std::sync::Arc;

use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, Confirm, ConfirmTone, ForgePalette, Icon, ToastKind, confirm_modal,
    ghost_button, modal, overlay, primary_button_with_icon, secondary_button, tr,
};
use forge_platform_core::{
    BuiltinCollections, CollectionFailure, CollectionItem, CollectionItemId, CollectionMetadata,
    CollectionOperation, CollectionOperationScope, CollectionOutcome, CollectionSubject,
    CollectionTexts, RevisionWait,
};
use forge_types::UserText;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, Rgba, Subscription, Task, Window, div,
    prelude::*,
};
use tokio::runtime::Handle;

use crate::collection_form::{CollectionForm, CollectionFormEvent};
use crate::collection_links::{ItemLinkSource, LinkedActions};
use crate::collection_list::{CollectionList, CollectionListEvent, ListLoad, RowOperation};
use crate::collection_text::collection_failure_message;
use forge_components::PushToast;
use forge_ui_base::RepoFailure;
use forge_ui_base::active_names_language;
use forge_ui_base::resolve_message;
use forge_ui_base::user_text_string;

const MANAGER_WIDTH: Rems = design_rems(560.0);
const BODY_MAX_HEIGHT: Rems = design_rems(440.0);
const FOOTER_GAP: Rems = design_rems(12.0);
const BUTTON_GAP: Rems = design_rems(8.0);
const FOOTER_FONT: Rems = design_rems(11.0);
const NOTE_GAP: Rems = design_rems(12.0);
const LINKED_JOIN: &str = ", ";

pub(crate) enum CollectionManagerEvent {
    Closed,
    Created,
    OperationRan,
}

struct Listing {
    items: CollectionOutcome<Vec<CollectionItem>>,
    links: Option<Result<LinkedActions, RepoFailure>>,
}

enum OperationTarget {
    Row(CollectionItemId),
    Draft(Entity<CollectionForm>),
}

struct OpenForm {
    view: Entity<CollectionForm>,
    _sub: Subscription,
}

pub(crate) struct CollectionManager {
    capability: Arc<dyn BuiltinCollections>,
    metadata: CollectionMetadata,
    title: String,
    accent: Rgba,
    rt_handle: Handle,
    links: ItemLinkSource,
    list: Entity<CollectionList>,
    form: Option<OpenForm>,
    pending_delete: Confirm<CollectionItemId>,
    listing_ticket: u64,
    connected: bool,
    _list_sub: Subscription,
    _revision_watch: Task<()>,
}

impl EventEmitter<CollectionManagerEvent> for CollectionManager {}

impl CollectionManager {
    pub(crate) fn new(
        capability: Arc<dyn BuiltinCollections>,
        metadata: CollectionMetadata,
        accent: Rgba,
        rt_handle: Handle,
        links: ItemLinkSource,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = cx.new(|_| list_for(&metadata));
        let list_sub = cx.subscribe(&list, Self::on_list_event);
        let mut revisions = capability.revisions();
        let revision_watch = cx.spawn(async move |this, cx| {
            while revisions.changed().await == RevisionWait::Changed {
                if this.update(cx, |this, cx| this.reload(cx)).is_err() {
                    break;
                }
            }
        });
        let mut manager = Self {
            title: user_text_string(&metadata.label),
            capability,
            metadata,
            accent,
            rt_handle,
            links,
            list,
            form: None,
            pending_delete: Confirm::default(),
            listing_ticket: 0,
            connected: true,
            _list_sub: list_sub,
            _revision_watch: revision_watch,
        };
        manager.reload(cx);
        manager
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.listing_ticket = self.listing_ticket.wrapping_add(1);
        let ticket = self.listing_ticket;
        self.list.update(cx, |list, cx| list.begin_loading(cx));
        let capability = Arc::clone(&self.capability);
        let collection = self.metadata.id.clone();
        let links = self.links.clone();
        let choices = self.metadata.item_choices.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let items = capability.list(&collection).await;
                let links = match (&items, choices) {
                    (Ok(_), Some(choices)) => Some(links.load(&choices).await),
                    _ => None,
                };
                Listing { items, links }
            },
            move |this, listing, cx| this.apply_listing(ticket, listing, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_listing(&mut self, ticket: u64, listing: Listing, cx: &mut Context<Self>) {
        if ticket != self.listing_ticket {
            return;
        }
        let result = match listing.links {
            Some(Err(failure)) => {
                self.list
                    .update(cx, |list, cx| list.apply_listing(Err(failure), cx));
                cx.notify();
                return;
            }
            Some(Ok(links)) => {
                self.list.update(cx, |list, cx| list.apply_links(links, cx));
                listing.items
            }
            None => listing.items,
        };
        match result {
            Err(failure @ (CollectionFailure::NotEligible | CollectionFailure::NotConnected)) => {
                self.form = None;
                let reason = collection_failure_message(&failure);
                self.list
                    .update(cx, |list, cx| list.mark_unavailable(reason, cx));
            }
            result => {
                let listing = result.map_err(|failure| {
                    RepoFailure::localized(collection_failure_message(&failure))
                });
                self.list
                    .update(cx, |list, cx| list.apply_listing(listing, cx));
            }
        }
        cx.notify();
    }

    pub(crate) fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if self.connected == connected {
            return;
        }
        self.connected = connected;
        self.reload(cx);
    }

    fn at_capacity(&self, cx: &Context<Self>) -> bool {
        self.metadata
            .capacity
            .is_some_and(|capacity| self.list.read(cx).count() >= capacity)
    }

    fn can_create(&self, cx: &Context<Self>) -> bool {
        *self.list.read(cx).load() == ListLoad::Ready && !self.at_capacity(cx)
    }

    fn on_list_event(
        &mut self,
        _list: Entity<CollectionList>,
        event: &CollectionListEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CollectionListEvent::Edit(id) => {
                let item = self.list.read(cx).item(id).cloned();
                if let Some(item) = item {
                    self.open_form(Some(item), cx);
                }
            }
            CollectionListEvent::Delete(id) => {
                self.pending_delete.request(id.clone());
                cx.notify();
            }
            CollectionListEvent::Toggle { item, toggle, on } => {
                self.flip_toggle(item.clone(), toggle.clone(), *on, cx)
            }
            CollectionListEvent::Operation { item, operation } => self.run_operation(
                operation.clone(),
                CollectionSubject::Saved(item.clone()),
                OperationTarget::Row(item.clone()),
                cx,
            ),
            CollectionListEvent::Retry => self.reload(cx),
        }
    }

    fn flip_toggle(
        &mut self,
        item: CollectionItemId,
        toggle: String,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        self.list
            .update(cx, |list, cx| list.set_busy(&item, true, cx));
        let capability = Arc::clone(&self.capability);
        let collection = self.metadata.id.clone();
        let target = item.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                capability
                    .set_toggle(&collection, &target, &toggle, on)
                    .await
            },
            move |this, result, cx| this.apply_item_write(&item, result, cx),
            cx,
        );
    }

    fn apply_item_write(
        &mut self,
        item: &CollectionItemId,
        result: CollectionOutcome<CollectionItem>,
        cx: &mut Context<Self>,
    ) {
        self.list.update(cx, |list, cx| {
            list.set_busy(item, false, cx);
            if let Ok(updated) = &result {
                list.upsert(updated.clone(), cx);
            }
        });
        if let Err(failure) = result {
            report_failure(&failure, cx);
        }
        cx.notify();
    }

    fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_create(cx) {
            return;
        }
        self.open_form(None, cx);
        self.focus_form(window, cx);
    }

    fn open_form(&mut self, item: Option<CollectionItem>, cx: &mut Context<Self>) {
        let schema = self.metadata.fields.clone();
        let view = cx.new(|cx| CollectionForm::new(&schema, item.as_ref(), cx));
        let sub = cx.subscribe(
            &view,
            |this, _, event: &CollectionFormEvent, cx| match event {
                CollectionFormEvent::Cancelled => this.close_form(cx),
            },
        );
        self.form = Some(OpenForm { view, _sub: sub });
        cx.notify();
    }

    fn focus_form(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.form {
            form.view.update(cx, |form, cx| form.focus(window, cx));
        }
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref().map(|form| form.view.clone()) else {
            return;
        };
        let (values, editing) = {
            let form = form.read(cx);
            if !form.can_submit(cx) {
                return;
            }
            (form.values(cx), form.editing().cloned())
        };
        form.update(cx, |form, cx| form.set_submitting(true, cx));
        let capability = Arc::clone(&self.capability);
        let collection = self.metadata.id.clone();
        let created = editing.is_none();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                match editing {
                    Some(item) => capability.update(&collection, &item, &values).await,
                    None => capability.create(&collection, &values).await,
                }
            },
            move |this, result, cx| this.apply_save(&form, created, result, cx),
            cx,
        );
        cx.notify();
    }

    fn form_is_open(&self, form: &Entity<CollectionForm>) -> bool {
        self.form
            .as_ref()
            .is_some_and(|open| open.view.entity_id() == form.entity_id())
    }

    fn apply_save(
        &mut self,
        form: &Entity<CollectionForm>,
        created: bool,
        result: CollectionOutcome<CollectionItem>,
        cx: &mut Context<Self>,
    ) {
        let still_open = self.form_is_open(form);
        match result {
            Ok(item) => {
                cx.push_toast(
                    ToastKind::Success,
                    tr!("collection_saved", title = item.title.clone()),
                );
                self.list.update(cx, |list, cx| list.upsert(item, cx));
                if still_open {
                    self.form = None;
                }
                if created {
                    cx.emit(CollectionManagerEvent::Created);
                }
            }
            Err(failure) => {
                form.update(cx, |form, cx| form.set_submitting(false, cx));
                self.report_form_failure(form, still_open, &failure, cx);
            }
        }
        cx.notify();
    }

    fn report_form_failure(
        &self,
        form: &Entity<CollectionForm>,
        still_open: bool,
        failure: &CollectionFailure,
        cx: &mut Context<Self>,
    ) {
        let shown_on_field = match failure {
            CollectionFailure::InvalidInput {
                field: Some(key),
                message,
            } if still_open => form.update(cx, |form, cx| {
                form.show_field_error(key, resolve_message(message).inline(), cx)
            }),
            _ => false,
        };
        if !shown_on_field {
            report_failure(failure, cx);
        }
    }

    fn run_draft_operation(&mut self, operation: String, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref().map(|form| form.view.clone()) else {
            return;
        };
        let subject = {
            let form = form.read(cx);
            if !form.can_submit(cx) {
                return;
            }
            CollectionSubject::Draft {
                editing: form.editing().cloned(),
                values: form.values(cx),
            }
        };
        self.run_operation(operation, subject, OperationTarget::Draft(form), cx);
    }

    fn run_operation(
        &mut self,
        operation: String,
        subject: CollectionSubject,
        target: OperationTarget,
        cx: &mut Context<Self>,
    ) {
        match &target {
            OperationTarget::Row(item) => self.list.update(cx, |list, cx| {
                list.set_operation_running(item, &operation, true, cx)
            }),
            OperationTarget::Draft(form) => form.update(cx, |form, cx| {
                form.set_running_operation(Some(operation.clone()), cx)
            }),
        }
        let capability = Arc::clone(&self.capability);
        let collection = self.metadata.id.clone();
        let language = active_names_language(cx);
        let key = operation.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                capability
                    .run_operation(&collection, &key, subject, language)
                    .await
            },
            move |this, result, cx| this.apply_operation(&operation, target, result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_operation(
        &mut self,
        operation: &str,
        target: OperationTarget,
        result: CollectionOutcome<UserText>,
        cx: &mut Context<Self>,
    ) {
        match &target {
            OperationTarget::Row(item) => self.list.update(cx, |list, cx| {
                list.set_operation_running(item, operation, false, cx)
            }),
            OperationTarget::Draft(form) => {
                form.update(cx, |form, cx| form.set_running_operation(None, cx))
            }
        }
        match result {
            Ok(outcome) => cx.push_toast(ToastKind::Success, user_text_string(&outcome)),
            Err(failure) => match &target {
                OperationTarget::Draft(form) => {
                    let still_open = self.form_is_open(form);
                    self.report_form_failure(form, still_open, &failure, cx);
                }
                OperationTarget::Row(_) => report_failure(&failure, cx),
            },
        }
        cx.emit(CollectionManagerEvent::OperationRan);
        cx.notify();
    }

    fn draft_operations(&self) -> impl Iterator<Item = &CollectionOperation> {
        self.metadata.operations.iter().filter(|operation| {
            matches!(
                operation.scope,
                CollectionOperationScope::Draft | CollectionOperationScope::SavedAndDraft
            )
        })
    }

    fn declared_text(&self, pick: fn(&CollectionTexts) -> &UserText) -> Option<String> {
        self.metadata
            .texts
            .as_ref()
            .map(|texts| user_text_string(pick(texts)))
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete.cancel();
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.pending_delete.take() else {
            return;
        };
        self.list
            .update(cx, |list, cx| list.set_busy(&item, true, cx));
        let capability = Arc::clone(&self.capability);
        let collection = self.metadata.id.clone();
        let target = item.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { capability.delete(&collection, &target).await },
            move |this, result, cx| this.apply_delete(&item, result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_delete(
        &mut self,
        item: &CollectionItemId,
        result: CollectionOutcome<()>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                let title = self
                    .list
                    .read(cx)
                    .item(item)
                    .map(|item| item.title.clone())
                    .unwrap_or_default();
                self.list.update(cx, |list, cx| list.remove(item, cx));
                cx.push_toast(ToastKind::Success, tr!("collection_deleted", title = title));
            }
            Err(failure) => {
                self.list
                    .update(cx, |list, cx| list.set_busy(item, false, cx));
                report_failure(&failure, cx);
            }
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CollectionManagerEvent::Closed);
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.form.is_some() {
            self.close_form(cx);
        } else {
            self.close(cx);
        }
    }

    fn count_label(&self, cx: &Context<Self>) -> String {
        let list = self.list.read(cx);
        if *list.load() != ListLoad::Ready {
            return tr!("collection_count_unknown");
        }
        let count = list.count().to_string();
        match self.metadata.capacity {
            Some(capacity) if list.count() >= capacity => {
                tr!("collection_count_full", capacity = capacity.to_string())
            }
            Some(capacity) => tr!(
                "collection_count_of",
                count = count,
                capacity = capacity.to_string()
            ),
            None => tr!("collection_count", count = count),
        }
    }

    fn list_footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let count_color = if self.at_capacity(cx) {
            palette.warning
        } else {
            palette.text_faint
        };
        let add = self
            .declared_text(|texts| &texts.add)
            .unwrap_or_else(|| tr!("collection_new"));
        let create = primary_button_with_icon(Icon::Plus, add, palette)
            .disabled(!self.can_create(cx))
            .on_click(
                "collection-manager-new",
                cx.listener(|this, _: &ClickEvent, window, cx| this.open_create(window, cx)),
            );
        let close = secondary_button(tr!("collection_close"), palette).on_click(
            "collection-manager-close-footer",
            cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
        );
        footer_row(
            div()
                .font_family(cx.mono_family())
                .text_size(FOOTER_FONT)
                .text_color(count_color)
                .child(self.count_label(cx))
                .into_any_element(),
            close.into_any_element(),
            create.into_any_element(),
        )
    }

    fn form_footer(
        &self,
        form: &Entity<CollectionForm>,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (can_submit, submitting) = {
            let form = form.read(cx);
            (form.can_submit(cx), form.is_submitting())
        };
        let save = primary_button_with_icon(Icon::Check, tr!("collection_save"), palette)
            .busy(submitting)
            .disabled(!can_submit)
            .on_click(
                "collection-manager-save",
                cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx)),
            );
        let back = secondary_button(tr!("common_cancel"), palette).on_click(
            "collection-manager-back",
            cx.listener(|this, _: &ClickEvent, _, cx| this.close_form(cx)),
        );
        let leading = if self.draft_operations().next().is_some() {
            self.draft_operation_buttons(form, can_submit, palette, cx)
        } else {
            self.form_note(palette, cx)
        };
        footer_row(leading, back.into_any_element(), save.into_any_element())
    }

    fn form_note(&self, palette: &ForgePalette, cx: &Context<Self>) -> AnyElement {
        div()
            .font_family(cx.body_family())
            .text_size(FOOTER_FONT)
            .text_color(palette.text_faint)
            .child(
                self.declared_text(|texts| &texts.form_note)
                    .unwrap_or_else(|| tr!("collection_form_footer")),
            )
            .into_any_element()
    }

    fn draft_operation_buttons(
        &self,
        form: &Entity<CollectionForm>,
        can_submit: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = form.read(cx).running_operation().map(str::to_owned);
        let mut buttons = div().flex().items_center().gap(BUTTON_GAP);
        for (index, operation) in self.draft_operations().enumerate() {
            let busy = running.as_deref() == Some(operation.key.as_str());
            let label = if busy {
                user_text_string(&operation.label.busy)
            } else {
                user_text_string(&operation.label.idle)
            };
            let key = operation.key.clone();
            buttons = buttons.child(
                ghost_button(label, palette)
                    .busy(busy)
                    .disabled(!can_submit)
                    .on_click(
                        ("collection-manager-operation", index),
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.run_draft_operation(key.clone(), cx)
                        }),
                    ),
            );
        }
        buttons.into_any_element()
    }

    fn delete_overlay(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = self.pending_delete.get()?;
        let list = self.list.read(cx);
        let title = list
            .item(pending)
            .map(|item| item.title.clone())
            .unwrap_or_default();
        let linked = list.linked(pending);
        let body = if linked.is_empty() {
            self.declared_text(|texts| &texts.delete_body)
                .unwrap_or_else(|| tr!("collection_delete_body"))
        } else {
            tr!(
                "collection_delete_body_linked",
                count = i64::try_from(linked.len()).unwrap_or(i64::MAX),
                names = linked.join(LINKED_JOIN)
            )
        };
        let card = confirm_modal(
            self.declared_text(|texts| &texts.delete_title)
                .unwrap_or_else(|| tr!("collection_delete_title")),
            body,
            ConfirmTone::Destructive,
            palette,
        )
        .item_name(title)
        .esc_hint(tr!("widget_confirm_esc_to_cancel"))
        .on_cancel(
            "collection-delete-cancel",
            tr!("common_cancel"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_delete(cx)),
        )
        .on_confirm(
            "collection-delete-confirm",
            tr!("collection_delete_confirm"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_delete(cx)),
        );
        let view = cx.entity();
        Some(
            overlay(card, palette)
                .on_dismiss("collection-delete-scrim", move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel_delete(cx));
                })
                .into_any_element(),
        )
    }
}

impl CollectionManager {
    fn form_subtitle(&self, form: &Entity<CollectionForm>, cx: &Context<Self>) -> String {
        match form.read(cx).editing_title() {
            Some(title) => self
                .declared_text(|texts| &texts.edit_title)
                .unwrap_or_else(|| tr!("collection_form_editing", title = title.to_owned())),
            None => self
                .declared_text(|texts| &texts.create_title)
                .unwrap_or_else(|| tr!("collection_form_creating")),
        }
    }
}

fn list_for(metadata: &CollectionMetadata) -> CollectionList {
    let toggles = metadata
        .toggles
        .iter()
        .map(|toggle| (toggle.key.clone(), user_text_string(&toggle.label)));
    let operations = metadata
        .operations
        .iter()
        .filter(|operation| {
            matches!(
                operation.scope,
                CollectionOperationScope::Saved | CollectionOperationScope::SavedAndDraft
            )
        })
        .map(|operation| RowOperation {
            key: operation.key.clone(),
            idle: user_text_string(&operation.label.idle),
            busy: user_text_string(&operation.label.busy),
        })
        .collect();
    let mut list = CollectionList::new(toggles).with_operations(operations);
    if metadata.item_choices.is_some() {
        list = list.tracking_links();
    }
    if let Some(texts) = &metadata.texts {
        list = list.with_empty_text(user_text_string(&texts.empty));
    }
    list
}

impl Render for CollectionManager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let (content, footer, subtitle) = match self.form.as_ref().map(|form| form.view.clone()) {
            Some(form) => {
                let subtitle = self.form_subtitle(&form, cx);
                let footer = self.form_footer(&form, &palette, cx);
                let content = if self.draft_operations().next().is_some() {
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(NOTE_GAP)
                        .child(form)
                        .child(self.form_note(&palette, cx))
                        .into_any_element()
                } else {
                    form.into_any_element()
                };
                (content, footer, subtitle)
            }
            None => (
                self.list.clone().into_any_element(),
                self.list_footer(&palette, cx),
                tr!("collection_modal_subtitle"),
            ),
        };
        let body = div()
            .id("collection-manager-body")
            .w_full()
            .max_h(BODY_MAX_HEIGHT)
            .min_h_0()
            .overflow_y_revealing_focus()
            .child(content);

        let card = modal(self.title.clone(), body, &palette)
            .header_icon(Icon::from_name(self.metadata.icon.as_str()), self.accent)
            .subtitle(subtitle)
            .width(MANAGER_WIDTH)
            .body_scrolls_itself()
            .footer(footer)
            .on_close(
                "collection-manager-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx)),
            );

        let view = cx.entity();
        let manager_overlay = overlay(card, &palette)
            .on_dismiss("collection-manager-scrim", move |_window, cx| {
                view.update(cx, |this, cx| this.dismiss(cx));
            })
            .into_any_element();

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(manager_overlay)
            .children(self.delete_overlay(&palette, cx))
    }
}

fn footer_row(hint: AnyElement, secondary: AnyElement, primary: AnyElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(FOOTER_GAP)
        .child(hint)
        .child(
            div()
                .flex()
                .items_center()
                .gap(BUTTON_GAP)
                .child(secondary)
                .child(primary),
        )
        .into_any_element()
}

fn report_failure(failure: &CollectionFailure, cx: &mut Context<CollectionManager>) {
    tracing::warn!(%failure, "collection write failed");
    cx.push_toast(ToastKind::Error, collection_failure_message(failure));
}

#[cfg(test)]
mod tests {
    use forge_components::{Density, ThemeId};
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::{FakeCollections, owned_reward, pump, runtime};
    use forge_components::Presentation;

    struct Harness {
        manager: Entity<CollectionManager>,
        fake: Arc<FakeCollections>,
        rt: tokio::runtime::Runtime,
    }

    impl Harness {
        fn open(
            cx: &mut TestAppContext,
            listing: CollectionOutcome<Vec<CollectionItem>>,
            settle: bool,
        ) -> Self {
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            });
            let rt = runtime();
            let fake = FakeCollections::listing(listing);
            let capability = Arc::clone(&fake) as Arc<dyn BuiltinCollections>;
            let handle = rt.handle().clone();
            let manager = cx.update(|cx| {
                cx.new(|cx| {
                    CollectionManager::new(
                        capability,
                        FakeCollections::metadata(),
                        gpui::rgba(0x9146ffff),
                        handle,
                        cx,
                    )
                })
            });
            let harness = Self { manager, fake, rt };
            if settle {
                harness.settle(cx);
            }
            harness
        }

        fn settle(&self, cx: &mut TestAppContext) {
            pump(&self.rt);
            cx.run_until_parked();
            pump(&self.rt);
            cx.run_until_parked();
        }

        fn connect(&self, cx: &mut TestAppContext, connected: bool) {
            self.manager
                .update(cx, |manager, cx| manager.set_connected(connected, cx));
            self.settle(cx);
        }

        fn load(&self, cx: &mut TestAppContext) -> ListLoad {
            self.manager
                .read_with(cx, |manager, cx| manager.list.read(cx).load().clone())
        }

        fn rows(&self, cx: &mut TestAppContext) -> usize {
            self.manager
                .read_with(cx, |manager, cx| manager.list.read(cx).count())
        }

        fn form_open(&self, cx: &mut TestAppContext) -> bool {
            self.manager
                .read_with(cx, |manager, _| manager.form.is_some())
        }
    }

    fn rewards() -> Vec<CollectionItem> {
        vec![owned_reward("r-1", "Hydrate")]
    }

    #[gpui::test]
    fn an_ineligible_or_offline_channel_shows_unavailable_while_other_failures_stay_retryable(
        cx: &mut TestAppContext,
    ) {
        for (failure, unavailable) in [
            (CollectionFailure::NotEligible, true),
            (CollectionFailure::NotConnected, true),
            (CollectionFailure::Transport, false),
            (CollectionFailure::Unauthorized, false),
            (CollectionFailure::RateLimited, false),
        ] {
            let harness = Harness::open(cx, Err(failure.clone()), true);

            let load = harness.load(cx);

            assert_eq!(
                (
                    matches!(load, ListLoad::Unavailable(_)),
                    matches!(load, ListLoad::Failed(_)),
                ),
                (unavailable, !unavailable),
                "{failure:?}"
            );
        }
    }

    #[gpui::test]
    fn a_dropped_connection_clears_the_rows_and_marks_the_list_unavailable(
        cx: &mut TestAppContext,
    ) {
        let harness = Harness::open(cx, Ok(rewards()), true);

        harness.connect(cx, false);

        assert_eq!(
            (
                matches!(harness.load(cx), ListLoad::Unavailable(_)),
                harness.rows(cx)
            ),
            (true, 0)
        );
    }

    #[gpui::test]
    fn a_dropped_connection_closes_an_open_edit_form(cx: &mut TestAppContext) {
        let harness = Harness::open(cx, Ok(rewards()), true);
        harness.manager.update(cx, |manager, cx| {
            manager.on_list_event(
                manager.list.clone(),
                &CollectionListEvent::Edit(CollectionItemId::new("r-1")),
                cx,
            )
        });
        assert!(harness.form_open(cx));

        harness.connect(cx, false);

        assert!(!harness.form_open(cx));
    }

    #[gpui::test]
    fn a_restored_connection_relists_the_rewards(cx: &mut TestAppContext) {
        let harness = Harness::open(cx, Ok(rewards()), true);
        harness.connect(cx, false);

        harness.connect(cx, true);

        assert_eq!(
            (
                harness.load(cx),
                harness.rows(cx),
                harness.fake.list_calls()
            ),
            (ListLoad::Ready, 1, 2)
        );
    }

    #[gpui::test]
    fn repeating_the_current_connection_state_does_not_relist(cx: &mut TestAppContext) {
        let harness = Harness::open(cx, Ok(rewards()), true);

        harness.connect(cx, true);
        harness.connect(cx, true);

        assert_eq!(harness.fake.list_calls(), 1);
    }

    #[gpui::test]
    fn a_listing_in_flight_when_the_connection_drops_is_discarded(cx: &mut TestAppContext) {
        let harness = Harness::open(cx, Ok(rewards()), false);

        harness.connect(cx, false);

        assert_eq!(
            (
                matches!(harness.load(cx), ListLoad::Unavailable(_)),
                harness.rows(cx)
            ),
            (true, 0)
        );
    }
}
