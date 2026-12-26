use std::collections::HashSet;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, ModalSize, Spacing,
    design_rems, fmt_display_relative, ghost_button, modal, overlay, spacing, tr,
};
use forge_storage::{
    ChatAuthorKey, ChatAuthorPage, ChatAuthorTally, ChatHistoryCursor, ChatHistoryRepo,
};
use forge_types::PlatformId;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, IntoElement, ListAlignment,
    ListScrollEvent, ListSizingBehavior, ListState, Pixels, Rems, Render, Rgba, SharedString,
    Subscription, Task, Window, div, list, prelude::*, px,
};

use super::log_export::body_export_text;
use crate::chat_author::AuthorKey;
use crate::chat_feed::{ChatFeed, ChatMessage};
use crate::chat_viewer_messages::{ViewerMessages, stored_author};
use forge_ui_base::platform_display_name;

const HISTORY_PAGE_SIZE: usize = 100;
const HISTORY_PREFETCH_ROWS: usize = 25;
const HISTORY_MAX_H: Rems = design_rems(420.0);
const HISTORY_LIST_OVERDRAW: Pixels = px(420.0);
const PENDING_ROW_TEXT: &str = "...";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryState {
    Loading,
    Failed,
    Loaded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ListedRows {
    unsaved: usize,
    total: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowChange {
    Same,
    NewestAdded(usize),
    Rebuilt,
}

fn row_change(before: ListedRows, after: ListedRows) -> RowChange {
    if before == after {
        return RowChange::Same;
    }
    let added_unsaved = after.unsaved.checked_sub(before.unsaved);
    let added_total = after.total.checked_sub(before.total);
    match (added_unsaved, added_total) {
        (Some(added), Some(total_added)) if added == total_added && before.total > 0 => {
            RowChange::NewestAdded(added)
        }
        _ => RowChange::Rebuilt,
    }
}

fn history_row<'a>(
    ix: usize,
    unsaved: &'a [ChatMessage],
    stored: &'a [ChatMessage],
) -> Option<&'a ChatMessage> {
    match unsaved.len().checked_sub(ix + 1) {
        Some(oldest_first_ix) => unsaved.get(oldest_first_ix),
        None => stored.get(ix - unsaved.len()),
    }
}

fn settled_tally(tally: ChatAuthorTally, loaded: usize, exhausted: bool) -> ChatAuthorTally {
    if exhausted {
        ChatAuthorTally {
            messages: loaded as u64,
            ..tally
        }
    } else {
        tally
    }
}

pub(crate) struct ViewerHistoryDismissed;

pub(crate) struct ViewerHistory {
    feed: Entity<ChatFeed>,
    messages: Entity<ViewerMessages>,
    repo: Arc<dyn ChatHistoryRepo>,
    rt_handle: tokio::runtime::Handle,
    viewer_name: SharedString,
    key: AuthorKey,
    state: HistoryState,
    stored: Vec<ChatMessage>,
    older: Option<ChatHistoryCursor>,
    older_failed: bool,
    full_tally: Option<ChatAuthorTally>,
    moderated: HashSet<SharedString>,
    list_state: ListState,
    listed: ListedRows,
    visible_end: usize,
    _load: Option<Task<()>>,
    _feed_obs: Subscription,
    _messages_obs: Subscription,
}

impl EventEmitter<ViewerHistoryDismissed> for ViewerHistory {}

fn moderated_ids_by(feed: &ChatFeed, key: &AuthorKey) -> HashSet<SharedString> {
    feed.messages()
        .iter()
        .filter(|message| {
            message.moderated
                && !message.id.is_empty()
                && message.author_key().as_ref() == Some(key)
        })
        .map(|message| message.id.clone())
        .collect()
}

impl ViewerHistory {
    pub(crate) fn platform(&self) -> PlatformId {
        self.key.platform
    }

    pub(crate) fn new(
        key: AuthorKey,
        feed: Entity<ChatFeed>,
        messages: Entity<ViewerMessages>,
        repo: Arc<dyn ChatHistoryRepo>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let feed_obs = cx.observe(&feed, |this, _feed, cx| this.remark_moderated(cx));
        let messages_obs = cx.observe(&messages, |this, _messages, cx| {
            this.sync_rows(cx);
            cx.notify();
        });
        let list_state = ListState::new(0, ListAlignment::Top, HISTORY_LIST_OVERDRAW);
        list_state.set_scroll_handler(cx.listener(|this, event: &ListScrollEvent, _, cx| {
            this.on_scrolled(event.visible_range.end, cx);
        }));
        let moderated = moderated_ids_by(feed.read(cx), &key);
        let mut history = Self {
            feed,
            messages,
            repo,
            rt_handle,
            viewer_name: SharedString::default(),
            key,
            state: HistoryState::Loading,
            stored: Vec::new(),
            older: None,
            older_failed: false,
            full_tally: None,
            moderated,
            list_state,
            listed: ListedRows::default(),
            visible_end: 0,
            _load: None,
            _feed_obs: feed_obs,
            _messages_obs: messages_obs,
        };
        match stored_author(&history.key) {
            Some(query) => history.spawn_load(query, None, cx),
            None => {
                history.state = HistoryState::Loaded;
                history.sync_rows(cx);
            }
        }
        history
    }

