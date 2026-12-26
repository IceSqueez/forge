use std::sync::Arc;

use forge_components::{
    Confirm, ConfirmTone, ForgePalette, PushToast, ToastKind, confirm_modal, overlay, tr,
};
use forge_overlay::OverlayKindRegistry;
use forge_overlay::config::ACCENT;
use forge_overlay_delivery::{OverlaySampleSource, OverlayServiceHandle};
use forge_storage::settings::core_settings::OVERLAY_CUSTOM_ACCENTS;
use forge_storage::{
    OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo, SettingsRepo, write_setting,
};
use forge_types::Variant;
use gpui::{AnyElement, ClickEvent, Context, Entity, EventEmitter, prelude::*};
use tokio::runtime::Handle;

use super::color_choice::COLOR_FIELD_KEYS;
use super::custom_accents::{CustomAccents, normalized_accent, without_accent};
use super::writes::{Regenerated, regenerate};
use crate::overlays_screen::delivery_failure::delivery_failure;
use forge_ui_base::RepoFailure;

pub(super) struct OpenConfig {
    pub(super) id: OverlayId,
    pub(super) config: OverlayConfig,
}

#[derive(Debug)]
struct ConfigReset {
    id: OverlayId,
    before: OverlayConfig,
    after: OverlayConfig,
    fields: usize,
}

fn holds_color(value: &Variant, color: &str) -> bool {
    matches!(value, Variant::String(text) if normalized_accent(text).as_deref() == Some(color))
}

fn is_color_key(key: &str) -> bool {
    key == ACCENT || COLOR_FIELD_KEYS.contains(&key)
}

