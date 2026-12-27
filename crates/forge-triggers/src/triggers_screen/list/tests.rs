use std::sync::{Arc, Mutex};

use gpui::{Modifiers, VisualTestContext, point};

use super::*;
use crate::test_support::{
    StubActions, error_toasts, lifecycle_switch, owned_triggers, press_undo, pump, pump_until,
    runtime, switch_lifecycle, test_backend, trigger_of,
};
use forge_components::{Density, Presentation, ThemeId};
use forge_integration_lifecycle::{LifecycleState, LifecycleStates};
use forge_storage::MockTriggerInstanceRepo;
use forge_types::TriggerInstance;
use std::sync::atomic::{AtomicBool, Ordering};

const TWITCH_CHAT: &str = "twitch.chat";

const LISTED: [&str; 3] = ["Alfa", "Alma", "Bravo"];

struct Hosting(Entity<TriggersRegistryView>);

impl Render for Hosting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

struct KeyedList {
    list: ListRig,
    vcx: VisualTestContext,
}

impl KeyedList {
    fn mount(cx: &mut gpui::TestAppContext) -> Self {
        let list = open_trigger_list(cx, LISTED.map(row_named).to_vec());
        cx.update(forge_ui_base::register_key_bindings);
        let hosted = list.host.clone();
        let window = cx.add_window(|_, _| Hosting(hosted));
        let vcx = VisualTestContext::from_window(window.into(), cx);
        let mut keyed = Self { list, vcx };
        keyed.settle();
        keyed
    }

    fn settle(&mut self) {
        self.list.settle(&mut self.vcx);
    }

    fn press(&mut self, keys: &str) {
        self.vcx.simulate_keystrokes(keys);
        self.settle();
    }

    fn search(&mut self, query: &str) {
        let changed = InputEvent::Changed(query.to_owned().into());
        self.list.entity.update(&mut self.vcx, |view, cx| {
            let field = view.search.field().clone();
            view.on_search_event(field, &changed, cx);
        });
        self.vcx.run_until_parked();
    }

    fn row_point(&mut self, position: usize) -> Point<Pixels> {
        let (bounds, row_height) = self.list.entity.read_with(&self.vcx, |view, _| {
            let scroll = view.list_scroll.0.borrow();
            let contents = scroll.last_item_size.unwrap().contents;
            let rows = view.visible.len() as f32;
            (scroll.base_handle.bounds(), contents.height / rows)
        });
        point(
            bounds.left() + px(60.0),
            bounds.top() + row_height * (position as f32 + 0.5),
        )
    }

    fn click_row(&mut self, position: usize) {
        let row = self.row_point(position);
        self.vcx.simulate_click(row, Modifiers::none());
        self.settle();
    }

    fn right_click_row(&mut self, position: usize) {
        let row = self.row_point(position);
        self.vcx
            .simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
        self.vcx
            .simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
        self.vcx.run_until_parked();
    }

    fn name_of(&self, id: Option<TriggerInstanceId>) -> Option<String> {
        self.list.entity.read_with(&self.vcx, |view, _| {
            id.and_then(|id| view.find(id).map(|row| row.name.clone()))
        })
    }

    fn cursor(&self) -> Option<String> {
        let at = self
            .list
            .entity
            .read_with(&self.vcx, |view, _| view.list_cursor);
        self.name_of(at)
    }

    fn selected(&self) -> Option<String> {
        let selected = self
            .list
            .entity
            .read_with(&self.vcx, |view, _| view.selected);
        self.name_of(selected)
    }
}

fn twitch() -> IntegrationId {
    IntegrationId::new("twitch")
}

fn twitch_in(state: LifecycleState) -> LifecycleStates {
    LifecycleStates::from([(twitch(), state)])
}

struct ListRig {
    host: Entity<TriggersRegistryView>,
    entity: Entity<TriggerList>,
    rows: Arc<std::sync::Mutex<Vec<TriggerInstance>>>,
    rt: tokio::runtime::Runtime,
}

fn open_trigger_list(cx: &mut gpui::TestAppContext, seeded: Vec<TriggerInstance>) -> ListRig {
    open_list_over(cx, seeded, None)
}

fn open_list_recording_writes(
    cx: &mut gpui::TestAppContext,
    seeded: Vec<TriggerInstance>,
    writes: Arc<std::sync::Mutex<Vec<bool>>>,
) -> ListRig {
    open_list_over(cx, seeded, Some(writes))
}

