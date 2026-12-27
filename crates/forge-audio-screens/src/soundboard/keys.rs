use forge_components::Density;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use forge_components::{
    ActivePresentation, BORDER_THIN, ForgePalette, Icon, icon, scaled, tooltip_builder, tr,
};
use forge_types::ClipId;
use gpui::{AnyElement, App, Context, div, prelude::*, px};

use super::HOTKEY_FS;
use super::pads::{PadsEvent, SoundboardPads};
use crate::clip_key_state::{PadKey, canonical_combo};
use forge_hotkey::HotkeyReconciler;

const HOTKEY_RADIUS: gpui::Rems = design_rems(4.0);
const HOTKEY_PAD_Y: gpui::Pixels = px(1.0);
const HOTKEY_WARN_GAP: gpui::Pixels = px(3.0);
const HOTKEY_WARN_GLYPH: gpui::Rems = design_rems(10.0);

impl SoundboardPads {
    pub(super) fn reload_key_holders(&self, cx: &mut Context<Self>) {
        let Some(load) = self.keys.load_rows() else {
            return;
        };
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            load,
            |this, result, cx| match result {
                Ok(rows) => {
                    this.keys.set_rows(rows);
                    cx.emit(PadsEvent::HoldersChanged);
                    cx.notify();
                }
                Err(message) => {
                    tracing::warn!(error = %message, "hotkey bindings unavailable for clip key checks");
                }
            },
            cx,
        );
    }

    pub(super) fn render_hotkey_badge(
        &self,
        index: usize,
        id: ClipId,
        hotkey: &str,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let combo = canonical_combo(hotkey);
        let state = self.keys.pad_key(id, &combo);
        let (text, border) = if state.is_warning() {
            (palette.warning, palette.warning)
        } else {
            (palette.text_secondary, palette.surface_overlay)
        };
        let badge = div()
            .id(("sb-pad-key", index))
            .flex()
            .items_center()
            .gap(scaled(HOTKEY_WARN_GAP, density))
            .font_family(cx.mono_family())
            .text_size(HOTKEY_FS)
            .text_color(text)
            .bg(palette.shell)
            .border(BORDER_THIN)
            .border_color(border)
            .rounded(HOTKEY_RADIUS)
            .px(spacing(Spacing::Xs, density))
            .py(scaled(HOTKEY_PAD_Y, density));
        let reason = match &state {
            PadKey::Live => return badge.child(combo).into_any_element(),
            PadKey::NotLive => tr!("soundboard_pad_key_not_live", combo = combo.as_str()),
            PadKey::EngineUnavailable => {
                tr!(
                    "soundboard_pad_key_engine_unavailable",
                    combo = combo.as_str()
                )
            }
            PadKey::Shared(holder) => tr!(
                "soundboard_pad_key_shared",
                combo = combo.as_str(),
                holder = holder.label()
            ),
        };
        badge
            .tooltip(tooltip_builder(reason))
            .child(icon(
                Icon::AlertTriangle,
                HOTKEY_WARN_GLYPH,
                palette.warning,
            ))
            .child(combo)
            .into_any_element()
    }
}

pub(super) fn unregistered_combo(
    hotkey: Option<&str>,
    reconciler: Option<&HotkeyReconciler>,
) -> Option<String> {
    let reconciler = reconciler?;
    let combo = canonical_combo(hotkey?);
    let live = reconciler
        .client()
        .registered_combos()
        .iter()
        .any(|(_, registered)| registered.as_str() == combo);
    (!live).then_some(combo)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rstest::rstest;

    use super::*;

    mod unregistered_combo {
        use super::*;

        #[rstest]
        #[case::registered_key(Some("F9"), true, None)]
        #[case::hand_typed_registered_key(Some("f9"), true, None)]
        #[case::refused_key(Some("f10"), true, Some("F10"))]
        #[case::no_key(None, true, None)]
        #[case::no_hotkey_engine(Some("F10"), false, None)]
        #[tokio::test]
        async fn names_key_only_when_os_refused_it(
            #[case] hotkey: Option<&str>,
            #[case] with_engine: bool,
            #[case] expected: Option<&str>,
        ) {
            let backend = crate::test_support::sandboxed_provider().await;
            let (client, _recorder) = forge_hotkey::testing::test_client(
                forge_hotkey::HotkeyConfig::default(),
                Arc::new(forge_events::test_support::NullPublisher),
            );
            let reconciler = HotkeyReconciler::new(
                Arc::clone(&client),
                backend.trigger_instance_repo(),
                backend.soundboard_clips_repo(),
            );
            client
                .register(forge_hotkey::HotkeyCombo::parse("F9").unwrap())
                .await
                .unwrap();
            let engine = with_engine.then_some(&*reconciler);

            assert_eq!(
                unregistered_combo(hotkey, engine),
                expected.map(str::to_owned)
            );
        }
    }
}
