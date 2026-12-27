use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use forge_components::{FavoritesStatus, GridPicker, GridPickerEvent, PushToast, ToastKind, tr};
use forge_storage::settings::core_settings::{
    PICKER_FAVORITES_SUB_ACTIONS, PICKER_FAVORITES_TRIGGERS,
};
use forge_storage::{JsonDocument, Setting, SettingsRepo, read_stored_setting, write_setting};
use gpui::{App, AppContext, Context, Entity, Global, SharedString, Subscription};
use tokio::runtime::Handle;

use forge_ui_base::{Loadable, SnapshotWriter, WriteOutcome};

#[derive(Clone, Copy)]
pub struct FavoritesList {
    pub(crate) setting: &'static Setting<JsonDocument<Vec<String>>>,
    pub(crate) from_stored: fn(Vec<String>) -> HashSet<SharedString>,
}

pub const SUB_ACTION_FAVORITES: FavoritesList = FavoritesList {
    setting: &PICKER_FAVORITES_SUB_ACTIONS,
    from_stored: to_set,
};

pub const TRIGGER_FAVORITES: FavoritesList = FavoritesList {
    setting: &PICKER_FAVORITES_TRIGGERS,
    from_stored: to_set,
};

fn to_set(ids: Vec<String>) -> HashSet<SharedString> {
    ids.into_iter().map(SharedString::from).collect()
}

fn to_ids(favorites: &HashSet<SharedString>) -> Vec<String> {
    favorites.iter().map(|s| s.to_string()).collect()
}

#[derive(Default)]
struct SharedFavorites(HashMap<&'static str, Entity<StoredFavorites>>);

impl Global for SharedFavorites {}

pub struct StoredFavorites {
    list: FavoritesList,
    repo: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    ids: Loadable<HashSet<SharedString>>,
    writer: SnapshotWriter,
}

impl StoredFavorites {
    pub fn shared(
        list: FavoritesList,
        repo: Arc<dyn SettingsRepo>,
        rt_handle: &Handle,
        cx: &mut App,
    ) -> Entity<Self> {
        let existing = cx
            .try_global::<SharedFavorites>()
            .and_then(|shared| shared.0.get(list.setting.name()))
            .cloned();
        if let Some(store) = existing {
            store.update(cx, |store, cx| {
                if store.ids.failure().is_some() {
                    store.load(cx);
                }
            });
            return store;
        }
        let store = cx.new(|cx| {
            let mut store = Self {
                list,
                repo,
                rt_handle: rt_handle.clone(),
                ids: Loadable::Loading,
                writer: SnapshotWriter::new(rt_handle),
            };
            store.load(cx);
            store
        });
        cx.default_global::<SharedFavorites>()
            .0
            .insert(list.setting.name(), store.clone());
        store
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.ids = Loadable::Loading;
        let repo = Arc::clone(&self.repo);
        let list = self.list;
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                read_stored_setting(repo.as_ref(), list.setting)
                    .await
                    .map(|ids| (list.from_stored)(ids.unwrap_or_default()))
            },
            move |this, result, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, key = list.setting.name(), "failed to load picker favorites");
                }
                this.ids = Loadable::settled(result);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    pub fn ids(&self) -> Option<&HashSet<SharedString>> {
        self.ids.loaded()
    }

    fn status(&self) -> FavoritesStatus {
        match &self.ids {
            Loadable::Loaded(_) => FavoritesStatus::Ready,
            Loadable::Loading => FavoritesStatus::Pending,
            Loadable::Failed(_) => {
                FavoritesStatus::Failed(tr!("picker_favorites_load_failed").into())
            }
        }
    }

    fn toggle(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        let Some(ids) = self.ids.loaded_mut() else {
            return;
        };
        if !ids.remove(id) {
            ids.insert(id.clone());
        }
        let stored = to_ids(ids);
        let repo = Arc::clone(&self.repo);
        let setting = self.list.setting;
        self.writer.write(
            async move { write_setting(repo.as_ref(), setting, &stored).await },
            Self::write_settled,
            cx,
        );
        cx.notify();
    }

    fn write_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(error) = outcome {
            cx.push_toast(
                ToastKind::Error,
                tr!("picker_favorites_save_failed", reason = error.text()),
            );
            self.load(cx);
        }
    }
}