fn open_list_over(
    cx: &mut gpui::TestAppContext,
    seeded: Vec<TriggerInstance>,
    writes: Option<Arc<std::sync::Mutex<Vec<bool>>>>,
) -> ListRig {
    crate::test_support::install_language(forge_storage::Language::En);
    cx.update(|cx| {
        cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        cx.set_global(forge_components::Toasts::new());
    });
    let rt = runtime();
    let rows = Arc::new(std::sync::Mutex::new(seeded));
    let mut repo = MockTriggerInstanceRepo::new();
    let listed = Arc::clone(&rows);
    repo.expect_list_user_defined()
        .returning(move || Ok(listed.lock().unwrap().clone()));
    repo.expect_list_all().returning(|| Ok(Vec::new()));
    repo.expect_actions_by_instance()
        .returning(|| Ok(Default::default()));
    let found = Arc::clone(&rows);
    repo.expect_get().returning(move |id| {
        let found = found.lock().unwrap();
        Ok(found.iter().find(|row| row.id == id).cloned())
    });
    repo.expect_actions_using().returning(|_| Ok(Vec::new()));
    repo.expect_set_enabled()
        .returning(move |_, enabled| match &writes {
            Some(writes) => {
                writes.lock().unwrap().push(enabled);
                Ok(true)
            }
            None => Err(forge_storage::StorageError::Connection {
                reason: "database is locked".to_owned(),
            }),
        });
    let archived = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (live, shelf) = (Arc::clone(&rows), Arc::clone(&archived));
    repo.expect_archive().returning(move |id| {
        let mut live = live.lock().unwrap();
        let position = live.iter().position(|row| row.id == id).unwrap();
        shelf.lock().unwrap().push(live.remove(position));
        Ok(true)
    });
    let (live, shelf) = (Arc::clone(&rows), archived);
    repo.expect_restore().returning(move |_| {
        live.lock().unwrap().append(&mut shelf.lock().unwrap());
        Ok(true)
    });
    let (settings, _writes) = test_backend();
    let handle = rt.handle().clone();
    let host = cx.update(|cx| {
        cx.new(|cx| {
            TriggersRegistryView::new(
                Arc::new(repo),
                Arc::new(StubActions),
                Arc::new(forge_registry::TriggerRegistry::new()),
                settings.settings_repo(),
                handle,
                None,
                cx,
            )
        })
    });
    let entity = host.read_with(cx, |host, _| host.list.clone());
    pump_until(&rt, || {
        cx.run_until_parked();
        entity.read_with(cx, |list, _| !matches!(list.list_load, Loadable::Loading))
    });
    ListRig {
        host,
        entity,
        rows,
        rt,
    }
}

impl ListRig {
    fn settle(&self, cx: &mut gpui::TestAppContext) {
        cx.run_until_parked();
        pump(&self.rt);
        cx.run_until_parked();
    }

    fn names(&self, cx: &mut gpui::TestAppContext) -> Vec<String> {
        self.entity.read_with(cx, |view, _| {
            view.instances.iter().map(|row| row.name.clone()).collect()
        })
    }

    fn wait_for_names(&self, cx: &mut gpui::TestAppContext, expected: &[String]) {
        pump_until(&self.rt, || {
            cx.run_until_parked();
            self.names(cx) == expected
        });
    }

    fn errors(&self, cx: &mut gpui::TestAppContext) -> usize {
        cx.update(|cx| error_toasts(cx))
    }
}

fn row_named(name: &str) -> TriggerInstance {
    let mut instance = trigger_of(TWITCH_CHAT);
    instance.name = name.to_owned();
    instance
}

impl ListRig {
    fn fail_next_read(&self, cx: &mut gpui::TestAppContext) {
        self.entity.update(cx, |view, cx| {
            view.spawn_reload(async { Err(RepoFailure::localized("locked")) }, cx);
        });
        pump_until(&self.rt, || {
            cx.run_until_parked();
            self.entity
                .read_with(cx, |view, _| matches!(view.list_load, Loadable::Failed(_)))
        });
    }
}

#[derive(Default)]
struct BulkLog {
    enabled_writes: Mutex<Vec<(Vec<TriggerInstanceId>, bool)>>,
    archived: Mutex<Vec<TriggerInstanceId>>,
    restored: Mutex<Vec<TriggerInstanceId>>,
}

struct BulkSeed {
    name: &'static str,
    enabled: bool,
    used: bool,
    archive_fails: bool,
}

const fn seed(name: &'static str, enabled: bool, used: bool) -> BulkSeed {
    BulkSeed {
        name,
        enabled,
        used,
        archive_fails: false,
    }
}

struct BulkList {
    keyed: KeyedList,
    log: Arc<BulkLog>,
    ids: Vec<TriggerInstanceId>,
}