    #[must_use]
    pub(crate) fn titled(mut self, viewer_name: impl Into<SharedString>) -> Self {
        self.viewer_name = viewer_name.into();
        self
    }

    fn spawn_load(
        &mut self,
        query: ChatAuthorKey,
        older_than: Option<ChatHistoryCursor>,
        cx: &mut Context<Self>,
    ) {
        let repo = Arc::clone(&self.repo);
        let reply = forge_ui_base::on_runtime(&self.rt_handle, async move {
            repo.author_page(&query, older_than, HISTORY_PAGE_SIZE)
                .await
        });
        self._load = Some(cx.spawn(async move |this, cx| {
            let page = match reply.await {
                Ok(Ok(page)) => Some(page),
                Ok(Err(err)) => {
                    tracing::warn!(error = %err, "viewer history load failed");
                    None
                }
                Err(_) => None,
            };
            this.update(cx, |this, cx| this.apply_page(page, cx)).ok();
        }));
    }

    fn apply_page(&mut self, page: Option<ChatAuthorPage>, cx: &mut Context<Self>) {
        self._load = None;
        let first_page = self.state == HistoryState::Loading;
        let Some(page) = page else {
            if first_page {
                self.state = HistoryState::Failed;
            } else {
                self.older_failed = true;
                self.publish_tally(false, cx);
                self.sync_rows(cx);
            }
            cx.notify();
            return;
        };
        self.older_failed = false;
        self.stored
            .extend(page.rows.iter().map(ChatMessage::from_row));
        self.older = page.older;
        self.state = HistoryState::Loaded;
        if first_page {
            self.full_tally = Some(page.tally);
        }
        self.publish_tally(first_page, cx);
        self.sync_rows(cx);
        self.load_more_if_near(cx);
        cx.notify();
    }

    fn publish_tally(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(full) = self.full_tally else {
            return;
        };
        let key = self.key.clone();
        let settled = settled_tally(
            full,
            self.stored.len(),
            self.older.is_none() || self.older_failed,
        );
        if force || self.messages.read(cx).stored_tally(&key) != Some(settled) {
            let feed = self.feed.clone();
            self.messages.update(cx, |messages, cx| {
                messages.adopt(&key, settled, feed.read(cx));
                cx.notify();
            });
        }
    }

    fn retry_older(&mut self, cx: &mut Context<Self>) {
        if !self.older_failed || self._load.is_some() {
            return;
        }
        let Some(query) = stored_author(&self.key) else {
            return;
        };
        self.older_failed = false;
        self.spawn_load(query, self.older, cx);
        cx.notify();
    }

    fn retry_first_page(&mut self, cx: &mut Context<Self>) {
        if self.state != HistoryState::Failed || self._load.is_some() {
            return;
        }
        let Some(query) = stored_author(&self.key) else {
            return;
        };
        self.state = HistoryState::Loading;
        self.spawn_load(query, None, cx);
        cx.notify();
    }

    fn on_scrolled(&mut self, visible_end: usize, cx: &mut Context<Self>) {
        self.visible_end = visible_end;
        self.load_more_if_near(cx);
    }

    fn wants_more(&self) -> bool {
        self.state == HistoryState::Loaded
            && self._load.is_none()
            && self.older.is_some()
            && !self.older_failed
            && self.visible_end + HISTORY_PREFETCH_ROWS >= self.listed.unsaved + self.stored.len()
    }