pub fn follow_picker_event(store: &Entity<StoredFavorites>, event: &GridPickerEvent, cx: &mut App) {
    match event {
        GridPickerEvent::FavoriteToggled(id) => store.update(cx, |store, cx| store.toggle(id, cx)),
        GridPickerEvent::FavoritesRetry => store.update(cx, |store, cx| store.load(cx)),
        GridPickerEvent::Picked(_) | GridPickerEvent::Dismissed => {}
    }
}

pub fn bind_picker(
    store: &Entity<StoredFavorites>,
    picker: &Entity<GridPicker>,
    cx: &mut App,
) -> Subscription {
    push_to_picker(store, picker, cx);
    let picker = picker.downgrade();
    cx.observe(store, move |store, cx| {
        if let Some(picker) = picker.upgrade() {
            push_to_picker(&store, &picker, cx);
        }
    })
}

fn push_to_picker(store: &Entity<StoredFavorites>, picker: &Entity<GridPicker>, cx: &mut App) {
    let (ids, status) = {
        let store = store.read(cx);
        (store.ids().cloned(), store.status())
    };
    picker.update(cx, |picker, cx| {
        if let Some(ids) = ids {
            picker.set_favorites(ids, cx);
        }
        picker.set_favorites_status(status, cx);
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use forge_components::Toasts;
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::*;
    use crate::test_support::{
        ReadFault, SettingWrite, TestBackend, error_toasts, install_presentation, runtime,
        test_backend, writes_to,
    };

    const KEPT: &str = "sub.enable";
    const ADDED: &str = "sub.raw";
    const STORED: &str = r#"["sub.enable"]"#;
    const UNDECODABLE: &str = "not json";

    pub(crate) struct Harness {
        pub(crate) rt: tokio::runtime::Runtime,
        pub(crate) backend: Arc<TestBackend>,
        writes: UnboundedReceiver<SettingWrite>,
    }

    impl Harness {
        pub(crate) fn new(cx: &mut gpui::TestAppContext) -> Self {
            install_presentation(cx);
            cx.update(|cx| {
                cx.set_global(Toasts::new());
                cx.set_global(SharedFavorites::default());
            });
            let (backend, writes) = test_backend();
            Self {
                rt: runtime(),
                backend,
                writes,
            }
        }

        pub(crate) fn shared(
            &self,
            list: FavoritesList,
            cx: &mut gpui::TestAppContext,
        ) -> Entity<StoredFavorites> {
            let repo = self.backend.settings_repo();
            let handle = self.rt.handle().clone();
            let store = cx.update(|cx| StoredFavorites::shared(list, repo, &handle, cx));
            self.settle(cx);
            store
        }

        pub(crate) fn settle(&self, cx: &mut gpui::TestAppContext) {
            crate::test_support::settle_runtime_work(cx, &self.rt);
        }

        pub(crate) fn written(&mut self, list: FavoritesList) -> Vec<Vec<String>> {
            writes_to(&mut self.writes, list.setting.name())
                .iter()
                .map(|raw| {
                    let mut ids: Vec<String> = serde_json::from_str(raw).unwrap();
                    ids.sort();
                    ids
                })
                .collect()
        }
    }

    pub(crate) fn shown(
        store: &Entity<StoredFavorites>,
        cx: &mut gpui::TestAppContext,
    ) -> Option<Vec<String>> {
        store.read_with(cx, |store, _| {
            store.ids().map(|ids| {
                let mut ids = to_ids(ids);
                ids.sort();
                ids
            })
        })
    }

    pub(crate) fn star(store: &Entity<StoredFavorites>, id: &str, cx: &mut gpui::TestAppContext) {
        let event = GridPickerEvent::FavoriteToggled(SharedString::from(id.to_owned()));
        cx.update(|cx| follow_picker_event(store, &event, cx));
    }

    type Edit = fn(&Entity<StoredFavorites>, &mut gpui::TestAppContext);

    fn star_added(store: &Entity<StoredFavorites>, cx: &mut gpui::TestAppContext) {
        star(store, ADDED, cx)
    }

    fn toggle_added(store: &Entity<StoredFavorites>, cx: &mut gpui::TestAppContext) {
        store.update(cx, |store, cx| store.toggle(&SharedString::from(ADDED), cx))
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    fn pending_load(
        cx: &mut gpui::TestAppContext,
    ) -> (Harness, Entity<StoredFavorites>, Arc<tokio::sync::Notify>) {
        let harness = Harness::new(cx);
        harness
            .backend
            .seed_raw(SUB_ACTION_FAVORITES.setting, STORED);
        let gate = Arc::new(tokio::sync::Notify::new());
        harness.backend.fault_reads(
            SUB_ACTION_FAVORITES.setting.name(),
            ReadFault::Held(Arc::clone(&gate)),
        );
        let store = harness.shared(SUB_ACTION_FAVORITES, cx);
        (harness, store, gate)
    }

    fn failing_write(cx: &mut gpui::TestAppContext) -> (Harness, Entity<StoredFavorites>) {
        let harness = Harness::new(cx);
        harness
            .backend
            .seed_raw(SUB_ACTION_FAVORITES.setting, STORED);
        harness
            .backend
            .fail_writes(SUB_ACTION_FAVORITES.setting.name());
        let store = harness.shared(SUB_ACTION_FAVORITES, cx);
        star(&store, ADDED, cx);
        harness.settle(cx);
        (harness, store)
    }

    mod failed_load {
        use rstest::rstest;

        use super::*;

        fn failed(
            stored: &str,
            failing_read: bool,
            cx: &mut gpui::TestAppContext,
        ) -> (Harness, Entity<StoredFavorites>) {
            let harness = Harness::new(cx);
            harness
                .backend
                .seed_raw(SUB_ACTION_FAVORITES.setting, stored);
            if failing_read {
                harness
                    .backend
                    .fault_reads(SUB_ACTION_FAVORITES.setting.name(), ReadFault::Fails);
            }
            let store = harness.shared(SUB_ACTION_FAVORITES, cx);
            (harness, store)
        }

        #[rstest]
        #[case::unreachable_star(STORED, true, star_added as Edit)]
        #[case::unreachable_toggle(STORED, true, toggle_added as Edit)]
        #[case::undecodable_star(UNDECODABLE, false, star_added as Edit)]
        #[case::undecodable_toggle(UNDECODABLE, false, toggle_added as Edit)]
        fn edit_writes_nothing(
            #[case] stored: &str,
            #[case] failing_read: bool,
            #[case] edit: Edit,
        ) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let (mut harness, store) = failed(stored, failing_read, cx);

            edit(&store, cx);
            harness.settle(cx);

            let status = store.read_with(cx, |store, _| store.status());
            assert_eq!(
                (
                    harness.written(SUB_ACTION_FAVORITES),
                    matches!(status, FavoritesStatus::Failed(_)),
                    shown(&store, cx)
                ),
                (Vec::<Vec<String>>::new(), true, None)
            );
        }

        #[gpui::test]
        fn picker_retry_restores_stored_favorites_for_next_star(cx: &mut gpui::TestAppContext) {
            let (mut harness, store) = failed(STORED, true, cx);
            harness
                .backend
                .heal_reads(SUB_ACTION_FAVORITES.setting.name());

            cx.update(|cx| follow_picker_event(&store, &GridPickerEvent::FavoritesRetry, cx));
            harness.settle(cx);
            star(&store, ADDED, cx);
            harness.settle(cx);

            assert_eq!(
                harness.written(SUB_ACTION_FAVORITES),
                vec![ids(&[KEPT, ADDED])]
            );
        }

        #[gpui::test]
        fn opening_another_picker_reloads_shared_favorites(cx: &mut gpui::TestAppContext) {
            let harness = Harness::new(cx);
            harness.backend.seed_raw(TRIGGER_FAVORITES.setting, STORED);
            harness
                .backend
                .fault_reads(TRIGGER_FAVORITES.setting.name(), ReadFault::Fails);
            let first = harness.shared(TRIGGER_FAVORITES, cx);
            harness.backend.heal_reads(TRIGGER_FAVORITES.setting.name());

            harness.shared(TRIGGER_FAVORITES, cx);

            assert_eq!(shown(&first, cx), Some(ids(&[KEPT])));
        }
    }

    mod pending_load {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::star(star_added as Edit)]
        #[case::toggle(toggle_added as Edit)]
        fn edit_writes_nothing(#[case] edit: Edit) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let (mut harness, store, _gate) = pending_load(cx);

            edit(&store, cx);
            harness.settle(cx);

            assert_eq!(
                (
                    harness.written(SUB_ACTION_FAVORITES),
                    store.read_with(cx, |store, _| store.status())
                ),
                (Vec::<Vec<String>>::new(), FavoritesStatus::Pending)
            );
        }

        #[rstest]
        #[case::star(star_added as Edit)]
        #[case::toggle(toggle_added as Edit)]
        fn load_lands_intact_after_edit(#[case] edit: Edit) {
            let mut cx = gpui::TestAppContext::single();
            let cx = &mut cx;
            let (harness, store, gate) = pending_load(cx);
            edit(&store, cx);
            harness.settle(cx);

            harness
                .backend
                .heal_reads(SUB_ACTION_FAVORITES.setting.name());
            gate.notify_one();
            harness.settle(cx);

            assert_eq!(shown(&store, cx), Some(ids(&[KEPT])));
        }
    }

    mod failed_write {
        use super::*;

        #[gpui::test]
        fn raises_error_toast(cx: &mut gpui::TestAppContext) {
            let (_harness, _store) = failing_write(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }

        #[gpui::test]
        fn rolls_back_to_stored_favorites(cx: &mut gpui::TestAppContext) {
            let (_harness, store) = failing_write(cx);

            assert_eq!(shown(&store, cx), Some(ids(&[KEPT])));
        }
    }

    mod shared_copy {
        use super::*;

        #[gpui::test]
        fn star_in_one_trigger_picker_shows_in_other(cx: &mut gpui::TestAppContext) {
            let mut harness = Harness::new(cx);
            harness.backend.seed_raw(TRIGGER_FAVORITES.setting, STORED);
            let actions_copy = harness.shared(TRIGGER_FAVORITES, cx);
            let triggers_copy = harness.shared(TRIGGER_FAVORITES, cx);

            star(&actions_copy, ADDED, cx);
            harness.settle(cx);

            assert_eq!(
                (
                    shown(&triggers_copy, cx),
                    harness.written(TRIGGER_FAVORITES)
                ),
                (Some(ids(&[KEPT, ADDED])), vec![ids(&[KEPT, ADDED])])
            );
        }

        #[gpui::test]
        fn stays_separate_per_favorites_list(cx: &mut gpui::TestAppContext) {
            let harness = Harness::new(cx);
            harness.backend.seed_raw(TRIGGER_FAVORITES.setting, STORED);
            harness
                .backend
                .seed_raw(SUB_ACTION_FAVORITES.setting, STORED);
            let triggers = harness.shared(TRIGGER_FAVORITES, cx);
            let sub_actions = harness.shared(SUB_ACTION_FAVORITES, cx);

            star(&triggers, ADDED, cx);
            harness.settle(cx);

            assert_eq!(shown(&sub_actions, cx), Some(ids(&[KEPT])));
        }
    }
}