fn open_bulk_list(cx: &mut gpui::TestAppContext, seeds: &[BulkSeed]) -> BulkList {
    crate::test_support::install_language(forge_storage::Language::En);
    cx.update(|cx| {
        cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        cx.set_global(forge_components::Toasts::new());
    });
    let rt = runtime();
    let seeded: Vec<TriggerInstance> = seeds
        .iter()
        .map(|seed| {
            let mut row = row_named(seed.name);
            row.enabled = seed.enabled;
            row
        })
        .collect();
    let ids: Vec<TriggerInstanceId> = seeded.iter().map(|row| row.id).collect();
    let users: std::collections::HashMap<TriggerInstanceId, Vec<forge_types::ActionId>> = seeds
        .iter()
        .zip(&ids)
        .filter(|(seed, _)| seed.used)
        .map(|(_, id)| (*id, vec![forge_types::ActionId::new()]))
        .collect();
    let refused: Vec<TriggerInstanceId> = seeds
        .iter()
        .zip(&ids)
        .filter(|(seed, _)| seed.archive_fails)
        .map(|(_, id)| *id)
        .collect();
    let rows = Arc::new(Mutex::new(seeded));
    let shelf = Arc::new(Mutex::new(Vec::<TriggerInstance>::new()));
    let log = Arc::new(BulkLog::default());

    let mut repo = MockTriggerInstanceRepo::new();
    let listed = Arc::clone(&rows);
    repo.expect_list_user_defined()
        .returning(move || Ok(listed.lock().unwrap().clone()));
    repo.expect_list_all().returning(|| Ok(Vec::new()));
    repo.expect_actions_by_instance()
        .returning(move || Ok(users.clone()));
    let found = Arc::clone(&rows);
    repo.expect_get().returning(move |id| {
        let found = found.lock().unwrap();
        Ok(found.iter().find(|row| row.id == id).cloned())
    });
    repo.expect_actions_using().returning(|_| Ok(Vec::new()));
    let (written, recorded) = (Arc::clone(&rows), Arc::clone(&log));
    repo.expect_set_all_enabled()
        .returning(move |ids, enabled| {
            recorded
                .enabled_writes
                .lock()
                .unwrap()
                .push((ids.to_vec(), enabled));
            for row in written.lock().unwrap().iter_mut() {
                if ids.contains(&row.id) {
                    row.enabled = enabled;
                }
            }
            Ok(())
        });
    let (live, shelved, recorded) = (Arc::clone(&rows), Arc::clone(&shelf), Arc::clone(&log));
    repo.expect_archive().returning(move |id| {
        if refused.contains(&id) {
            return Err(forge_storage::StorageError::Connection {
                reason: "database is locked".to_owned(),
            });
        }
        recorded.archived.lock().unwrap().push(id);
        let mut live = live.lock().unwrap();
        let position = live.iter().position(|row| row.id == id).unwrap();
        shelved.lock().unwrap().push(live.remove(position));
        Ok(true)
    });
    let (live, recorded) = (Arc::clone(&rows), Arc::clone(&log));
    repo.expect_restore().returning(move |id| {
        recorded.restored.lock().unwrap().push(id);
        let mut shelf = shelf.lock().unwrap();
        let position = shelf.iter().position(|row| row.id == id).unwrap();
        live.lock().unwrap().push(shelf.remove(position));
        Ok(true)
    });

    let (settings, _writes) = test_backend();
    let handle = rt.handle().clone();
    let host = cx.update(|cx| {
        cx.new(|cx| {
            TriggersRegistryView::new(
                Arc::new(repo),
                Arc::new(StubActions),
                Arc::new(forge_registry::TriggerRegistry::new()),
                settings.settings_repo(),
                handle,
                None,
                cx,
            )
        })
    });
    let entity = host.read_with(cx, |host, _| host.list.clone());
    pump_until(&rt, || {
        cx.run_until_parked();
        entity.read_with(cx, |list, _| !matches!(list.list_load, Loadable::Loading))
    });
    let list = ListRig {
        host,
        entity,
        rows,
        rt,
    };
    BulkList {
        keyed: KeyedList::over(cx, list),
        log,
        ids,
    }
}

impl KeyedList {
    fn over(cx: &mut gpui::TestAppContext, list: ListRig) -> Self {
        cx.update(forge_ui_base::register_key_bindings);
        let hosted = list.host.clone();
        let window = cx.add_window(|_, _| Hosting(hosted));
        let vcx = VisualTestContext::from_window(window.into(), cx);
        let mut keyed = Self { list, vcx };
        keyed.settle();
        keyed
    }

