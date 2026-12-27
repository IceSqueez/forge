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
    use std::collections::BTreeMap;

    use forge_components::Toasts;
    use forge_platform_core::{
        CollectionField, CollectionFieldAccess, CollectionId, CollectionItemAccess, OptionListId,
        QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SectionIcon,
        SetupActionText,
    };
    use forge_registry::{SubActionRegistry, TriggerRegistry};
    use forge_storage::{ActionRepo, Language, MockActionRepo, StorageError};
    use forge_types::{NamesLanguage, VerbatimText};
    use gpui::TestAppContext;
    use rstest::rstest;

    use super::*;
    use crate::test_support::{
        OPERATION_DONE, RanOperation, ScriptedCollections, StubActions, Write, action_picking,
        error_toasts, in_test_app, install_language, install_presentation, picking_registry, pump,
        runtime,
    };

    const NAME: &str = "name";
    const URL: &str = "url";
    const TEST_POST: &str = "test_post";
    const SAVED_ID: &str = "alerts";
    const DEFAULT_NAME: &str = "raids";
    const SAVED_URL: &str = "https://example.test/hook";
    const WEBHOOK_NAMES: &str = "fixture.webhook_names";

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Emitted {
        Closed,
        Created,
        OperationRan,
    }

    struct EventLog {
        seen: Vec<Emitted>,
        _sub: Subscription,
    }

    struct Harness {
        manager: Entity<CollectionManager>,
        fake: Arc<ScriptedCollections>,
        log: Entity<EventLog>,
        rt: tokio::runtime::Runtime,
    }

    fn text_field(key: &str, default: Option<&str>) -> CollectionField {
        CollectionField {
            field: QuickActionField {
                key: key.to_owned(),
                label: VerbatimText::new(key).into(),
                kind: QuickActionFieldKind::Text,
                default: default.map(|text| QuickActionFieldValue::Text(text.to_owned())),
                placeholder: None,
                hint: None,
                required: true,
                reads_current: false,
            },
            max_chars: None,
            secret: None,
            access: CollectionFieldAccess::Editable,
        }
    }

    fn operation(scope: CollectionOperationScope) -> CollectionOperation {
        CollectionOperation {
            key: TEST_POST.to_owned(),
            label: SetupActionText {
                idle: VerbatimText::new("Test post").into(),
                busy: VerbatimText::new("Posting").into(),
            },
            scope,
        }
    }

    fn metadata_with(default_name: Option<&str>) -> CollectionMetadata {
        CollectionMetadata {
            id: CollectionId::new("webhooks"),
            label: VerbatimText::new("Channel bindings").into(),
            icon: SectionIcon::new("webhook"),
            capacity: None,
            fields: vec![
                text_field(NAME, default_name),
                text_field(URL, Some(SAVED_URL)),
            ],
            toggles: Vec::new(),
            operations: vec![operation(CollectionOperationScope::SavedAndDraft)],
            texts: None,
            item_choices: None,
        }
    }

    fn metadata() -> CollectionMetadata {
        metadata_with(Some(DEFAULT_NAME))
    }

    fn texts() -> CollectionTexts {
        let text = |text: &str| UserText::from(VerbatimText::new(text));
        CollectionTexts {
            add: text("Bind channel"),
            create_title: text("New binding"),
            edit_title: text("Edit binding"),
            form_note: text("Stored encrypted"),
            empty: text("No bindings"),
            delete_title: text("Delete binding"),
            delete_body: text("Gone for good"),
        }
    }

    fn values(name: &str) -> BTreeMap<String, QuickActionFieldValue> {
        BTreeMap::from([
            (
                NAME.to_owned(),
                QuickActionFieldValue::Text(name.to_owned()),
            ),
            (
                URL.to_owned(),
                QuickActionFieldValue::Text(SAVED_URL.to_owned()),
            ),
        ])
    }

    fn saved(title: &str) -> CollectionItem {
        CollectionItem {
            id: CollectionItemId::new(SAVED_ID),
            title: title.to_owned(),
            values: values(SAVED_ID),
            toggles: BTreeMap::new(),
            access: CollectionItemAccess::Manageable,
        }
    }

    fn rows() -> Vec<CollectionItem> {
        vec![saved(SAVED_ID)]
    }

    fn no_links() -> ItemLinkSource {
        links_over(Arc::new(StubActions), SubActionRegistry::new())
    }

    fn links_over(actions: Arc<dyn ActionRepo>, sub_actions: SubActionRegistry) -> ItemLinkSource {
        ItemLinkSource {
            actions,
            sub_actions: Arc::new(sub_actions),
            triggers: Arc::new(TriggerRegistry::new()),
        }
    }

    impl Harness {
        fn open(cx: &mut TestAppContext, listing: CollectionOutcome<Vec<CollectionItem>>) -> Self {
            Self::open_with(cx, metadata(), listing, no_links(), true)
        }

        fn open_with(
            cx: &mut TestAppContext,
            metadata: CollectionMetadata,
            listing: CollectionOutcome<Vec<CollectionItem>>,
            links: ItemLinkSource,
            settle: bool,
        ) -> Self {
            Self::open_over(
                cx,
                ScriptedCollections::listing(listing),
                metadata,
                links,
                settle,
            )
        }

        fn open_over(
            cx: &mut TestAppContext,
            fake: Arc<ScriptedCollections>,
            metadata: CollectionMetadata,
            links: ItemLinkSource,
            settle: bool,
        ) -> Self {
            install_language(Language::En);
            install_presentation(cx);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = runtime();
            let capability = Arc::clone(&fake) as Arc<dyn BuiltinCollections>;
            let handle = rt.handle().clone();
            let manager = cx.update(|cx| {
                cx.new(|cx| {
                    CollectionManager::new(
                        capability,
                        metadata,
                        gpui::rgba(0x5865f2ff),
                        handle,
                        links,
                        cx,
                    )
                })
            });
            let log = cx.update(|cx| {
                cx.new(|cx| EventLog {
                    seen: Vec::new(),
                    _sub: cx.subscribe(&manager, |log: &mut EventLog, _, event, _| {
                        log.seen.push(match event {
                            CollectionManagerEvent::Closed => Emitted::Closed,
                            CollectionManagerEvent::Created => Emitted::Created,
                            CollectionManagerEvent::OperationRan => Emitted::OperationRan,
                        });
                    }),
                })
            });
            let harness = Self {
                manager,
                fake,
                log,
                rt,
            };
            if settle {
                harness.settle(cx);
            }
            harness
        }

        fn settle(&self, cx: &mut TestAppContext) {
            for _ in 0..3 {
                pump(&self.rt);
                cx.run_until_parked();
            }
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

        fn row_title(&self, cx: &mut TestAppContext) -> Option<String> {
            self.manager.read_with(cx, |manager, cx| {
                manager
                    .list
                    .read(cx)
                    .item(&CollectionItemId::new(SAVED_ID))
                    .map(|item| item.title.clone())
            })
        }

        fn linked(&self, cx: &mut TestAppContext) -> Vec<String> {
            self.manager.read_with(cx, |manager, cx| {
                manager
                    .list
                    .read(cx)
                    .linked(&CollectionItemId::new(SAVED_ID))
                    .to_vec()
            })
        }

        fn form(&self, cx: &mut TestAppContext) -> Option<Entity<CollectionForm>> {
            self.manager.read_with(cx, |manager, _| {
                manager.form.as_ref().map(|form| form.view.clone())
            })
        }

        fn form_open(&self, cx: &mut TestAppContext) -> bool {
            self.form(cx).is_some()
        }

        fn running_draft_operation(&self, cx: &mut TestAppContext) -> Option<String> {
            let form = self.form(cx)?;
            form.read_with(cx, |form, _| form.running_operation().map(str::to_owned))
        }

        fn edit_saved(&self, cx: &mut TestAppContext) {
            self.list_event(
                cx,
                CollectionListEvent::Edit(CollectionItemId::new(SAVED_ID)),
            );
        }

        fn open_create_form(&self, cx: &mut TestAppContext) {
            self.manager
                .update(cx, |manager, cx| manager.open_form(None, cx));
        }

        fn submit(&self, cx: &mut TestAppContext) {
            self.manager.update(cx, |manager, cx| manager.submit(cx));
        }

        fn run_on_row(&self, cx: &mut TestAppContext) {
            self.list_event(
                cx,
                CollectionListEvent::Operation {
                    item: CollectionItemId::new(SAVED_ID),
                    operation: TEST_POST.to_owned(),
                },
            );
        }

        fn run_on_draft(&self, cx: &mut TestAppContext) {
            self.manager.update(cx, |manager, cx| {
                manager.run_draft_operation(TEST_POST.to_owned(), cx)
            });
        }

        fn list_event(&self, cx: &mut TestAppContext, event: CollectionListEvent) {
            self.manager.update(cx, |manager, cx| {
                manager.on_list_event(manager.list.clone(), &event, cx)
            });
        }

        fn emitted(&self, cx: &mut TestAppContext) -> Vec<Emitted> {
            self.log.read_with(cx, |log, _| log.seen.clone())
        }

        fn error_toasts(&self, cx: &mut TestAppContext) -> usize {
            cx.update(|cx| error_toasts(cx))
        }

        fn success_toasts(&self, cx: &mut TestAppContext) -> Vec<String> {
            cx.update(|cx| {
                cx.global::<Toasts>()
                    .items()
                    .iter()
                    .filter(|toast| toast.kind == ToastKind::Success)
                    .map(|toast| toast.message.to_string())
                    .collect()
            })
        }
    }

    fn field_rejection(field: &str) -> CollectionFailure {
        CollectionFailure::InvalidInput {
            field: Some(field.to_owned()),
            message: forge_types::MessageRef::new(forge_ui_base::OPERATION_FAILED),
        }
    }

    mod listing {
        use super::*;

        #[derive(Debug, PartialEq, Eq)]
        enum Shown {
            Unavailable,
            Retryable,
        }

        #[rstest]
        #[case::not_eligible(CollectionFailure::NotEligible, Shown::Unavailable)]
        #[case::not_connected(CollectionFailure::NotConnected, Shown::Unavailable)]
        #[case::transport(CollectionFailure::Transport, Shown::Retryable)]
        #[case::unauthorized(CollectionFailure::Unauthorized, Shown::Retryable)]
        #[case::rate_limited(CollectionFailure::RateLimited, Shown::Retryable)]
        fn failure_shows_as_unavailable_or_retryable(
            #[case] failure: CollectionFailure,
            #[case] expected: Shown,
        ) {
            in_test_app(move |cx| {
                let harness = Harness::open(cx, Err(failure));

                let shown = match harness.load(cx) {
                    ListLoad::Unavailable(_) => Some(Shown::Unavailable),
                    ListLoad::Failed(_) => Some(Shown::Retryable),
                    ListLoad::Loading | ListLoad::Ready => None,
                };

                assert_eq!(shown, Some(expected));
            });
        }

        #[gpui::test]
        fn revision_bump_relists(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));

            harness.fake.bump();
            harness.settle(cx);

            assert_eq!(harness.fake.list_calls(), 2);
        }

        #[gpui::test]
        fn retry_relists(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Err(CollectionFailure::Transport));
            harness.fake.relist(Ok(rows()));

            harness.list_event(cx, CollectionListEvent::Retry);
            harness.settle(cx);

            assert_eq!(harness.load(cx), ListLoad::Ready);
        }
    }

    mod connection {
        use super::*;

        #[gpui::test]
        fn drop_relists(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));

            harness.connect(cx, false);

            assert_eq!(harness.fake.list_calls(), 2);
        }

        #[gpui::test]
        fn drop_keeps_rows_capability_still_lists(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));

            harness.connect(cx, false);

            assert_eq!((harness.load(cx), harness.rows(cx)), (ListLoad::Ready, 1));
        }

        #[gpui::test]
        fn drop_clears_rows_when_capability_reports_offline(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.relist(Err(CollectionFailure::NotConnected));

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
        fn drop_closes_open_form_when_capability_reports_offline(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.edit_saved(cx);
            harness.fake.relist(Err(CollectionFailure::NotConnected));

            harness.connect(cx, false);

            assert!(!harness.form_open(cx));
        }

        #[gpui::test]
        fn restore_relists_rows(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.relist(Err(CollectionFailure::NotConnected));
            harness.connect(cx, false);
            harness.fake.relist(Ok(rows()));

            harness.connect(cx, true);

            assert_eq!((harness.load(cx), harness.rows(cx)), (ListLoad::Ready, 1));
        }

        #[gpui::test]
        fn repeating_current_state_does_not_relist(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));

            harness.connect(cx, true);
            harness.connect(cx, true);

            assert_eq!(harness.fake.list_calls(), 1);
        }

        #[gpui::test]
        fn listing_in_flight_when_connection_drops_is_discarded(cx: &mut TestAppContext) {
            let fake = ScriptedCollections::listing(Ok(rows()));
            let release_first = fake.hold_next_listing();
            let harness = Harness::open_over(cx, fake, metadata(), no_links(), false);
            harness.fake.relist(Err(CollectionFailure::NotConnected));
            harness.connect(cx, false);

            release_first.send(()).unwrap();
            harness.settle(cx);

            assert_eq!(
                (
                    matches!(harness.load(cx), ListLoad::Unavailable(_)),
                    harness.rows(cx)
                ),
                (true, 0)
            );
        }
    }

    mod save {
        use super::*;

        #[gpui::test]
        fn edit_submits_update_of_edited_item(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Ok(saved(SAVED_ID)));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(
                harness.fake.writes(),
                [Write::Update(
                    CollectionItemId::new(SAVED_ID),
                    values(SAVED_ID)
                )]
            );
        }

        #[gpui::test]
        fn create_submits_form_values(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(Vec::new()));
            harness.fake.save_as(Ok(saved(DEFAULT_NAME)));
            harness.open_create_form(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.fake.writes(), [Write::Create(values(DEFAULT_NAME))]);
        }

        #[gpui::test]
        fn form_stays_open_while_write_in_flight(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Ok(saved(SAVED_ID)));
            let _held = harness.fake.hold_next_call();
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert!(harness.form_open(cx));
        }

        #[gpui::test]
        fn landed_write_closes_form(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Ok(saved(SAVED_ID)));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert!(!harness.form_open(cx));
        }

        #[gpui::test]
        fn landed_write_replaces_row(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Ok(saved("Alerts channel")));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.row_title(cx).as_deref(), Some("Alerts channel"));
        }

        #[gpui::test]
        fn created_item_emits_created(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(Vec::new()));
            harness.fake.save_as(Ok(saved(DEFAULT_NAME)));
            harness.open_create_form(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.emitted(cx), [Emitted::Created]);
        }

        #[gpui::test]
        fn edited_item_emits_nothing(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Ok(saved(SAVED_ID)));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.emitted(cx), []);
        }

        #[gpui::test]
        fn refused_create_emits_nothing(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(Vec::new()));
            harness.open_create_form(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.emitted(cx), []);
        }

        #[gpui::test]
        fn refused_write_keeps_form_open_with_error_toast(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!((harness.form_open(cx), harness.error_toasts(cx)), (true, 1));
        }

        #[gpui::test]
        fn field_rejection_shows_on_field_instead_of_toast(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Err(field_rejection(URL)));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!((harness.form_open(cx), harness.error_toasts(cx)), (true, 0));
        }

        #[gpui::test]
        fn rejection_of_undeclared_field_toasts(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.save_as(Err(field_rejection("channel")));
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.error_toasts(cx), 1);
        }

        #[gpui::test]
        fn second_submit_while_one_runs_writes_once(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            let _held = harness.fake.hold_next_call();
            harness.edit_saved(cx);

            harness.submit(cx);
            harness.submit(cx);
            harness.settle(cx);

            assert_eq!(harness.fake.writes().len(), 1);
        }
    }

    mod row_operation {
        use super::*;

        #[gpui::test]
        fn runs_on_saved_item_in_active_language(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            cx.update(|cx| {
                forge_ui_base::seed_presentation(cx);
                cx.global_mut::<forge_ui_base::LocaleState>().language = Language::Uk;
            });

            harness.run_on_row(cx);
            harness.settle(cx);

            assert_eq!(
                harness.fake.operations(),
                [RanOperation {
                    operation: TEST_POST.to_owned(),
                    subject: CollectionSubject::Saved(CollectionItemId::new(SAVED_ID)),
                    language: NamesLanguage::Uk,
                }]
            );
        }

        #[gpui::test]
        fn success_toasts_outcome_text(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));

            harness.run_on_row(cx);
            harness.settle(cx);

            assert_eq!(harness.success_toasts(cx), [OPERATION_DONE]);
        }

        #[gpui::test]
        fn failure_toasts_error(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.operate_as(Err(CollectionFailure::RateLimited));

            harness.run_on_row(cx);
            harness.settle(cx);

            assert_eq!(harness.error_toasts(cx), 1);
        }

        #[rstest]
        #[case::succeeded(Ok(VerbatimText::new(OPERATION_DONE).into()))]
        #[case::failed(Err(CollectionFailure::Transport))]
        fn settled_run_emits_operation_ran(#[case] outcome: CollectionOutcome<UserText>) {
            in_test_app(move |cx| {
                let harness = Harness::open(cx, Ok(rows()));
                harness.fake.operate_as(outcome);

                harness.run_on_row(cx);
                harness.settle(cx);

                assert_eq!(harness.emitted(cx), [Emitted::OperationRan]);
            });
        }

        #[gpui::test]
        fn run_in_flight_emits_nothing(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            let _held = harness.fake.hold_next_call();

            harness.run_on_row(cx);
            harness.settle(cx);

            assert_eq!(harness.emitted(cx), []);
        }
    }

    mod draft_operation {
        use super::*;

        #[gpui::test]
        fn runs_on_values_of_new_item(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(Vec::new()));
            harness.open_create_form(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(
                harness
                    .fake
                    .operations()
                    .into_iter()
                    .map(|ran| ran.subject)
                    .collect::<Vec<_>>(),
                [CollectionSubject::Draft {
                    editing: None,
                    values: values(DEFAULT_NAME),
                }]
            );
        }

        #[gpui::test]
        fn runs_on_values_of_edited_item(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(
                harness
                    .fake
                    .operations()
                    .into_iter()
                    .map(|ran| ran.subject)
                    .collect::<Vec<_>>(),
                [CollectionSubject::Draft {
                    editing: Some(CollectionItemId::new(SAVED_ID)),
                    values: values(SAVED_ID),
                }]
            );
        }

        #[gpui::test]
        fn invalid_form_runs_nothing(cx: &mut TestAppContext) {
            let harness =
                Harness::open_with(cx, metadata_with(None), Ok(Vec::new()), no_links(), true);
            harness.open_create_form(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(harness.fake.operations(), []);
        }

        #[gpui::test]
        fn form_shows_operation_running_while_in_flight(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            let _held = harness.fake.hold_next_call();
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(
                harness.running_draft_operation(cx).as_deref(),
                Some(TEST_POST)
            );
        }

        #[gpui::test]
        fn settled_run_clears_running_operation(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(harness.running_draft_operation(cx), None);
        }

        #[gpui::test]
        fn second_run_while_one_runs_sends_once(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            let _held = harness.fake.hold_next_call();
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(harness.fake.operations().len(), 1);
        }

        #[gpui::test]
        fn field_rejection_shows_on_field_instead_of_toast(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.operate_as(Err(field_rejection(URL)));
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert_eq!(harness.error_toasts(cx), 0);
        }

        #[gpui::test]
        fn failure_keeps_form_open(cx: &mut TestAppContext) {
            let harness = Harness::open(cx, Ok(rows()));
            harness.fake.operate_as(Err(CollectionFailure::Transport));
            harness.edit_saved(cx);

            harness.run_on_draft(cx);
            harness.settle(cx);

            assert!(harness.form_open(cx));
        }

        #[rstest]
        #[case::saved_only(CollectionOperationScope::Saved, false)]
        #[case::draft_only(CollectionOperationScope::Draft, true)]
        #[case::saved_and_draft(CollectionOperationScope::SavedAndDraft, true)]
        fn form_offers_operation_by_scope(
            #[case] scope: CollectionOperationScope,
            #[case] offered: bool,
        ) {
            in_test_app(move |cx| {
                let metadata = CollectionMetadata {
                    operations: vec![operation(scope)],
                    ..metadata()
                };
                let harness = Harness::open_with(cx, metadata, Ok(rows()), no_links(), true);

                let shown = harness
                    .manager
                    .read_with(cx, |manager, _| manager.draft_operations().next().is_some());

                assert_eq!(shown, offered);
            });
        }
    }

    mod linked_actions {
        use super::*;

        fn tracking() -> CollectionMetadata {
            CollectionMetadata {
                item_choices: Some(OptionListId::new(WEBHOOK_NAMES)),
                ..metadata()
            }
        }

        fn actions_listing(
            listing: fn() -> Result<Vec<forge_types::Action>, StorageError>,
        ) -> Arc<dyn ActionRepo> {
            let mut actions = MockActionRepo::new();
            actions.expect_list().returning(listing);
            Arc::new(actions)
        }

        #[gpui::test]
        fn rows_show_actions_picking_them(cx: &mut TestAppContext) {
            let links = links_over(
                actions_listing(|| Ok(vec![action_picking("Announce", &[SAVED_ID])])),
                picking_registry(WEBHOOK_NAMES),
            );

            let harness = Harness::open_with(cx, tracking(), Ok(rows()), links, true);

            assert_eq!(harness.linked(cx), ["Announce"]);
        }

        #[gpui::test]
        fn unreadable_actions_fail_listing(cx: &mut TestAppContext) {
            let links = links_over(
                actions_listing(|| {
                    Err(StorageError::Connection {
                        reason: "locked".to_owned(),
                    })
                }),
                picking_registry(WEBHOOK_NAMES),
            );

            let harness = Harness::open_with(cx, tracking(), Ok(rows()), links, true);

            assert!(matches!(harness.load(cx), ListLoad::Failed(_)));
        }

        #[gpui::test]
        fn collection_without_item_choices_lists_without_reading_actions(cx: &mut TestAppContext) {
            let links = links_over(Arc::new(MockActionRepo::new()), SubActionRegistry::new());

            let harness = Harness::open_with(cx, metadata(), Ok(rows()), links, true);

            assert_eq!(harness.load(cx), ListLoad::Ready);
        }
    }

    mod declared_texts {
        use super::*;

        fn subtitle(cx: &mut TestAppContext, texts: Option<CollectionTexts>) -> String {
            let metadata = CollectionMetadata {
                texts,
                ..metadata()
            };
            let harness = Harness::open_with(cx, metadata, Ok(Vec::new()), no_links(), true);
            harness.open_create_form(cx);
            let form = harness.form(cx).expect("the create form is open");
            harness
                .manager
                .update(cx, |manager, cx| manager.form_subtitle(&form, cx))
        }

        #[gpui::test]
        fn create_form_titles_with_declared_text(cx: &mut TestAppContext) {
            assert_eq!(subtitle(cx, Some(texts())), "New binding");
        }

        #[gpui::test]
        fn create_form_titles_with_kit_text_when_none_declared(cx: &mut TestAppContext) {
            let shown = subtitle(cx, None);

            assert_eq!(shown, tr!("collection_form_creating"));
        }
    }
}
