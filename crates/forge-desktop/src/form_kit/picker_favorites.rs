use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use forge_components::{FavoritesStatus, GridPicker, GridPickerEvent, PushToast, ToastKind, tr};
use forge_storage::settings::core_settings::{
    PICKER_FAVORITES_SUB_ACTIONS, PICKER_FAVORITES_TRIGGERS,
};
use forge_storage::{JsonDocument, Setting, SettingsRepo, read_stored_setting, write_setting};
use gpui::{App, AppContext, Context, Entity, Global, SharedString, Subscription};
use tokio::runtime::Handle;

use crate::ui_base::async_bridge::{self, Loadable, SnapshotWriter, WriteOutcome};

#[derive(Clone, Copy)]
pub(crate) struct FavoritesList {
    pub(crate) setting: &'static Setting<JsonDocument<Vec<String>>>,
    pub(crate) from_stored: fn(Vec<String>) -> HashSet<SharedString>,
}

pub(crate) const SUB_ACTION_FAVORITES: FavoritesList = FavoritesList {
    setting: &PICKER_FAVORITES_SUB_ACTIONS,
    from_stored: to_set,
};

pub(crate) const TRIGGER_FAVORITES: FavoritesList = FavoritesList {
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

pub(crate) struct StoredFavorites {
    list: FavoritesList,
    repo: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    ids: Loadable<HashSet<SharedString>>,
    writer: SnapshotWriter,
}

impl StoredFavorites {
    pub(crate) fn shared(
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
        async_bridge::run_async(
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

    pub(crate) fn ids(&self) -> Option<&HashSet<SharedString>> {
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

pub(crate) fn follow_picker_event(
    store: &Entity<StoredFavorites>,
    event: &GridPickerEvent,
    cx: &mut App,
) {
    match event {
        GridPickerEvent::FavoriteToggled(id) => store.update(cx, |store, cx| store.toggle(id, cx)),
        GridPickerEvent::FavoritesRetry => store.update(cx, |store, cx| store.load(cx)),
        GridPickerEvent::Picked(_) | GridPickerEvent::Dismissed => {}
    }
}

pub(crate) fn bind_picker(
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