    fn modified_click(&mut self, position: usize, modifiers: Modifiers) {
        let row = self.row_point(position);
        self.vcx.simulate_click(row, modifiers);
        self.settle();
    }

    fn secondary_click(&mut self, position: usize) {
        let secondary = self.vcx.update(|_, cx| Modifiers::secondary_key(cx));
        self.modified_click(position, secondary);
    }

    fn marked(&self) -> Vec<String> {
        let ids = self
            .list
            .entity
            .read_with(&self.vcx, |view, _| view.marked.ids().to_vec());
        ids.into_iter()
            .filter_map(|id| self.name_of(Some(id)))
            .collect()
    }

    fn painted(&mut self, selector: &'static str) -> bool {
        self.vcx.run_until_parked();
        self.vcx.debug_bounds(selector).is_some()
    }

    fn press_button(&mut self, selector: &'static str) {
        self.vcx.run_until_parked();
        crate::test_support::click_selector(&mut self.vcx, selector);
        self.settle();
    }

    fn shown_enabled(&self) -> Vec<bool> {
        self.list.entity.read_with(&self.vcx, |view, _| {
            view.instances.iter().map(|row| row.enabled).collect()
        })
    }

    fn undo_toasts(&mut self) -> Vec<String> {
        self.vcx.update(|_, cx| {
            cx.global::<forge_components::Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == forge_components::ToastKind::Undo)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn row_placement(&self) -> (Point<Pixels>, Pixels) {
        self.list.entity.read_with(&self.vcx, |view, _| {
            let scroll = view.list_scroll.0.borrow();
            let sizes = scroll.last_item_size.unwrap();
            (scroll.base_handle.bounds().origin, sizes.contents.height)
        })
    }
}

const ENABLE_ALL: &str = "triggers-bulk-enable";

const DISABLE_ALL: &str = "triggers-bulk-disable";

const DELETE_ALL: &str = "triggers-bulk-delete";

const DELETE_CONFIRM: &str = "triggers-bulk-delete-confirm";

const DELETE_CANCEL: &str = "triggers-bulk-delete-cancel";

const DISABLE_CONFIRM: &str = "triggers-bulk-disable-confirm";

const DISABLE_CANCEL: &str = "triggers-bulk-disable-cancel";

fn mark_all(list: &mut BulkList) {
    let last = list.ids.len() - 1;
    list.keyed.click_row(0);
    list.keyed.modified_click(last, Modifiers::shift());
}

fn names_of(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn used_and_unused_enabled(cx: &mut gpui::TestAppContext) -> BulkList {
    let mut list = open_bulk_list(cx, &[seed("Alfa", true, true), seed("Bravo", true, false)]);
    mark_all(&mut list);
    list.keyed.press_button(DISABLE_ALL);
    list
}

fn used_then_two_unused(cx: &mut gpui::TestAppContext) -> BulkList {
    let mut list = open_bulk_list(
        cx,
        &[
            seed("Alfa", true, true),
            seed("Bravo", true, false),
            seed("Charlie", true, false),
        ],
    );
    mark_all(&mut list);
    list.keyed.press_button(DELETE_ALL);
    list
}

mod list_keys {
    use super::*;

    #[gpui::test]
    fn arrows_continue_from_clicked_row(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.press("down");

        rig.click_row(1);
        rig.press("down");

        assert_eq!(rig.cursor().as_deref(), Some("Bravo"));
    }

    #[gpui::test]
    fn enter_after_click_selects_clicked_row(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.press("down");

        rig.click_row(2);
        rig.press("enter");

        assert_eq!(rig.selected().as_deref(), Some("Bravo"));
    }

    #[gpui::test]
    fn hidden_cursor_row_steps_from_selection(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(1);
        rig.press("down");
        assert_eq!(rig.cursor().as_deref(), Some("Bravo"));

        rig.search("al");
        rig.press("up");

        assert_eq!(rig.cursor().as_deref(), Some("Alfa"));
    }

    #[gpui::test]
    fn enter_selects_nothing_when_cursor_row_hidden(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.press("down down");

        rig.search("bravo");
        rig.press("enter");

        assert_eq!(rig.selected(), None);
    }

    #[gpui::test]
    fn row_menu_swallows_arrows_with_enter(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.press("down");
        rig.right_click_row(2);

        rig.press("down enter");

        assert_eq!(rig.cursor().as_deref(), Some("Alfa"));
        assert_eq!(rig.selected(), None);
    }
}

mod delete {
    use super::*;

    #[gpui::test]
    fn undo_restores_trigger(cx: &mut gpui::TestAppContext) {
        let seeded = row_named("Greeter");
        let id = seeded.id;
        let list = open_trigger_list(cx, vec![seeded]);

        list.entity.update(cx, |view, cx| {
            view.request_delete(id, cx);
            view.confirm_delete(cx);
        });
        list.wait_for_names(cx, &[]);
        press_undo(cx);

        list.wait_for_names(cx, &["Greeter".to_owned()]);
    }
}

mod toggle_enable {
    use super::*;

    #[gpui::test]
    fn double_toggle_before_answer_stores_second_state(cx: &mut gpui::TestAppContext) {
        let seeded = row_named("Greeter");
        let id = seeded.id;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let list = open_list_recording_writes(cx, vec![seeded], Arc::clone(&writes));

        list.entity.update(cx, |view, cx| {
            view.toggle_enable(id, cx);
            view.toggle_enable(id, cx);
        });
        list.settle(cx);

        let shown = list.entity.read_with(cx, |view, _| {
            view.instances
                .iter()
                .find(|row| row.id == id)
                .map(|row| row.enabled)
        });
        assert_eq!(
            (writes.lock().unwrap().clone(), shown, list.errors(cx)),
            (vec![true], Some(true), 0)
        );
    }

    #[gpui::test]
    fn writes_in_click_order_when_store_answers_between(cx: &mut gpui::TestAppContext) {
        let seeded = row_named("Greeter");
        let id = seeded.id;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let list = open_list_recording_writes(cx, vec![seeded], Arc::clone(&writes));

        for _ in 0..2 {
            list.entity
                .update(cx, |view, cx| view.toggle_enable(id, cx));
            list.settle(cx);
        }

        assert_eq!(writes.lock().unwrap().clone(), vec![false, true]);
    }

    #[gpui::test]
    fn concurrent_toggles_of_two_triggers_both_write(cx: &mut gpui::TestAppContext) {
        let first = row_named("First");
        let second = row_named("Second");
        let (first_id, second_id) = (first.id, second.id);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let list = open_list_recording_writes(cx, vec![first, second], Arc::clone(&writes));

        list.entity.update(cx, |view, cx| {
            view.toggle_enable(first_id, cx);
            view.toggle_enable(second_id, cx);
        });
        list.settle(cx);

        assert_eq!(writes.lock().unwrap().clone(), vec![false, false]);
    }

    fn shown_enabled(
        list: &ListRig,
        id: TriggerInstanceId,
        cx: &mut gpui::TestAppContext,
    ) -> Option<bool> {
        list.entity
            .read_with(cx, |view, _| view.find(id).map(|row| row.enabled))
    }

    #[gpui::test]
    fn shows_flipped_state_before_store_answers(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, vec![row_named("Greeter")]);
        let id = list.rows.lock().unwrap()[0].id;
        let stored = list.rows.lock().unwrap()[0].enabled;

        list.entity
            .update(cx, |view, cx| view.toggle_enable(id, cx));

        assert_eq!(shown_enabled(&list, id, cx), Some(!stored));
    }

    #[gpui::test]
    fn failed_write_restores_stored_state_with_toast(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, vec![row_named("Greeter")]);
        let id = list.rows.lock().unwrap()[0].id;
        let stored = list.rows.lock().unwrap()[0].enabled;

        list.entity
            .update(cx, |view, cx| view.toggle_enable(id, cx));
        pump_until(&list.rt, || {
            cx.run_until_parked();
            list.errors(cx) == 1 && shown_enabled(&list, id, cx) == Some(stored)
        });

        assert_eq!(
            (list.errors(cx), shown_enabled(&list, id, cx)),
            (1, Some(stored))
        );
    }
}

mod load {
    use super::*;

