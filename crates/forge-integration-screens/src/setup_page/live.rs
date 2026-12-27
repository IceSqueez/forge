use forge_components::{
    ActivePresentation, ForgePalette, Icon, Spacing, segment, segmented, spacing, toggle, tr,
};
use forge_platform_core::{
    QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SetupGlyph, SetupLiveSetting,
    SetupMarker, SetupMarkerTone,
};
use forge_ui_base::user_text_string;
use gpui::{AnyElement, ClickEvent, Context, ElementId, Rgba, div, prelude::*};

use super::SetupPage;
use super::form::{RowLabels, row_labels, setting_row};

const INTERVAL_PRESETS_SECS: [i64; 6] = [10, 15, 30, 60, 120, 300];
const SECONDS_PER_MINUTE: i64 = 60;

fn marker_look(marker: SetupMarker, palette: &ForgePalette) -> (Icon, Rgba) {
    let glyph = match marker.glyph {
        SetupGlyph::Reconnect => Icon::Refresh,
        SetupGlyph::Launch => Icon::Bolt,
        SetupGlyph::Schedule => Icon::Clock,
    };
    let tint = match marker.tone {
        SetupMarkerTone::Neutral => palette.text_muted,
        SetupMarkerTone::Info => palette.info,
        SetupMarkerTone::Success => palette.success,
        SetupMarkerTone::Warning => palette.warning,
    };
    (glyph, tint)
}

fn interval_label(secs: i64) -> String {
    if secs >= SECONDS_PER_MINUTE && secs % SECONDS_PER_MINUTE == 0 {
        tr!(
            "integration_setup_interval_minutes",
            minutes = secs / SECONDS_PER_MINUTE
        )
    } else {
        tr!("integration_setup_interval_seconds", seconds = secs)
    }
}

impl SetupPage {
    fn toggle_value(&self, field: &QuickActionField) -> bool {
        match self.live_values.get(&field.key).or(field.default.as_ref()) {
            Some(QuickActionFieldValue::Toggle(on)) => *on,
            _ => false,
        }
    }

    fn interval_value(&self, field: &QuickActionField) -> Option<i64> {
        match self.live_values.get(&field.key)? {
            QuickActionFieldValue::Int(secs) => Some(*secs),
            _ => None,
        }
    }

    fn on_flip_toggle(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(field) = self
            .declaration
            .live_settings
            .iter()
            .find(|setting| setting.field.key == key)
            .map(|setting| setting.field.clone())
        else {
            return;
        };
        let on = !self.toggle_value(&field);
        self.adjust_live(key, QuickActionFieldValue::Toggle(on), cx);
    }

    fn on_pick_interval(&mut self, key: String, secs: i64, cx: &mut Context<Self>) {
        self.adjust_live(key, QuickActionFieldValue::Int(secs), cx);
    }

    pub(super) fn live_rows(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let count = self.declaration.live_settings.len();
        self.declaration
            .live_settings
            .iter()
            .enumerate()
            .filter_map(|(index, setting)| {
                let last = index + 1 == count;
                match setting.field.kind {
                    QuickActionFieldKind::Toggle => {
                        Some(self.toggle_row(setting, last, palette, cx))
                    }
                    QuickActionFieldKind::Int { min, max } => {
                        self.interval_row(setting, (min, max), last, palette, cx)
                    }
                    _ => None,
                }
            })
            .collect()
    }

    fn labels(&self, setting: &SetupLiveSetting, palette: &ForgePalette) -> RowLabels {
        RowLabels {
            glyph: setting.marker.map(|marker| marker_look(marker, palette)),
            label: user_text_string(&setting.field.label),
            hint: setting.field.hint.as_ref().map(user_text_string),
        }
    }

    fn toggle_row(
        &self,
        setting: &SetupLiveSetting,
        last: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let key = setting.field.key.clone();
        let control = toggle(self.toggle_value(&setting.field), palette).on_click(
            ElementId::Name(format!("{}-setup-{key}", self.launch.integration).into()),
            cx.listener(move |this, _: &ClickEvent, _, cx| this.on_flip_toggle(key.clone(), cx)),
        );
        setting_row(last, palette, density)
            .flex()
            .items_center()
            .justify_between()
            .child(row_labels(
                self.labels(setting, palette),
                palette,
                density,
                cx,
            ))
            .child(control)
            .into_any_element()
    }

    fn interval_row(
        &self,
        setting: &SetupLiveSetting,
        (min, max): (i64, i64),
        last: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self.interval_value(&setting.field)?;
        let density = cx.density();
        let segments = INTERVAL_PRESETS_SECS
            .iter()
            .copied()
            .filter(|secs| (min..=max).contains(secs))
            .map(|secs| {
                let key = setting.field.key.clone();
                segment(
                    ElementId::Name(
                        format!("{}-setup-{key}-{secs}", self.launch.integration).into(),
                    ),
                    interval_label(secs),
                    secs == current,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.on_pick_interval(key.clone(), secs, cx)
                    }),
                )
            })
            .collect();
        Some(
            setting_row(last, palette, density)
                .flex()
                .flex_col()
                .gap(spacing(Spacing::Xs, density))
                .child(row_labels(
                    self.labels(setting, palette),
                    palette,
                    density,
                    cx,
                ))
                .child(div().flex().child(segmented(segments, palette)))
                .into_any_element(),
        )
    }
}
