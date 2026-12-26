mod editor;
mod filter_bar;
mod inspect;
mod table;

use crate::globals::{Global, Globals, GlobalsFilter};
use editor::{EditorMode, GlobalDraft, GlobalEditor, GlobalEditorEvent};
use forge_bus::EventBus;
use forge_components::design_rems;
use forge_components::{
    ActivePresentation, BreadcrumbCrumb, Confirm, FONT_XS, InlineEdit, InlineEditEvent, InputEvent,
    PushToast, SearchState, TextInput, ToastKind, drive_overlay_focus, focus_inside_modal,
    inline_edit, page_frame, tr,
};
use forge_storage::{GlobalEntry, GlobalTransit, GlobalsExport, GlobalsRepo};
use forge_types::VariantKind;
use forge_ui_base::DesktopError;
use forge_ui_base::RepoFailure;
use forge_ui_base::{KeyedSnapshotWriters, Loadable, WriteOutcome};
use forge_ui_base::{ListCursor, ListStep, NavigableList};
use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, ScrollStrategy, SharedString, Subscription, Task,
    UniformListScrollHandle, Window, div,
};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

const ROW_DOT: gpui::Rems = design_rems(6.0);
const VALUE_ICON: gpui::Rems = design_rems(11.0);
const ACTION_HOVER_ALPHA: f32 = 0.14;

struct RenameState {
    original: SharedString,
    editor: Entity<InlineEdit>,
    _sub: Subscription,
}

pub struct GlobalsView {
    globals: Entity<Globals>,
    backend: Arc<dyn GlobalsRepo>,
    rt_handle: tokio::runtime::Handle,
    list_load: Loadable<()>,
    filter: GlobalsFilter,
    search: SearchState,
    visible: Vec<Global>,
    editor: Option<Entity<GlobalEditor>>,
    _editor_sub: Option<Subscription>,
    pending_delete: Confirm<SharedString>,
    inspecting: Option<inspect::InspectedGlobal>,
    renaming: Option<RenameState>,
    row_menu: Option<RowMenu>,
    menu_focus: FocusHandle,
    menu_focus_restore: Option<FocusHandle>,
    table_keys: ListCursor<SharedString>,
    table_scroll: UniformListScrollHandle,
    _globals_obs: Subscription,
    _search_sub: Subscription,
    reload_generation: forge_ui_base::Generation,
    persist_writers: KeyedSnapshotWriters<String>,
    persist_pending: HashMap<String, bool>,
    _runtime_writes: Option<Task<()>>,
}

struct RowMenu {
    name: SharedString,
    position: gpui::Point<gpui::Pixels>,
}

const GLOBAL_EVENT_PREFIX: &str = "global.";

impl GlobalsView {
    pub fn new(
        globals: Entity<Globals>,
        backend: Arc<dyn GlobalsRepo>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = SearchState::new(cx, tr!("globals_search_placeholder"));

        let persist_writers = KeyedSnapshotWriters::new(&rt_handle);
        let globals_obs = cx.observe(&globals, Self::on_globals_changed);
        let search_sub = cx.subscribe(search.field(), Self::on_search_event);

        let view = Self {
            globals,
            backend,
            rt_handle,
            list_load: Loadable::Loading,
            filter: GlobalsFilter::default(),
            search,
            visible: Vec::new(),
            editor: None,
            _editor_sub: None,
            pending_delete: Confirm::default(),
            inspecting: None,
            renaming: None,
            row_menu: None,
            menu_focus: cx.focus_handle(),
            menu_focus_restore: None,
            table_keys: ListCursor::new(cx),
            table_scroll: UniformListScrollHandle::new(),
            _globals_obs: globals_obs,
            _search_sub: search_sub,
            reload_generation: forge_ui_base::Generation::default(),
            persist_writers,
            persist_pending: HashMap::new(),
            _runtime_writes: None,
        };
        view.reload(cx);
        view
    }

    pub fn follow_runtime_writes(&mut self, bus: Arc<EventBus>, cx: &mut Context<Self>) {
        self._runtime_writes = Some(cx.spawn(async move |this, cx| {
            forge_ui_base::drain_events(&bus, cx, move |batch, cx| {
                if !batch
                    .iter()
                    .any(|event| event.kind.starts_with(GLOBAL_EVENT_PREFIX))
                {
                    return forge_ui_base::BridgeFlow::Continue;
                }
                match this.update(cx, |this, cx| this.reload(cx)) {
                    Ok(()) => forge_ui_base::BridgeFlow::Continue,
                    Err(_) => forge_ui_base::BridgeFlow::Stop,
                }
            })
            .await;
        }));
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_reload(
            async move { backend.list().await.map_err(RepoFailure::from) },
            cx,
        );
    }