    #[gpui::test]
    fn lists_stored_rows(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, vec![row_named("Greeter")]);

        assert_eq!(list.names(cx), ["Greeter"]);
    }

    #[gpui::test]
    fn failed_empty_read_raises_no_toast(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, Vec::new());

        list.fail_next_read(cx);

        assert_eq!(list.errors(cx), 0);
    }

    #[gpui::test]
    fn retry_after_failed_read_reloads(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, Vec::new());
        list.fail_next_read(cx);

        list.entity.update(cx, |view, cx| view.retry_list_load(cx));
        let reading = list
            .entity
            .read_with(cx, |view, _| matches!(view.list_load, Loadable::Loading));
        pump_until(&list.rt, || {
            cx.run_until_parked();
            list.entity
                .read_with(cx, |view, _| view.list_load.is_loaded())
        });

        assert!(reading);
    }

    #[gpui::test]
    fn failed_read_keeps_shown_rows(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, vec![row_named("Greeter")]);

        list.fail_next_read(cx);

        assert_eq!(list.names(cx), ["Greeter"]);
    }

    #[gpui::test]
    fn failed_read_over_shown_rows_toasts(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, vec![row_named("Greeter")]);

        list.fail_next_read(cx);

        assert_eq!(list.errors(cx), 1);
    }
}

