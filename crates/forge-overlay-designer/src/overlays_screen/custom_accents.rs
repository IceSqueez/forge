use std::sync::Arc;

use forge_components::{PushToast, ToastKind, tr};
use forge_overlay::hex_color_channels;
use forge_storage::settings::core_settings::OVERLAY_CUSTOM_ACCENTS;
use forge_storage::{SettingsRepo, read_stored_setting, write_setting};
use gpui::Context;
use tokio::runtime::Handle;

use forge_ui_base::{Loadable, SnapshotWriter, WriteOutcome};

const MAX_CUSTOM_ACCENTS: usize = 24;

pub(super) fn normalized_accent(typed: &str) -> Option<String> {
    let color = typed.trim().to_ascii_lowercase();
    hex_color_channels(&color).map(|_| color)
}

fn with_accent(colors: &[String], color: &str) -> Vec<String> {
    let kept = colors.iter().filter(|known| *known != color).cloned();
    let mut next: Vec<String> = kept.collect();
    next.push(color.to_owned());
    let overflow = next.len().saturating_sub(MAX_CUSTOM_ACCENTS);
    next.drain(..overflow);
    next
}

pub(super) fn without_accent(colors: &[String], color: &str) -> Vec<String> {
    colors
        .iter()
        .filter(|known| *known != color)
        .cloned()
        .collect()
}

fn known_accents(stored: Vec<String>) -> Vec<String> {
    stored.iter().fold(Vec::new(), |known, typed| {
        normalized_accent(typed).map_or(known.clone(), |color| with_accent(&known, &color))
    })
}

pub(super) struct CustomAccents {
    repo: Arc<dyn SettingsRepo>,
    rt_handle: Handle,
    colors: Loadable<Vec<String>>,
    writer: SnapshotWriter,
}