    fn load_more_if_near(&mut self, cx: &mut Context<Self>) {
        if !self.wants_more() {
            return;
        }
        if let Some(query) = stored_author(&self.key) {
            self.spawn_load(query, self.older, cx);
        }
    }

    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        if self.state != HistoryState::Loaded {
            return;
        }
        let messages = self.messages.read(cx);
        let next = ListedRows {
            unsaved: messages.unsaved(&self.key).len(),
            total: usize::try_from(messages.count(&self.key)).unwrap_or(usize::MAX),
        };
        match row_change(self.listed, next) {
            RowChange::Same => {}
            RowChange::NewestAdded(added) => self.list_state.splice(0..0, added),
            RowChange::Rebuilt => self.list_state.reset(next.total),
        }
        self.listed = next;
    }

    fn remark_moderated(&mut self, cx: &mut Context<Self>) {
        let moderated = moderated_ids_by(self.feed.read(cx), &self.key);
        if moderated != self.moderated {
            self.moderated = moderated;
            cx.notify();
        }
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        cx.emit(ViewerHistoryDismissed);
    }

    fn render_note(text: impl Into<SharedString>, color: Rgba, cx: &App) -> AnyElement {
        div()
            .font_family(cx.body_family())
            .text_size(FONT_XS)
            .text_color(color)
            .child(text.into())
            .into_any_element()
    }

    fn render_row(
        stamp: impl Into<SharedString>,
        body: impl Into<SharedString>,
        text_color: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .pb(spacing(Spacing::Xs, density))
            .flex()
            .items_start()
            .gap(spacing(Spacing::Xs, density))
            .child(
                div()
                    .flex_none()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(stamp.into()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(text_color)
                    .child(body.into()),
            )
            .into_any_element()
    }

    fn render_list_row(&self, ix: usize, cx: &Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let density = cx.density();
        let unsaved = self.messages.read(cx).unsaved(&self.key);
        match history_row(ix, unsaved, &self.stored) {
            Some(message) => {
                let dimmed = message.moderated || self.moderated.contains(&message.id);
                let text_color = if dimmed {
                    palette.text_faint
                } else {
                    palette.text_primary
                };
                Self::render_row(
                    fmt_display_relative(Some(message.received_at)),
                    body_export_text(&message.body),
                    text_color,
                    &palette,
                    density,
                    cx,
                )
            }
            None => Self::render_row(
                PENDING_ROW_TEXT,
                PENDING_ROW_TEXT,
                palette.text_faint,
                &palette,
                density,
                cx,
            ),
        }
    }

    fn render_older_failed(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        div()
            .w_full()
            .flex_none()
            .pt(spacing(Spacing::Xs, density))
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(Self::render_note(
                tr!("chat_drawer_history_older_failed"),
                palette.danger,
                cx,
            ))
            .child(
                ghost_button(tr!("chat_drawer_history_retry"), palette).on_click(
                    "chat-viewer-history-retry",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.retry_older(cx)),
                ),
            )
            .into_any_element()
    }

    fn render_body(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        match self.state {
            HistoryState::Loading => {
                Self::render_note(tr!("chat_drawer_history_loading"), palette.text_faint, cx)
            }
            HistoryState::Failed => div()
                .w_full()
                .flex()
                .items_center()
                .gap(spacing(Spacing::Xs, cx.density()))
                .child(Self::render_note(
                    tr!("chat_drawer_history_failed"),
                    palette.danger,
                    cx,
                ))
                .child(
                    ghost_button(tr!("chat_drawer_history_retry"), palette).on_click(
                        "chat-viewer-history-first-page-retry",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.retry_first_page(cx)),
                    ),
                )
                .into_any_element(),
            HistoryState::Loaded if self.listed.total == 0 => {
                Self::render_note(tr!("chat_drawer_history_empty"), palette.text_faint, cx)
            }
            HistoryState::Loaded => div()
                .w_full()
                .flex()
                .flex_col()
                .max_h(HISTORY_MAX_H)
                .min_h_0()
                .child(
                    list(
                        self.list_state.clone(),
                        cx.processor(|this, ix, _window, cx| this.render_list_row(ix, cx)),
                    )
                    .with_sizing_behavior(ListSizingBehavior::Infer)
                    .w_full()
                    .flex_grow_1()
                    .min_h(px(0.0)),
                )
                .when(self.older_failed, |column| {
                    column.child(self.render_older_failed(palette, cx))
                })
                .into_any_element(),
        }
    }
}

impl Render for ViewerHistory {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let card = modal(
            self.viewer_name.clone(),
            self.render_body(&palette, cx),
            &palette,
        )
        .size(ModalSize::Md)
        .body_scrolls_itself()
        .header_icon(Icon::History, palette.brand)
        .subtitle(platform_display_name(self.key.platform))
        .on_close(
            "chat-viewer-history-close",
            cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx)),
        );
        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(overlay(card, &palette).on_dismiss(
                "chat-viewer-history-scrim",
                move |_window, cx| {
                    view.update(cx, |this, cx| this.dismiss(cx));
                },
            ))
            .into_any_element()
    }
}