    fn spawn_reload(
        &self,
        work: impl Future<Output = Result<Vec<GlobalEntry>, RepoFailure>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let ticket = self.reload_generation.next();
        forge_ui_base::run_async(
            &self.rt_handle,
            work,
            move |this, result, cx| match result {
                _ if !this.reload_generation.is_current(ticket) => {}
                Ok(entries) => this.apply_entries(entries, cx),
                Err(failure) => this.on_list_load_failed(failure, cx),
            },
            cx,
        );
    }

    fn spawn_write<T: Send + 'static>(
        &self,
        write: impl Future<Output = Result<T, RepoFailure>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        forge_ui_base::run_async(
            &self.rt_handle,
            write,
            |this, written, cx| this.on_write_settled(written.map(drop), cx),
            cx,
        );
    }

    fn on_write_settled(&mut self, written: Result<(), RepoFailure>, cx: &mut Context<Self>) {
        match written {
            Ok(()) => self.reload(cx),
            Err(failure) => self.on_repo_error(&failure, cx),
        }
    }

    fn apply_entries(&mut self, entries: Vec<GlobalEntry>, cx: &mut Context<Self>) {
        let rows: Vec<Global> = entries.iter().map(global_from_entry).collect();
        self.globals.update(cx, |g, cx| {
            g.set_all(rows);
            cx.notify();
        });
        self.list_load = Loadable::Loaded(());
        cx.notify();
    }

    fn on_list_load_failed(&mut self, failure: RepoFailure, cx: &mut Context<Self>) {
        if self.globals.read(cx).total() > 0 {
            self.on_repo_error(&failure, cx);
        }
        self.list_load = Loadable::Failed(failure);
        cx.notify();
    }

    fn retry_list_load(&mut self, cx: &mut Context<Self>) {
        self.list_load = Loadable::Loading;
        self.reload(cx);
        cx.notify();
    }

    fn on_repo_error(&mut self, failure: &RepoFailure, cx: &mut Context<Self>) {
        tracing::error!(error = %failure, "globals operation failed");
        let message = failure.text();
        cx.push_toast(
            ToastKind::Error,
            tr!("globals_toast_error", message = message.as_str()),
        );
        cx.notify();
    }

    fn on_globals_changed(&mut self, _g: Entity<Globals>, cx: &mut Context<Self>) {
        self.rebuild_visible(cx);
        cx.notify();
    }

    fn empty_caption_key(&self, cx: &App) -> &'static str {
        if self.filter == GlobalsFilter::All && self.globals.read(cx).entries().is_empty() {
            "globals_empty_none"
        } else {
            "globals_empty_caption"
        }
    }

    fn rebuild_visible(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<Global> = self
            .globals
            .read(cx)
            .entries()
            .iter()
            .filter(|g| self.filter.keeps(g))
            .filter(|g| self.search.matches(&g.name))
            .cloned()
            .collect();
        self.visible = rows;
    }

    fn on_search_event(
        &mut self,
        _f: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if self.search.on_changed(event) {
            self.rebuild_visible(cx);
            cx.notify();
        }
    }

    fn set_filter(&mut self, filter: GlobalsFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.rebuild_visible(cx);
        cx.notify();
    }

    fn toggle_persist(&mut self, name: SharedString, cx: &mut Context<Self>) {
        let key = name.to_string();
        let current = self.persist_pending.get(&key).copied().unwrap_or_else(|| {
            self.globals
                .read(cx)
                .entries()
                .iter()
                .any(|g| g.name == name && g.persisted)
        });
        let next = !current;
        self.persist_pending.insert(key.clone(), next);
        let backend = Arc::clone(&self.backend);
        let settled_key = key.clone();
        self.persist_writers.writer(key.clone()).write(
            async move {
                backend
                    .set_persisted(&key, next)
                    .await
                    .map(drop)
                    .map_err(RepoFailure::from)
            },
            move |this: &mut Self, outcome, cx| {
                this.on_persist_write_settled(&settled_key, outcome, cx)
            },
            cx,
        );
    }

    fn on_persist_write_settled(
        &mut self,
        key: &str,
        outcome: WriteOutcome,
        cx: &mut Context<Self>,
    ) {
        let written = match outcome {
            WriteOutcome::Superseded => return,
            WriteOutcome::Written => Ok(()),
            WriteOutcome::Failed(failure) => Err(failure),
        };
        self.persist_pending.remove(key);
        self.on_write_settled(written, cx);
    }

    fn request_delete(&mut self, name: SharedString, cx: &mut Context<Self>) {
        self.pending_delete.request(name);
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete.cancel();
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.pending_delete.take() else {
            return;
        };
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let key = name.to_string();
        let restore_backend = Arc::clone(&self.backend);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                backend.archive(&key).await.map_err(RepoFailure::from)?;
                backend.list().await.map_err(RepoFailure::from)
            },
            move |this, result, cx| match result {
                Ok(entries) => {
                    this.apply_entries(entries, cx);
                    this.raise_undo_toast(name, restore_backend, cx);
                }
                Err(failure) => this.on_repo_error(&failure, cx),
            },
            cx,
        );
    }

    fn raise_undo_toast(
        &self,
        name: SharedString,
        backend: Arc<dyn GlobalsRepo>,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        let message = tr!("globals_deleted_toast", name = name.as_ref());
        cx.push_undo_toast(message, move |_window, app: &mut App| {
            let backend = Arc::clone(&backend);
            let key = name.to_string();
            view.update(app, |this, cx| {
                this.spawn_write(
                    async move { backend.restore(&key).await.map_err(RepoFailure::from) },
                    cx,
                );
            });
        });
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let repo = Arc::clone(&self.backend);
        forge_ui_base::run_async(
            &self.rt_handle,
            export_globals_to_chosen_file(repo),
            |_this, result, cx| match result {
                Ok(None) => {}
                Ok(Some(path)) => {
                    let shown = path.display().to_string();
                    cx.push_toast(
                        ToastKind::Success,
                        tr!("globals_export_done", path = shown.as_str()),
                    );
                }
                Err(error) => {
                    tracing::warn!(error = %error, "globals export failed");
                    let shown = error.user_message();
                    cx.push_toast(
                        ToastKind::Error,
                        tr!("globals_export_failed", error = shown.as_str()),
                    );
                }
            },
            cx,
        );
    }

    fn start_rename(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let editor = inline_edit(name.to_string(), FONT_XS, window, cx);
        let sub = cx.subscribe(
            &editor,
            |this, _e, event: &InlineEditEvent, cx| match event {
                InlineEditEvent::Commit(next) => this.commit_rename(next.clone(), cx),
                InlineEditEvent::Cancel => this.cancel_rename(cx),
            },
        );
        self.renaming = Some(RenameState {
            original: name,
            editor,
            _sub: sub,
        });
        cx.notify();
    }

    fn commit_rename(&mut self, next: String, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        cx.notify();
        let old = rename.original.to_string();
        let next = next.trim().to_owned();
        if next.is_empty() || next == old {
            return;
        }
        if self.globals.read(cx).contains(&next) {
            cx.push_toast(
                ToastKind::Error,
                tr!("globals_rename_taken", name = next.as_str()),
            );
            return;
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_write(
            async move { backend.rename(&old, &next).await.map_err(RepoFailure::from) },
            cx,
        );
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        cx.notify();
    }

    fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let globals = self.globals.clone();
        let editor = cx.new(|cx| {
            GlobalEditor::new(
                EditorMode::Create,
                VariantKind::Int,
                false,
                None,
                globals,
                cx,
            )
        });
        focus_inside_modal(window, cx, |window, cx| {
            editor.update(cx, |e, cx| e.focus(window, cx))
        });
        self._editor_sub = Some(cx.subscribe(&editor, Self::on_editor_event));
        self.editor = Some(editor);
        cx.notify();
    }

    fn open_edit(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.table_keys.move_to(name.clone());
        let Some(global) = self
            .globals
            .read(cx)
            .entries()
            .iter()
            .find(|g| g.name == name)
            .cloned()
        else {
            return;
        };
        let kind = global.kind();
        let globals = self.globals.clone();
        let editor = cx.new(|cx| {
            GlobalEditor::new(
                EditorMode::Edit(name),
                kind,
                global.persisted,
                Some(&global),
                globals,
                cx,
            )
        });
        focus_inside_modal(window, cx, |window, cx| {
            editor.update(cx, |e, cx| e.focus(window, cx))
        });
        self._editor_sub = Some(cx.subscribe(&editor, Self::on_editor_event));
        self.editor = Some(editor);
        cx.notify();
    }

    fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self._editor_sub = None;
        cx.notify();
    }

    fn on_editor_event(
        &mut self,
        _editor: Entity<GlobalEditor>,
        event: &GlobalEditorEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            GlobalEditorEvent::Submit(draft) => self.persist_editor(draft, cx),
            GlobalEditorEvent::Cancel => self.cancel_editor(cx),
        }
    }

    fn persist_editor(&mut self, draft: &GlobalDraft, cx: &mut Context<Self>) {
        let name = draft.name.clone();
        let variant = draft.variant.clone();
        let persisted = draft.persisted;
        let rename_from = draft.rename_from.clone();
        if let Some(editor) = self.editor.as_ref() {
            editor.update(cx, |e, cx| {
                e.saving = true;
                e.error = None;
                cx.notify();
            });
        }
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let target = name.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                match rename_from {
                    Some(old) => {
                        backend
                            .rename_and_set(&old, &target, variant, persisted)
                            .await
                    }
                    None => backend.set(&target, variant, persisted).await,
                }
                .map_err(RepoFailure::from)?;
                backend.list().await.map_err(RepoFailure::from)
            },
            |this, result, cx| match result {
                Ok(entries) => {
                    this.apply_entries(entries, cx);
                    this.cancel_editor(cx);
                }
                Err(failure) => {
                    if let Some(editor) = this.editor.as_ref() {
                        editor.update(cx, |e, cx| {
                            e.saving = false;
                            e.error = Some(failure.text().into());
                            cx.notify();
                        });
                    }
                    cx.notify();
                }
            },
            cx,
        );
    }
}