mod spawn_write {
    use super::*;

    #[gpui::test]
    fn toasts_failure_when_reload_in_flight(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, Vec::new());
        let (_held, reload_gate) = tokio::sync::oneshot::channel::<()>();

        list.entity.update(cx, |view, cx| {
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

        pump_until(&list.rt, || {
            cx.run_until_parked();
            list.errors(cx) == 1
        });
    }

    #[gpui::test]
    fn relists_after_success(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, Vec::new());
        let rows = Arc::clone(&list.rows);

        list.entity.update(cx, |view, cx| {
            view.spawn_write(
                async move {
                    rows.lock().unwrap().push(row_named("Written"));
                    Ok(())
                },
                cx,
            );
        });

        list.wait_for_names(cx, &["Written".to_owned()]);
    }
}

mod reload {
    use super::*;

    #[gpui::test]
    fn drops_stale_failure_without_toast(cx: &mut gpui::TestAppContext) {
        let list = open_trigger_list(cx, Vec::new());
        let (release_stale, stale_gate) = tokio::sync::oneshot::channel::<()>();
        let stale_landed = Arc::new(AtomicBool::new(false));
        let landed = Arc::clone(&stale_landed);

        list.entity.update(cx, |view, cx| {
            view.spawn_reload(
                async move {
                    stale_gate.await.map_err(RepoFailure::operation)?;
                    landed.store(true, Ordering::SeqCst);
                    Err(RepoFailure::operation("disk gone"))
                },
                cx,
            );
            view.reload(cx);
        });
        list.rows.lock().unwrap().push(row_named("Newest"));
        list.wait_for_names(cx, &["Newest".to_owned()]);
        release_stale.send(()).unwrap();
        pump_until(&list.rt, || stale_landed.load(Ordering::SeqCst));
        cx.run_until_parked();

        assert_eq!(list.errors(cx), 0);
    }
}

mod bulk_selection {
    use super::*;

    #[gpui::test]
    fn secondary_click_marks_keeping_open_trigger(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(0);

        rig.secondary_click(2);

        assert_eq!(
            (rig.marked(), rig.selected()),
            (names_of(&["Alfa", "Bravo"]), Some("Alfa".to_owned()))
        );
    }

    #[gpui::test]
    fn shift_click_marks_only_visible_range(cx: &mut gpui::TestAppContext) {
        let mut list = open_bulk_list(
            cx,
            &[
                seed("Alfa", true, false),
                seed("Bravo", true, false),
                seed("Calma", true, false),
            ],
        );
        list.keyed.search("al");
        list.keyed.settle();
        list.keyed.click_row(0);

        list.keyed.modified_click(1, Modifiers::shift());

        assert_eq!(list.keyed.marked(), names_of(&["Alfa", "Calma"]));
    }

    #[gpui::test]
    fn search_unmarks_hidden_triggers(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(0);
        rig.modified_click(2, Modifiers::shift());

        rig.search("al");

        assert_eq!(rig.marked(), names_of(&["Alfa", "Alma"]));
    }

    #[gpui::test]
    fn plain_click_collapses_to_clicked(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(0);
        rig.modified_click(2, Modifiers::shift());

        rig.click_row(1);

        assert_eq!(
            (rig.marked(), rig.selected()),
            (names_of(&["Alma"]), Some("Alma".to_owned()))
        );
    }

    #[gpui::test]
    fn escape_collapses_to_open_trigger(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(1);
        rig.secondary_click(2);

        rig.press("escape");

        assert_eq!(
            (rig.marked(), rig.selected()),
            (names_of(&["Alma"]), Some("Alma".to_owned()))
        );
    }
}

mod bulk_enable {
    use super::*;

    #[gpui::test]
    fn writes_off_triggers_in_one_batch(cx: &mut gpui::TestAppContext) {
        let mut list = open_bulk_list(
            cx,
            &[
                seed("Alfa", true, false),
                seed("Bravo", false, true),
                seed("Charlie", false, false),
            ],
        );
        mark_all(&mut list);

        list.keyed.press_button(ENABLE_ALL);

        let writes = list.log.enabled_writes.lock().unwrap().clone();
        assert_eq!(writes, vec![(vec![list.ids[1], list.ids[2]], true)]);
    }

