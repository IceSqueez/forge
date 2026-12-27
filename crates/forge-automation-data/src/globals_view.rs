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

#[cfg(test)]
mod tests {
    use super::editor::{json_seed, parse_json_variant, single_line_seed};
    use super::inspect::inspect_count;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_events::{EventSource, GlobalSet, ManualTestRun, TypedEvent};
    use forge_storage::MockGlobalsRepo;
    use forge_types::{ActionId, Variant};
    use gpui::TestAppContext;
    use time::OffsetDateTime;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        NullEventLogRepo, error_toasts, install_presentation, press_undo, pump, pump_until, runtime,
    };

    const SCORE: &str = "score";
    const LISTED: [&str; 3] = ["alpha", "beta", "gamma"];

    fn entry(name: &str) -> GlobalEntry {
        let now = OffsetDateTime::UNIX_EPOCH;
        GlobalEntry {
            name: name.to_owned(),
            value: Variant::Int(1),
            persisted: true,
            reads: 0,
            writes: 0,
            created_at: now,
            last_modified: now,
        }
    }

    struct Stored {
        rows: Arc<Mutex<Vec<GlobalEntry>>>,
        lists: Arc<AtomicUsize>,
    }

    fn stored_repo() -> (Stored, Arc<dyn GlobalsRepo>) {
        let stored = Stored {
            rows: Arc::new(Mutex::new(Vec::new())),
            lists: Arc::new(AtomicUsize::new(0)),
        };
        let (rows, lists) = (Arc::clone(&stored.rows), Arc::clone(&stored.lists));
        let mut repo = MockGlobalsRepo::new();
        repo.expect_list().returning(move || {
            lists.fetch_add(1, Ordering::SeqCst);
            Ok(rows.lock().unwrap().clone())
        });
        (stored, Arc::new(repo))
    }

    fn persist_recording_repo(
        rows: Vec<GlobalEntry>,
    ) -> (Arc<Mutex<Vec<bool>>>, Arc<dyn GlobalsRepo>) {
        let rows = Arc::new(Mutex::new(rows));
        let writes = Arc::new(Mutex::new(Vec::new()));
        let listed = Arc::clone(&rows);
        let mut repo = MockGlobalsRepo::new();
        repo.expect_list()
            .returning(move || Ok(listed.lock().unwrap().clone()));
        let recorded = Arc::clone(&writes);
        repo.expect_set_persisted()
            .returning(move |name, persisted| {
                recorded.lock().unwrap().push(persisted);
                for row in rows
                    .lock()
                    .unwrap()
                    .iter_mut()
                    .filter(|row| row.name == name)
                {
                    row.persisted = persisted;
                }
                Ok(true)
            });
        (writes, Arc::new(repo))
    }

    fn settle_persist(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        crate::test_support::settle_runtime_work(cx, rt);
    }

    fn toggle(view: &Entity<GlobalsView>, cx: &mut TestAppContext) {
        view.update(cx, |view, cx| view.toggle_persist(SCORE.into(), cx));
    }

    fn mount(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        repo: Arc<dyn GlobalsRepo>,
        bus: &Arc<EventBus>,
    ) -> (Entity<Globals>, Entity<GlobalsView>) {
        install_language(forge_storage::Language::En);
        install_presentation(cx);
        let globals = cx.new(|_| Globals::empty());
        let shared = globals.clone();
        let bus = Arc::clone(bus);
        let handle = rt.handle().clone();
        let view = cx.new(|cx| {
            let mut view = GlobalsView::new(shared, repo, handle, cx);
            view.follow_runtime_writes(bus, cx);
            view
        });
        pump_until(rt, || {
            cx.run_until_parked();
            view.read_with(cx, |view, _| !matches!(view.list_load, Loadable::Loading))
        });
        (globals, view)
    }

    fn publish(rt: &tokio::runtime::Runtime, bus: &EventBus, event: forge_events::Event) {
        rt.block_on(async { bus.publish(event) });
    }

    fn global_set() -> forge_events::Event {
        GlobalSet {
            key: SCORE.to_owned(),
            new_value: serde_json::json!(1),
            prev_value: serde_json::Value::Null,
            persisted: None,
            via: None,
        }
        .into_event(EventSource::Core, None)
    }

    fn shown(cx: &mut TestAppContext, globals: &Entity<Globals>, name: &str) -> bool {
        globals.read_with(cx, |globals, _| globals.contains(name))
    }

    fn errors(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| error_toasts(cx))
    }

    fn with_toasts(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
    }

    fn archiving_repo() -> (Arc<Mutex<Vec<GlobalEntry>>>, Arc<dyn GlobalsRepo>) {
        let rows = Arc::new(Mutex::new(vec![entry(SCORE)]));
        let shelf = Arc::new(Mutex::new(Vec::new()));
        let mut repo = MockGlobalsRepo::new();
        let listed = Arc::clone(&rows);
        repo.expect_list()
            .returning(move || Ok(listed.lock().unwrap().clone()));
        let (live, archived) = (Arc::clone(&rows), Arc::clone(&shelf));
        repo.expect_archive().returning(move |_| {
            archived.lock().unwrap().append(&mut live.lock().unwrap());
            Ok(true)
        });
        let live = Arc::clone(&rows);
        repo.expect_restore().returning(move |_| {
            live.lock().unwrap().append(&mut shelf.lock().unwrap());
            Ok(true)
        });
        (rows, Arc::new(repo))
    }

    fn refused() -> SharedString {
        "refused".into()
    }

    struct Hosting(Entity<GlobalsView>);

    impl Render for Hosting {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    struct ListRig {
        view: Entity<GlobalsView>,
        vcx: gpui::VisualTestContext,
        _rt: tokio::runtime::Runtime,
    }

    impl ListRig {
        fn mount(cx: &mut TestAppContext) -> Self {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (stored, repo) = stored_repo();
            stored.rows.lock().unwrap().extend(LISTED.map(entry));
            let (_globals, view) = mount(cx, &rt, repo, &bus);
            cx.update(forge_ui_base::register_key_bindings);
            let hosted = view.clone();
            let window = cx.add_window(|_, _| Hosting(hosted));
            let vcx = gpui::VisualTestContext::from_window(window.into(), cx);
            vcx.run_until_parked();
            Self { view, vcx, _rt: rt }
        }

        fn press(&mut self, keys: &str) {
            self.vcx.simulate_keystrokes(keys);
            self.vcx.run_until_parked();
        }

        fn search(&mut self, query: &str) {
            let changed = InputEvent::Changed(query.to_owned().into());
            self.view.update(&mut self.vcx, |view, cx| {
                let field = view.search.field().clone();
                view.on_search_event(field, &changed, cx);
            });
            self.vcx.run_until_parked();
        }

        fn open_and_close(&mut self, opening: Opening, name: &str) {
            self.view
                .update_in(&mut self.vcx, |view, window, cx| match opening {
                    Opening::Edit => view.open_edit(name.to_owned().into(), window, cx),
                    Opening::Inspect => {
                        let at = view.visible.iter().find(|g| g.name == name);
                        view.open_inspect(at.unwrap().clone(), cx);
                    }
                });
            self.vcx.run_until_parked();
            self.view.update(&mut self.vcx, |view, cx| match opening {
                Opening::Edit => view.cancel_editor(cx),
                Opening::Inspect => view.close_inspect(cx),
            });
            self.vcx.run_until_parked();
            self.vcx.update(|_, _| {});
            self.vcx.run_until_parked();
        }

        fn cursor(&self) -> Option<&'static str> {
            self.view.read_with(&self.vcx, |view, _| {
                LISTED
                    .into_iter()
                    .find(|name| view.table_keys.is_at(&SharedString::from(*name)))
            })
        }

        fn edited(&self) -> Option<String> {
            self.view.read_with(&self.vcx, |view, cx| {
                let editor = view.editor.as_ref()?.read(cx);
                match &editor.mode {
                    EditorMode::Edit(name) => Some(name.to_string()),
                    EditorMode::Create => None,
                }
            })
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Opening {
        Edit,
        Inspect,
    }

    mod export {
        use super::*;

        #[test]
        fn envelope_carries_every_global_under_format_version() {
            let json = globals_export_json(vec![GlobalTransit {
                name: "score".to_owned(),
                value: Variant::Int(3),
                persisted: true,
                last_modified: OffsetDateTime::UNIX_EPOCH,
                reads: 1,
                writes: 2,
            }])
            .unwrap();

            let parsed: GlobalsExport = serde_json::from_str(&json).unwrap();
            assert_eq!(
                (
                    parsed.format_version,
                    parsed
                        .globals
                        .iter()
                        .map(|global| (global.name.as_str(), &global.value))
                        .collect::<Vec<_>>()
                ),
                (
                    GlobalsExport::new(Vec::new()).format_version,
                    vec![("score", &Variant::Int(3))]
                )
            );
        }

        #[test]
        fn default_name_stamped_with_unix_second() {
            assert_eq!(
                default_export_name(OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()),
                "forge-globals-1700000000.json"
            );
        }
    }

    mod toggle_persist {
        use super::*;

        #[gpui::test]
        fn writes_in_click_order_when_store_answers_between(cx: &mut TestAppContext) {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (writes, repo) = persist_recording_repo(vec![entry(SCORE)]);
            let (_globals, view) = mount(cx, &rt, repo, &bus);

            for _ in 0..2 {
                toggle(&view, cx);
                settle_persist(cx, &rt);
            }

            assert_eq!(writes.lock().unwrap().clone(), vec![false, true]);
        }

        #[gpui::test]
        fn double_toggle_before_answer_returns_to_first_state(cx: &mut TestAppContext) {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (writes, repo) = persist_recording_repo(vec![entry(SCORE)]);
            let (_globals, view) = mount(cx, &rt, repo, &bus);

            toggle(&view, cx);
            toggle(&view, cx);
            settle_persist(cx, &rt);

            assert_eq!(writes.lock().unwrap().last().copied(), Some(true));
        }
    }

    mod persist_editor {
        use super::*;

        #[gpui::test]
        fn writes_rename_with_value_in_one_call(cx: &mut TestAppContext) {
            with_toasts(cx);
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let saved = Arc::new(Mutex::new(Vec::new()));
            let recorded = Arc::clone(&saved);
            let mut repo = MockGlobalsRepo::new();
            repo.expect_list().returning(|| Ok(Vec::new()));
            repo.expect_rename_and_set()
                .returning(move |old, new, value, persisted| {
                    recorded.lock().unwrap().push((
                        old.to_owned(),
                        new.to_owned(),
                        value,
                        persisted,
                    ));
                    Ok(())
                });
            let (_globals, view) = mount(cx, &rt, Arc::new(repo), &bus);

            view.update(cx, |view, cx| {
                view.persist_editor(
                    &GlobalDraft {
                        name: "total".to_owned(),
                        variant: Variant::Int(2),
                        persisted: true,
                        rename_from: Some(SCORE.to_owned()),
                    },
                    cx,
                );
            });
            pump_until(&rt, || {
                cx.run_until_parked();
                !saved.lock().unwrap().is_empty()
            });

            assert_eq!(
                saved.lock().unwrap().clone(),
                vec![(SCORE.to_owned(), "total".to_owned(), Variant::Int(2), true)]
            );
        }
    }

    mod runtime_writes {
        use super::*;

        #[gpui::test]
        fn global_write_refreshes_list(cx: &mut TestAppContext) {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (stored, repo) = stored_repo();
            let (globals, _view) = mount(cx, &rt, repo, &bus);

            stored.rows.lock().unwrap().push(entry(SCORE));
            publish(&rt, &bus, global_set());

            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });
        }

        #[gpui::test]
        fn ignores_non_global_events(cx: &mut TestAppContext) {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (stored, repo) = stored_repo();
            let (globals, _view) = mount(cx, &rt, repo, &bus);

            publish(
                &rt,
                &bus,
                ManualTestRun {
                    action_id: ActionId::new(),
                }
                .into_event(EventSource::Core, None),
            );
            pump(&rt);
            cx.run_until_parked();
            stored.rows.lock().unwrap().push(entry(SCORE));
            publish(&rt, &bus, global_set());
            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });

            assert_eq!(stored.lists.load(Ordering::SeqCst), 2);
        }
    }

    mod reload {
        use super::*;

        #[gpui::test]
        fn drops_older_result_landing_after_newer(cx: &mut TestAppContext) {
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (_stored, repo) = stored_repo();
            let (globals, view) = mount(cx, &rt, repo, &bus);
            let (older_tx, older_rx) = tokio::sync::oneshot::channel::<()>();
            let (newer_tx, newer_rx) = tokio::sync::oneshot::channel::<()>();
            let older_landed = Arc::new(AtomicUsize::new(0));
            let landed = Arc::clone(&older_landed);

            view.update(cx, |view, cx| {
                view.spawn_reload(
                    async move {
                        older_rx.await.map_err(RepoFailure::operation)?;
                        landed.store(1, Ordering::SeqCst);
                        Ok(vec![entry("older")])
                    },
                    cx,
                );
                view.spawn_reload(
                    async move {
                        newer_rx.await.map_err(RepoFailure::operation)?;
                        Ok(vec![entry("newer")])
                    },
                    cx,
                );
            });
            newer_tx.send(()).unwrap();
            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, "newer")
            });
            older_tx.send(()).unwrap();
            pump_until(&rt, || older_landed.load(Ordering::SeqCst) == 1);
            cx.run_until_parked();

            assert_eq!(
                (shown(cx, &globals, "newer"), shown(cx, &globals, "older")),
                (true, false)
            );
        }

        #[gpui::test]
        fn drops_stale_failure_without_toast(cx: &mut TestAppContext) {
            with_toasts(cx);
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (stored, repo) = stored_repo();
            let (globals, view) = mount(cx, &rt, repo, &bus);
            let (release_stale, stale_gate) = tokio::sync::oneshot::channel::<()>();
            let stale_landed = Arc::new(AtomicUsize::new(0));
            let landed = Arc::clone(&stale_landed);

            view.update(cx, |view, cx| {
                view.spawn_reload(
                    async move {
                        stale_gate.await.map_err(RepoFailure::operation)?;
                        landed.store(1, Ordering::SeqCst);
                        Err(RepoFailure::operation("disk gone"))
                    },
                    cx,
                );
                view.reload(cx);
            });
            stored.rows.lock().unwrap().push(entry(SCORE));
            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });
            release_stale.send(()).unwrap();
            pump_until(&rt, || stale_landed.load(Ordering::SeqCst) == 1);
            cx.run_until_parked();

            assert_eq!(errors(cx), 0);
        }
    }

    mod spawn_write {
        use super::*;

        #[gpui::test]
        fn toasts_failure_when_reload_in_flight(cx: &mut TestAppContext) {
            with_toasts(cx);
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (_stored, repo) = stored_repo();
            let (_globals, view) = mount(cx, &rt, repo, &bus);
            let (_held, reload_gate) = tokio::sync::oneshot::channel::<()>();

            view.update(cx, |view, cx| {
                view.spawn_reload(
                    async move {
                        reload_gate.await.map_err(RepoFailure::operation)?;
                        Ok(Vec::new())
                    },
                    cx,
                );
                view.spawn_write(
                    async { Err::<(), _>(RepoFailure::operation("disk gone")) },
                    cx,
                );
            });

            pump_until(&rt, || {
                cx.run_until_parked();
                errors(cx) == 1
            });
        }

        #[gpui::test]
        fn relists_after_success(cx: &mut TestAppContext) {
            with_toasts(cx);
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (stored, repo) = stored_repo();
            let (globals, view) = mount(cx, &rt, repo, &bus);
            let rows = Arc::clone(&stored.rows);

            view.update(cx, |view, cx| {
                view.spawn_write(
                    async move {
                        rows.lock().unwrap().push(entry(SCORE));
                        Ok(())
                    },
                    cx,
                );
            });

            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });
        }
    }

    mod delete {
        use super::*;

        #[gpui::test]
        fn undo_restores_global(cx: &mut TestAppContext) {
            with_toasts(cx);
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (_rows, repo) = archiving_repo();
            let (globals, view) = mount(cx, &rt, repo, &bus);
            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });

            view.update(cx, |view, cx| {
                view.request_delete(SCORE.into(), cx);
                view.confirm_delete(cx);
            });
            pump_until(&rt, || {
                cx.run_until_parked();
                !shown(cx, &globals, SCORE)
            });
            press_undo(cx);

            pump_until(&rt, || {
                cx.run_until_parked();
                shown(cx, &globals, SCORE)
            });
        }
    }

    mod empty_caption_key {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::none_stored_all(false, GlobalsFilter::All, "globals_empty_none")]
        #[case::none_stored_persisted(false, GlobalsFilter::Persisted, "globals_empty_caption")]
        #[case::none_stored_session(false, GlobalsFilter::Session, "globals_empty_caption")]
        #[case::stored_all(true, GlobalsFilter::All, "globals_empty_caption")]
        fn invites_first_variable_only_when_none_stored(
            #[case] stored: bool,
            #[case] filter: GlobalsFilter,
            #[case] expected: &str,
        ) {
            let mut cx = TestAppContext::single();
            let cx = &mut cx;
            let rt = runtime();
            let bus = EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            );
            let (rows, repo) = stored_repo();
            if stored {
                rows.rows.lock().unwrap().push(entry(SCORE));
            }
            let (_globals, view) = mount(cx, &rt, repo, &bus);

            view.update(cx, |view, cx| view.set_filter(filter, cx));

            assert_eq!(
                view.read_with(cx, |view, cx| view.empty_caption_key(cx)),
                expected
            );
        }
    }

    mod parse_json_variant {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::object_for_array("{\"a\": 1}", true)]
        #[case::array_for_object("[1]", false)]
        #[case::scalar("3", true)]
        #[case::null("null", false)]
        #[case::syntax_error("not json", true)]
        #[case::empty("", false)]
        fn refuses_text_with_given_reason(#[case] text: &str, #[case] want_array: bool) {
            assert_eq!(
                parse_json_variant(text, want_array, refused()),
                Err(refused())
            );
        }
    }

    mod json_seed {
        use super::*;
        use rstest::rstest;

        fn nested() -> Variant {
            Variant::Object(std::collections::BTreeMap::from([(
                "items".to_owned(),
                Variant::Array(vec![Variant::Int(1), Variant::Float(2.5)]),
            )]))
        }

        #[rstest]
        #[case::array(Variant::Array(vec![nested()]), true)]
        #[case::object(nested(), false)]
        fn round_trips_container(#[case] value: Variant, #[case] want_array: bool) {
            let seed = json_seed(&value).expect("a json seed");

            assert_eq!(parse_json_variant(&seed, want_array, refused()), Ok(value));
        }

        #[rstest]
        #[case::int(Variant::Int(1))]
        #[case::string(Variant::String("s".to_owned()))]
        fn returns_none_for_scalar(#[case] scalar: Variant) {
            assert_eq!(json_seed(&scalar), None);
        }
    }

    mod single_line_seed {
        use super::*;
        use rstest::rstest;

        #[test]
        fn round_trips_datetime() {
            let stored = time::macros::datetime!(2026-05-18 14:23:00.25 UTC);
            let seed = single_line_seed(&Variant::Datetime(stored)).expect("a seed");

            assert_eq!(forge_types::datetime_from_text(&seed), Some(stored));
        }

        #[rstest]
        #[case::huge(1e300)]
        #[case::negative_fraction(-0.1)]
        #[case::one(1.0)]
        #[case::min_positive(f64::MIN_POSITIVE)]
        fn round_trips_float(#[case] stored: f64) {
            let seed = single_line_seed(&Variant::Float(stored)).expect("a seed");

            assert_eq!(seed.parse::<f64>(), Ok(stored));
        }

        #[rstest]
        #[case::bool(Variant::Bool(true))]
        #[case::array(Variant::Array(vec![]))]
        fn returns_none_without_line_editor(#[case] value: Variant) {
            assert_eq!(single_line_seed(&value), None);
        }
    }

    mod inspect_count {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::array_items(
            Variant::Array(vec![Variant::Int(1), Variant::Int(2)]),
            ("globals_inspect_subtitle_items", 2)
        )]
        #[case::object_keys(
            Variant::Object(std::collections::BTreeMap::from([("k".to_owned(), Variant::Int(1))])),
            ("globals_inspect_subtitle_keys", 1)
        )]
        fn counts_children(#[case] value: Variant, #[case] expected: (&str, usize)) {
            assert_eq!(inspect_count(&value), expected);
        }
    }

    mod list_keys {
        use super::*;
        use rstest::rstest;

        #[gpui::test]
        fn row_menu_swallows_list_keys(cx: &mut TestAppContext) {
            let mut rig = ListRig::mount(cx);
            rig.press("down");
            rig.view.update(&mut rig.vcx, |view, cx| {
                view.open_row_menu(LISTED[1].into(), gpui::Point::default(), cx)
            });
            rig.vcx.run_until_parked();

            rig.press("down enter");

            assert_eq!(rig.cursor(), Some(LISTED[0]));
            assert_eq!(rig.edited(), None);
        }

        #[gpui::test]
        fn enter_opens_editor_on_cursor_row(cx: &mut TestAppContext) {
            let mut rig = ListRig::mount(cx);

            rig.press("down down down up enter");

            assert_eq!(rig.edited().as_deref(), Some(LISTED[1]));
        }

        #[gpui::test]
        fn inline_rename_silences_list_keys(cx: &mut TestAppContext) {
            let mut rig = ListRig::mount(cx);
            rig.press("down");
            rig.view.update_in(&mut rig.vcx, |view, window, cx| {
                view.start_rename(LISTED[2].into(), window, cx);
                view.step_list(ListStep::Next, cx);
                view.activate_list(window, cx);
            });
            rig.vcx.run_until_parked();

            assert_eq!(rig.cursor(), Some(LISTED[0]));
            assert_eq!(rig.edited(), None);
        }

        #[rstest]
        #[case::edit(Opening::Edit)]
        #[case::inspect(Opening::Inspect)]
        fn arrows_continue_from_row_its_button_opened(#[case] opening: Opening) {
            let mut cx = TestAppContext::single();
            let mut rig = ListRig::mount(&mut cx);
            rig.press("down");

            rig.open_and_close(opening, LISTED[1]);
            rig.press("down");

            assert_eq!(rig.cursor(), Some(LISTED[2]));
        }

        #[rstest]
        #[case::edit(Opening::Edit)]
        #[case::inspect(Opening::Inspect)]
        fn enter_reopens_row_after_its_button(#[case] opening: Opening) {
            let mut cx = TestAppContext::single();
            let mut rig = ListRig::mount(&mut cx);
            rig.press("down");

            rig.open_and_close(opening, LISTED[2]);
            rig.press("enter");

            assert_eq!(rig.edited().as_deref(), Some(LISTED[2]));
        }

        #[gpui::test]
        fn enter_opens_nothing_after_search_hides_cursor_row(cx: &mut TestAppContext) {
            let mut rig = ListRig::mount(cx);
            rig.press("down");

            rig.search(LISTED[2]);
            rig.press("enter");

            assert_eq!(rig.edited(), None);
        }

        #[gpui::test]
        fn down_lands_on_visible_row_after_search_hides_cursor_row(cx: &mut TestAppContext) {
            let mut rig = ListRig::mount(cx);
            rig.press("down");

            rig.search(LISTED[2]);
            rig.press("down");

            assert_eq!(rig.cursor(), Some(LISTED[2]));
        }
    }
}