fn without_color(config: &OverlayConfig, color: &str) -> OverlayConfig {
    config
        .iter()
        .filter(|(key, value)| !(is_color_key(key) && holds_color(value, color)))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn color_resets(
    definitions: &[OverlayDefinition],
    open: Option<&OpenConfig>,
    color: &str,
    kinds: &OverlayKindRegistry,
) -> Vec<ConfigReset> {
    definitions
        .iter()
        .filter(|definition| kinds.get(&definition.kind_id).is_some())
        .filter_map(|definition| {
            let current = open
                .filter(|open| open.id == definition.id)
                .map_or(&definition.config, |open| &open.config);
            let after = without_color(current, color);
            let fields = current.len() - after.len();
            (fields > 0).then(|| ConfigReset {
                id: definition.id.clone(),
                before: definition.config.clone(),
                after,
                fields,
            })
        })
        .collect()
}

pub(super) struct CommittedReset {
    pub(super) id: OverlayId,
    pub(super) config: OverlayConfig,
    pub(super) regenerated: Regenerated,
}

pub(super) enum ColorRemovalEvent {
    Committed {
        color: String,
        resets: Vec<CommittedReset>,
    },
    SavedStateUnknown,
}

enum RemovalOutcome {
    Committed(Vec<CommittedReset>),
    Undone(RepoFailure),
    Stranded(RepoFailure),
}

struct ColorRemovalPrompt {
    color: String,
    open: Option<OpenConfig>,
    overlays: usize,
    fields: usize,
}

pub(super) struct ColorRemovalLaunch {
    pub(super) repo: Arc<dyn OverlayRepo>,
    pub(super) settings: Arc<dyn SettingsRepo>,
    pub(super) service: OverlayServiceHandle,
    pub(super) samples: Arc<dyn OverlaySampleSource>,
    pub(super) kinds: Arc<OverlayKindRegistry>,
    pub(super) rt_handle: Handle,
    pub(super) accents: Entity<CustomAccents>,
}

#[derive(Clone)]
struct RemovalWrite {
    repo: Arc<dyn OverlayRepo>,
    settings: Arc<dyn SettingsRepo>,
    service: OverlayServiceHandle,
    samples: Arc<dyn OverlaySampleSource>,
    kinds: Arc<OverlayKindRegistry>,
}

impl RemovalWrite {
    async fn undo(&self, written: &[&ConfigReset], failure: RepoFailure) -> RemovalOutcome {
        let mut restored = true;
        for reset in written.iter().rev() {
            if let Err(error) = self.repo.update_config(&reset.id, &reset.before).await {
                tracing::warn!(overlay = %reset.id, %error, "overlay config not restored");
                restored = false;
            }
        }
        if restored {
            RemovalOutcome::Undone(failure)
        } else {
            RemovalOutcome::Stranded(failure)
        }
    }

    async fn apply(
        self,
        color: String,
        open: Option<OpenConfig>,
        next_list: Vec<String>,
    ) -> RemovalOutcome {
        let definitions = match self.repo.list().await {
            Ok(definitions) => definitions,
            Err(error) => return RemovalOutcome::Undone(error.into()),
        };
        let resets = color_resets(&definitions, open.as_ref(), &color, &self.kinds);
        let mut written: Vec<&ConfigReset> = Vec::new();
        for reset in &resets {
            match self.service.update_config(&reset.id, &reset.after).await {
                Ok(true) => written.push(reset),
                Ok(false) => {}
                Err(error) => return self.undo(&written, delivery_failure(error)).await,
            }
        }
        if let Err(error) =
            write_setting(self.settings.as_ref(), &OVERLAY_CUSTOM_ACCENTS, &next_list).await
        {
            return self.undo(&written, error.into()).await;
        }
        let mut committed = Vec::with_capacity(written.len());
        for reset in written {
            committed.push(CommittedReset {
                id: reset.id.clone(),
                config: reset.after.clone(),
                regenerated: regenerate(&self.service, self.samples.as_ref(), &reset.id).await,
            });
        }
        RemovalOutcome::Committed(committed)
    }
}

pub(super) struct ColorRemoval {
    write: RemovalWrite,
    rt_handle: Handle,
    accents: Entity<CustomAccents>,
    pending: Confirm<ColorRemovalPrompt>,
}

impl EventEmitter<ColorRemovalEvent> for ColorRemoval {}

impl ColorRemoval {
    pub(super) fn new(launch: ColorRemovalLaunch) -> Self {
        Self {
            write: RemovalWrite {
                repo: launch.repo,
                settings: launch.settings,
                service: launch.service,
                samples: launch.samples,
                kinds: launch.kinds,
            },
            rt_handle: launch.rt_handle,
            accents: launch.accents,
            pending: Confirm::default(),
        }
    }

    pub(super) fn prompting(&self) -> bool {
        self.pending.is_pending()
    }

    pub(super) fn request(
        &mut self,
        color: String,
        open: Option<OpenConfig>,
        cx: &mut Context<Self>,
    ) {
        let repo = Arc::clone(&self.write.repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { repo.list().await.map_err(RepoFailure::from) },
            move |this, result, cx| this.settle_request(color, open, result, cx),
            cx,
        );
    }

    fn settle_request(
        &mut self,
        color: String,
        open: Option<OpenConfig>,
        result: Result<Vec<OverlayDefinition>, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        let definitions = match result {
            Ok(definitions) => definitions,
            Err(failure) => {
                Self::toast_refused(&failure, cx);
                return;
            }
        };
        let resets = color_resets(&definitions, open.as_ref(), &color, &self.write.kinds);
        if resets.is_empty() {
            self.accents
                .update(cx, |store, cx| store.remove(&color, cx));
            return;
        }
        self.pending.request(ColorRemovalPrompt {
            color,
            open,
            overlays: resets.len(),
            fields: resets.iter().map(|reset| reset.fields).sum(),
        });
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.pending.cancel();
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.pending.take() else {
            return;
        };
        let next_list = without_accent(self.accents.read(cx).colors(), &prompt.color);
        let adopted_list = next_list.clone();
        let color = prompt.color.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            self.write
                .clone()
                .apply(prompt.color, prompt.open, next_list),
            move |this: &mut Self, outcome, cx| {
                this.settle_confirm(color, adopted_list, outcome, cx);
            },
            cx,
        );
        cx.notify();
    }

    fn settle_confirm(
        &mut self,
        color: String,
        list: Vec<String>,
        outcome: RemovalOutcome,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            RemovalOutcome::Committed(resets) => {
                self.accents.update(cx, |store, cx| store.adopt(list, cx));
                cx.emit(ColorRemovalEvent::Committed { color, resets });
            }
            RemovalOutcome::Undone(failure) => Self::toast_refused(&failure, cx),
            RemovalOutcome::Stranded(failure) => {
                tracing::warn!(%failure, "color removal left overlays partly reset");
                cx.push_toast(
                    ToastKind::Error,
                    tr!("overlays_accent_remove_stranded", reason = failure.text()),
                );
                cx.emit(ColorRemovalEvent::SavedStateUnknown);
            }
        }
    }

    fn toast_refused(failure: &RepoFailure, cx: &mut Context<Self>) {
        tracing::warn!(%failure, "color removal refused");
        cx.push_toast(
            ToastKind::Error,
            tr!("overlays_accent_remove_failed", reason = failure.text()),
        );
    }

    pub(super) fn render_confirm(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = self.pending.get()?;
        let card = confirm_modal(
            tr!("overlays_accent_remove_title"),
            format!(
                "{} {}",
                tr!(
                    "overlays_accent_remove_body",
                    overlays = i64::try_from(prompt.overlays).unwrap_or(i64::MAX)
                ),
                tr!(
                    "overlays_accent_remove_fields",
                    fields = i64::try_from(prompt.fields).unwrap_or(i64::MAX)
                ),
            ),
            ConfirmTone::Destructive,
            palette,
        )
        .item_name(prompt.color.clone())
        .esc_hint(tr!("widget_confirm_esc_to_cancel"))
        .on_cancel(
            "overlays-color-remove-cancel",
            tr!("common_cancel"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
        )
        .on_confirm(
            "overlays-color-remove-confirm",
            tr!("overlays_accent_remove_confirm"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
        );

        let weak = cx.entity().downgrade();
        Some(
            overlay(card, palette)
                .on_dismiss("overlays-color-remove-dismiss", move |_window, cx| {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "the view may close before the result arrives"
                    )]
                    let _ = weak.update(cx, |this, cx| this.cancel(cx));
                })
                .into_any_element(),
        )
    }
}