    #[gpui::test]
    fn writes_used_trigger_without_prompt(cx: &mut gpui::TestAppContext) {
        let mut list = open_bulk_list(
            cx,
            &[seed("Alfa", false, true), seed("Bravo", false, false)],
        );
        mark_all(&mut list);

        list.keyed.press_button(ENABLE_ALL);

        let writes = list.log.enabled_writes.lock().unwrap().clone();
        assert_eq!(writes, vec![(list.ids.clone(), true)]);
    }
}

mod bulk_disable {
    use super::*;

    #[gpui::test]
    fn writes_enabled_unused_without_prompt(cx: &mut gpui::TestAppContext) {
        let mut list = open_bulk_list(
            cx,
            &[
                seed("Alfa", true, false),
                seed("Bravo", false, false),
                seed("Charlie", true, false),
            ],
        );
        mark_all(&mut list);

        list.keyed.press_button(DISABLE_ALL);

        let writes = list.log.enabled_writes.lock().unwrap().clone();
        assert_eq!(
            (writes, list.keyed.painted(DISABLE_CONFIRM)),
            (vec![(vec![list.ids[0], list.ids[2]], false)], false)
        );
    }

    #[gpui::test]
    fn prompts_before_writing_when_trigger_used(cx: &mut gpui::TestAppContext) {
        let mut list = used_and_unused_enabled(cx);

        assert_eq!(
            (
                list.keyed.painted(DISABLE_CONFIRM),
                list.log.enabled_writes.lock().unwrap().len(),
                list.keyed.shown_enabled()
            ),
            (true, 0, vec![true, true])
        );
    }

    #[gpui::test]
    fn confirm_disables_every_marked(cx: &mut gpui::TestAppContext) {
        let mut list = used_and_unused_enabled(cx);

        list.keyed.press_button(DISABLE_CONFIRM);

        let writes = list.log.enabled_writes.lock().unwrap().clone();
        assert_eq!(writes, vec![(list.ids.clone(), false)]);
    }

    #[gpui::test]
    fn cancel_writes_nothing(cx: &mut gpui::TestAppContext) {
        let mut list = used_and_unused_enabled(cx);

        list.keyed.press_button(DISABLE_CANCEL);

        assert_eq!(
            (
                list.log.enabled_writes.lock().unwrap().len(),
                list.keyed.shown_enabled()
            ),
            (0, vec![true, true])
        );
    }
}

mod bulk_delete {
    use super::*;

    #[gpui::test]
    fn archives_only_unused(cx: &mut gpui::TestAppContext) {
        let mut list = used_then_two_unused(cx);

        list.keyed.press_button(DELETE_CONFIRM);
        list.keyed
            .list
            .wait_for_names(&mut list.keyed.vcx, &["Alfa".to_owned()]);

        let archived = list.log.archived.lock().unwrap().clone();
        assert_eq!(archived, vec![list.ids[1], list.ids[2]]);
    }

    #[gpui::test]
    fn raises_one_counting_undo_toast(cx: &mut gpui::TestAppContext) {
        let mut list = used_then_two_unused(cx);

        list.keyed.press_button(DELETE_CONFIRM);
        list.keyed
            .list
            .wait_for_names(&mut list.keyed.vcx, &["Alfa".to_owned()]);

        assert_eq!(
            list.keyed.undo_toasts(),
            vec![tr!("bulk_deleted_triggers_toast", count = 2).to_string()]
        );
    }

    #[gpui::test]
    fn undo_restores_archived_only(cx: &mut gpui::TestAppContext) {
        let mut list = used_then_two_unused(cx);
        list.keyed.press_button(DELETE_CONFIRM);
        list.keyed
            .list
            .wait_for_names(&mut list.keyed.vcx, &["Alfa".to_owned()]);

        press_undo(&mut list.keyed.vcx);
        list.keyed.list.wait_for_names(
            &mut list.keyed.vcx,
            &names_of(&["Alfa", "Bravo", "Charlie"]),
        );

        let restored = list.log.restored.lock().unwrap().clone();
        assert_eq!(restored, vec![list.ids[1], list.ids[2]]);
    }

    #[gpui::test]
    fn hides_confirm_when_all_used(cx: &mut gpui::TestAppContext) {
        let mut list = open_bulk_list(cx, &[seed("Alfa", true, true), seed("Bravo", true, true)]);
        mark_all(&mut list);

        list.keyed.press_button(DELETE_ALL);

        assert_eq!(
            (
                list.keyed.painted(DELETE_CANCEL),
                list.keyed.painted(DELETE_CONFIRM)
            ),
            (true, false)
        );
    }