impl NavigableList for GlobalsView {
    fn step_list(&mut self, step: ListStep, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            return;
        }
        let names = self.visible_names();
        if let Some(next) = self.table_keys.step(&names, None, step) {
            self.table_scroll
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn activate_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            return;
        }
        if let Some(name) = self.table_keys.activation_target(&self.visible_names()) {
            self.open_edit(name, window, cx);
        }
    }
}

impl Render for GlobalsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive_overlay_focus(
            self.row_menu.is_some(),
            &self.menu_focus,
            &mut self.menu_focus_restore,
            window,
            cx,
        );
        self.table_keys.claim_focus_once(window, cx);
        let palette = cx.palette();
        let density = cx.density();

        let stats = self.render_stats(&palette, cx);
        let filter_left = self.render_filter_left(&palette, density, cx);
        let filter_right = self.render_filter_right(&palette, density, cx);
        let table = self.render_table(&palette, density, cx);

        let frame = page_frame(
            vec![
                BreadcrumbCrumb::leaf(tr!("globals_breadcrumb_automation")),
                BreadcrumbCrumb::leaf(tr!("globals_breadcrumb_globals")),
            ],
            &palette,
        )
        .header_right(stats)
        .subheader_left(filter_left)
        .subheader_right(filter_right)
        .density(density)
        .body(table);

        let delete_overlay = self
            .pending_delete
            .get()
            .cloned()
            .map(|name| self.render_delete_confirm(name, &palette, cx));
        let editor_overlay = self.editor.clone();
        if let Some(inspected) = self.inspecting.as_mut() {
            inspected.paint(&palette);
        }
        let inspect_overlay = self
            .inspecting
            .as_ref()
            .map(|inspected| self.render_inspect(inspected, &palette, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .child(frame)
            .children(delete_overlay)
            .children(editor_overlay)
            .children(inspect_overlay)
            .children(self.render_row_context_menu(&palette, cx))
    }
}

async fn export_globals_to_chosen_file(
    repo: Arc<dyn GlobalsRepo>,
) -> Result<Option<PathBuf>, DesktopError> {
    let json = globals_export_json(repo.export_all().await?)?;
    let default_name = default_export_name(time::OffsetDateTime::now_utc());
    let filter = forge_ui_base::DialogFilter {
        name: "JSON".to_owned(),
        extensions: vec!["json"],
    };
    let Some(path) = forge_ui_base::save_file(Some(filter), Some(default_name)).await else {
        return Ok(None);
    };
    tokio::fs::write(&path, json).await?;
    Ok(Some(path))
}

fn globals_export_json(entries: Vec<GlobalTransit>) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&GlobalsExport::new(entries))
}

fn default_export_name(now: time::OffsetDateTime) -> String {
    format!("forge-globals-{}.json", now.unix_timestamp())
}

fn global_from_entry(entry: &GlobalEntry) -> Global {
    Global {
        name: entry.name.clone().into(),
        value: entry.value.clone(),
        persisted: entry.persisted,
        reads: entry.reads,
        writes: entry.writes,
        modified_at: entry.last_modified,
    }
}
