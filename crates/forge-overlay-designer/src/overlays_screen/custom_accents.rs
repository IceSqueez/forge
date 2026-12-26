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