impl CustomAccents {
    pub(super) fn new(
        repo: Arc<dyn SettingsRepo>,
        rt_handle: Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let writer = SnapshotWriter::new(&rt_handle);
        let mut store = Self {
            repo,
            rt_handle,
            colors: Loadable::Loading,
            writer,
        };
        store.load(cx);
        store
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.colors = Loadable::Loading;
        let repo = Arc::clone(&self.repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                read_stored_setting(repo.as_ref(), &OVERLAY_CUSTOM_ACCENTS)
                    .await
                    .map(|stored| known_accents(stored.unwrap_or_default()))
            },
            move |this, result, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, "failed to load custom overlay accents");
                }
                this.colors = Loadable::settled(result);
                cx.notify();
            },
            cx,
        );
    }

    pub(super) fn colors(&self) -> &[String] {
        self.colors.loaded().map_or(&[], Vec::as_slice)
    }

    pub(super) fn add(&mut self, color: &str, cx: &mut Context<Self>) {
        self.replace(with_accent(self.colors(), color), cx);
    }

    pub(super) fn remove(&mut self, color: &str, cx: &mut Context<Self>) {
        self.replace(without_accent(self.colors(), color), cx);
    }

    pub(super) fn adopt(&mut self, stored: Vec<String>, cx: &mut Context<Self>) {
        if let Some(colors) = self.colors.loaded_mut() {
            *colors = stored;
            cx.notify();
        }
    }

    fn replace(&mut self, next: Vec<String>, cx: &mut Context<Self>) {
        let Some(colors) = self.colors.loaded_mut() else {
            return;
        };
        colors.clone_from(&next);
        let repo = Arc::clone(&self.repo);
        self.writer.write(
            async move { write_setting(repo.as_ref(), &OVERLAY_CUSTOM_ACCENTS, &next).await },
            Self::write_settled,
            cx,
        );
        cx.notify();
    }

    fn write_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(error) = outcome {
            cx.push_toast(
                ToastKind::Error,
                tr!("overlays_accent_save_failed", reason = error.text()),
            );
            self.load(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_components::Toasts;
    use gpui::{AppContext, Entity, TestAppContext};
    use tokio::runtime::Runtime;

    use super::*;
    use crate::test_support::{error_toasts, pump, runtime, test_backend};

    const FIRST: &str = "#000001";
    const SECOND: &str = "#000002";

    fn list(colors: &[&str]) -> Vec<String> {
        colors.iter().map(|color| (*color).to_owned()).collect()
    }

    fn full_list() -> Vec<String> {
        (0..MAX_CUSTOM_ACCENTS)
            .map(|at| format!("#0000{at:02x}"))
            .collect()
    }

    fn open(
        repo: Arc<dyn SettingsRepo>,
        rt: &Runtime,
        cx: &mut TestAppContext,
    ) -> Entity<CustomAccents> {
        let handle = rt.handle().clone();
        cx.new(|cx| CustomAccents::new(repo, handle, cx))
    }

    fn settle(rt: &Runtime, cx: &mut TestAppContext) {
        for _ in 0..3 {
            pump(rt);
            cx.run_until_parked();
        }
    }

    fn shown(store: &Entity<CustomAccents>, cx: &mut TestAppContext) -> Vec<String> {
        store.read_with(cx, |store, _| store.colors().to_vec())
    }

    fn stored(repo: &Arc<dyn SettingsRepo>, rt: &Runtime) -> Option<Vec<String>> {
        rt.block_on(read_stored_setting(repo.as_ref(), &OVERLAY_CUSTOM_ACCENTS))
            .unwrap()
    }

    mod store {
        use super::*;

        fn with_two_added(
            cx: &mut TestAppContext,
        ) -> (Arc<dyn SettingsRepo>, Runtime, Entity<CustomAccents>) {
            let rt = runtime();
            let (settings, _writes) = test_backend();
            let repo = settings.settings_repo();
            let store = open(Arc::clone(&repo), &rt, cx);
            settle(&rt, cx);
            store.update(cx, |store, cx| {
                store.add(FIRST, cx);
                store.add(SECOND, cx);
            });
            settle(&rt, cx);
            (repo, rt, store)
        }

        #[gpui::test]
        fn add_persists_colors(cx: &mut TestAppContext) {
            let (repo, rt, _store) = with_two_added(cx);

            assert_eq!(stored(&repo, &rt), Some(list(&[FIRST, SECOND])));
        }

        #[gpui::test]
        fn next_session_lists_added_colors(cx: &mut TestAppContext) {
            let (repo, rt, _store) = with_two_added(cx);

            let next_session = open(Arc::clone(&repo), &rt, cx);
            settle(&rt, cx);

            assert_eq!(shown(&next_session, cx), list(&[FIRST, SECOND]));
        }

        #[gpui::test]
        fn remove_forgets_color(cx: &mut TestAppContext) {
            let (repo, rt, store) = with_two_added(cx);

            store.update(cx, |store, cx| store.remove(FIRST, cx));
            settle(&rt, cx);

            assert_eq!(
                (shown(&store, cx), stored(&repo, &rt)),
                (list(&[SECOND]), Some(list(&[SECOND])))
            );
        }

        struct FailedSave {
            optimistic: Vec<String>,
            settled: Vec<String>,
            toasts: usize,
        }

        fn failed_save(cx: &mut TestAppContext) -> FailedSave {
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = runtime();
            let (settings, _writes) = test_backend();
            let store = open(settings.settings_repo(), &rt, cx);
            settle(&rt, cx);
            store.update(cx, |store, cx| store.add(FIRST, cx));
            settle(&rt, cx);
            settings.fail_writes(OVERLAY_CUSTOM_ACCENTS.name());

            store.update(cx, |store, cx| store.add(SECOND, cx));
            let optimistic = shown(&store, cx);
            settle(&rt, cx);

            FailedSave {
                optimistic,
                settled: shown(&store, cx),
                toasts: cx.update(|cx| error_toasts(cx)),
            }
        }

        #[gpui::test]
        fn add_shows_color_before_save_lands(cx: &mut TestAppContext) {
            assert_eq!(failed_save(cx).optimistic, list(&[FIRST, SECOND]));
        }

        #[gpui::test]
        fn failed_save_returns_to_stored_list(cx: &mut TestAppContext) {
            assert_eq!(failed_save(cx).settled, list(&[FIRST]));
        }

        #[gpui::test]
        fn failed_save_raises_error_toast(cx: &mut TestAppContext) {
            assert_eq!(failed_save(cx).toasts, 1);
        }

        fn added_before_load(
            cx: &mut TestAppContext,
        ) -> (Arc<dyn SettingsRepo>, Runtime, Entity<CustomAccents>) {
            let rt = runtime();
            let (settings, _writes) = test_backend();
            let repo = settings.settings_repo();
            let first = open(Arc::clone(&repo), &rt, cx);
            settle(&rt, cx);
            first.update(cx, |store, cx| store.add(FIRST, cx));
            settle(&rt, cx);

            let loading = open(Arc::clone(&repo), &rt, cx);
            loading.update(cx, |store, cx| store.add(SECOND, cx));
            settle(&rt, cx);
            (repo, rt, loading)
        }

        #[gpui::test]
        fn add_before_load_writes_nothing(cx: &mut TestAppContext) {
            let (repo, rt, _loading) = added_before_load(cx);

            assert_eq!(stored(&repo, &rt), Some(list(&[FIRST])));
        }

        #[gpui::test]
        fn add_before_load_shows_stored_list(cx: &mut TestAppContext) {
            let (_repo, _rt, loading) = added_before_load(cx);

            assert_eq!(shown(&loading, cx), list(&[FIRST]));
        }
    }

    mod normalized_accent {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::uppercase("#AABBCC", Some("#aabbcc"))]
        #[case::padded("  #123456 ", Some("#123456"))]
        #[case::color_name("red", None)]
        fn keeps_only_trimmed_lowercase_hex(#[case] typed: &str, #[case] expected: Option<&str>) {
            assert_eq!(normalized_accent(typed).as_deref(), expected);
        }
    }

    mod with_accent {
        use super::*;

        #[test]
        fn moves_known_color_last() {
            assert_eq!(
                with_accent(&list(&[FIRST, SECOND]), FIRST),
                list(&[SECOND, FIRST])
            );
        }

        #[test]
        fn drops_oldest_color_past_cap() {
            let full = full_list();

            let next = with_accent(&full, "#ffffff");

            let mut expected = full[1..].to_vec();
            expected.push("#ffffff".to_owned());
            assert_eq!(next, expected);
        }

        #[test]
        fn fills_last_free_place_without_dropping() {
            let mut one_short = full_list();
            one_short.pop();

            let next = with_accent(&one_short, "#ffffff");

            let mut expected = one_short.clone();
            expected.push("#ffffff".to_owned());
            assert_eq!(next, expected);
        }

        #[test]
        fn moving_known_color_in_full_list_drops_nothing() {
            let full = full_list();

            let next = with_accent(&full, &full[3]);

            let mut expected = full.clone();
            let moved = expected.remove(3);
            expected.push(moved);
            assert_eq!(next, expected);
        }
    }

    mod known_accents {
        use super::*;

        #[test]
        fn keeps_newest_colors_past_cap() {
            let mut stored = full_list();
            stored.push("#ffffff".to_owned());

            let known = known_accents(stored.clone());

            assert_eq!(known[..], stored[1..]);
        }

        #[test]
        fn keeps_valid_colors_once() {
            assert_eq!(
                known_accents(list(&["#ABCDEF", "nonsense", "#abcdef", FIRST])),
                list(&["#abcdef", FIRST])
            );
        }
    }

    mod without_accent {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::present(&[FIRST, SECOND], FIRST, &[SECOND])]
        #[case::absent(&[FIRST], "#000009", &[FIRST])]
        fn removes_only_named_color(
            #[case] colors: &[&str],
            #[case] removed: &str,
            #[case] expected: &[&str],
        ) {
            assert_eq!(without_accent(&list(colors), removed), list(expected));
        }
    }
}