    fn deleted_with_failing_middle_archive(cx: &mut gpui::TestAppContext) -> BulkList {
        let failing = BulkSeed {
            archive_fails: true,
            ..seed("Bravo", true, false)
        };
        let mut list = open_bulk_list(
            cx,
            &[
                seed("Alfa", true, false),
                failing,
                seed("Charlie", true, false),
            ],
        );
        mark_all(&mut list);
        list.keyed.press_button(DELETE_ALL);
        list.keyed.press_button(DELETE_CONFIRM);
        list.keyed
            .list
            .wait_for_names(&mut list.keyed.vcx, &names_of(&["Bravo", "Charlie"]));
        list
    }

    #[gpui::test]
    fn failed_archive_raises_one_error(cx: &mut gpui::TestAppContext) {
        let mut list = deleted_with_failing_middle_archive(cx);

        assert_eq!(list.keyed.list.errors(&mut list.keyed.vcx), 1);
    }

    #[gpui::test]
    fn failed_archive_stops_remaining_archives(cx: &mut gpui::TestAppContext) {
        let list = deleted_with_failing_middle_archive(cx);

        assert_eq!(list.log.archived.lock().unwrap().clone(), vec![list.ids[0]]);
    }

    #[gpui::test]
    fn failed_archive_offers_undo_for_archived_before_failure(cx: &mut gpui::TestAppContext) {
        let mut list = deleted_with_failing_middle_archive(cx);

        assert_eq!(
            list.keyed.undo_toasts(),
            vec![tr!("bulk_deleted_triggers_toast", count = 1).to_string()]
        );
    }
}

mod integration_switch {
    use super::*;

    fn switched_off_then_on(
        cx: &mut gpui::TestAppContext,
    ) -> (
        Option<IntegrationId>,
        Option<IntegrationId>,
        Option<IntegrationId>,
    ) {
        cx.update(|cx| cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy)));
        let rt = runtime();
        let (lifecycle, switch) = lifecycle_switch(cx, &rt, twitch_in(LifecycleState::Running));
        let mut repo = MockTriggerInstanceRepo::new();
        repo.expect_list_all().returning(|| Ok(Vec::new()));
        let (settings, _writes) = test_backend();
        let host = cx.update(|cx| {
            cx.new(|cx| {
                TriggersRegistryView::new(
                    Arc::new(repo),
                    Arc::new(StubActions),
                    Arc::new(owned_triggers(&[(TWITCH_CHAT, "twitch")])),
                    settings.settings_repo(),
                    rt.handle().clone(),
                    None,
                    cx,
                )
                .with_integration_switch(switch, cx)
            })
        });
        let list = host.read_with(cx, |host, _| host.list.clone());
        let owner = |cx: &mut gpui::TestAppContext| {
            list.read_with(cx, |list, _| list.switched_off_owner(TWITCH_CHAT))
        };

        let before = owner(cx);
        switch_lifecycle(cx, &lifecycle, twitch_in(LifecycleState::Disabled));
        let off = owner(cx);
        switch_lifecycle(cx, &lifecycle, twitch_in(LifecycleState::Starting));
        let back_on = owner(cx);

        (before, off, back_on)
    }

    #[gpui::test]
    fn leaves_owner_unflagged_while_running(cx: &mut gpui::TestAppContext) {
        assert_eq!(switched_off_then_on(cx).0, None);
    }

    #[gpui::test]
    fn flags_owner_once_disabled(cx: &mut gpui::TestAppContext) {
        assert_eq!(switched_off_then_on(cx).1, Some(twitch()));
    }

    #[gpui::test]
    fn unflags_owner_once_starting_again(cx: &mut gpui::TestAppContext) {
        assert_eq!(switched_off_then_on(cx).2, None);
    }
}

mod bulk_bar {
    use super::*;

    #[gpui::test]
    fn hidden_with_one_marked(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);

        rig.click_row(0);

        assert!(!rig.painted(DELETE_ALL));
    }

    #[gpui::test]
    fn shows_from_two_marked(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(0);

        rig.secondary_click(1);

        assert!(rig.painted(DELETE_ALL));
    }

    #[gpui::test]
    fn showing_keeps_row_placement(cx: &mut gpui::TestAppContext) {
        let mut rig = KeyedList::mount(cx);
        rig.click_row(0);
        let rows_with_one = rig.row_placement();

        rig.secondary_click(1);

        assert_eq!(rig.row_placement(), rows_with_one);
    }
}
