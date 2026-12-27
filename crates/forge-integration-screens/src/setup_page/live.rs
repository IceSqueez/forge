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
        let as_toggle = |value: Option<&QuickActionFieldValue>| match value {
            Some(QuickActionFieldValue::Toggle(on)) => Some(*on),
            _ => None,
        };
        as_toggle(self.live_values.get(&field.key))
            .or_else(|| as_toggle(field.default.as_ref()))
            .unwrap_or(false)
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

#[cfg(test)]
mod tests {
    use forge_platform_core::{SetupDeclaration, SetupFailure, StoredSetup};
    use gpui::TestAppContext;
    use rstest::rstest;

    use super::super::SetupMode;
    use super::super::tests::shown::shown_page;
    use super::super::tests::{Mounted, mounted, plain_field, settle, text};
    use super::*;
    use crate::test_support::{ScriptedSetup, error_toasts, install_language};

    const FLAG: &str = "auto_reconnect";
    const POLL: &str = "poll_secs";
    const POLL_MIN_SECS: i64 = 15;
    const POLL_MAX_SECS: i64 = 60;

    fn live(field: QuickActionField) -> SetupDeclaration {
        SetupDeclaration {
            live_settings: vec![SetupLiveSetting {
                field,
                marker: None,
            }],
            ..SetupDeclaration::default()
        }
    }

    fn poll_setting() -> QuickActionField {
        plain_field(
            POLL,
            QuickActionFieldKind::Int {
                min: POLL_MIN_SECS,
                max: POLL_MAX_SECS,
            },
        )
    }

    fn polling(setup: ScriptedSetup) -> ScriptedSetup {
        setup.storing(StoredSetup {
            live_values: [(POLL.to_owned(), QuickActionFieldValue::Int(POLL_MIN_SECS))].into(),
            ..StoredSetup::default()
        })
    }

    fn picked_interval(cx: &mut TestAppContext, setup: ScriptedSetup, secs: i64) -> Mounted {
        let mounted = mounted(cx, polling(setup));
        mounted.page.update(cx, |page, cx| {
            page.on_pick_interval(POLL.to_owned(), secs, cx)
        });
        settle(cx, &mounted.rt);
        mounted
    }

    #[gpui::test]
    fn picked_interval_is_sent_to_setup(cx: &mut TestAppContext) {
        let mounted = picked_interval(cx, ScriptedSetup::declaring(live(poll_setting())), 30);

        assert_eq!(
            mounted.setup.adjustments(),
            vec![(POLL.to_owned(), QuickActionFieldValue::Int(30))]
        );
    }

    #[gpui::test]
    fn applied_interval_replaces_requested_one(cx: &mut TestAppContext) {
        let mounted = picked_interval(
            cx,
            ScriptedSetup::declaring(live(poll_setting()))
                .adjusts_to(Ok(QuickActionFieldValue::Int(POLL_MAX_SECS))),
            30,
        );

        assert_eq!(
            mounted
                .page
                .read_with(cx, |page, _| page.interval_value(&poll_setting())),
            Some(POLL_MAX_SECS)
        );
    }

    #[gpui::test]
    fn refused_setting_toasts_error(cx: &mut TestAppContext) {
        let _mounted = picked_interval(
            cx,
            ScriptedSetup::declaring(live(poll_setting()))
                .adjusts_to(Err(SetupFailure::new(text("settings store is read-only")))),
            30,
        );

        assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
    }

    #[rstest]
    #[case::stored_on(Some(QuickActionFieldValue::Toggle(true)), None, false)]
    #[case::stored_off(Some(QuickActionFieldValue::Toggle(false)), Some(true), true)]
    #[case::default_on(None, Some(true), false)]
    #[case::nothing_known(None, None, true)]
    #[case::non_toggle_stored_default_on(Some(QuickActionFieldValue::Int(1)), Some(true), false)]
    #[case::non_toggle_stored_default_off(Some(QuickActionFieldValue::Int(1)), Some(false), true)]
    fn flipping_toggle_sends_opposite_of_shown_value(
        #[case] stored: Option<QuickActionFieldValue>,
        #[case] default: Option<bool>,
        #[case] sent: bool,
    ) {
        let mut cx = TestAppContext::single();
        let field = QuickActionField {
            default: default.map(QuickActionFieldValue::Toggle),
            ..plain_field(FLAG, QuickActionFieldKind::Toggle)
        };
        let stored = StoredSetup {
            live_values: stored
                .map(|value| (FLAG.to_owned(), value))
                .into_iter()
                .collect(),
            ..StoredSetup::default()
        };
        let mounted = mounted(
            &mut cx,
            ScriptedSetup::declaring(live(field)).storing(stored),
        );

        mounted
            .page
            .update(&mut cx, |page, cx| page.on_flip_toggle(FLAG.to_owned(), cx));
        settle(&mut cx, &mounted.rt);

        assert_eq!(
            mounted.setup.adjustments(),
            vec![(FLAG.to_owned(), QuickActionFieldValue::Toggle(sent))]
        );
    }

    #[rstest]
    #[case::under_one_minute(59)]
    #[case::not_whole_minutes(90)]
    fn interval_label_counts_seconds_when_not_whole_minutes(#[case] secs: i64) {
        install_language(forge_storage::Language::En);

        assert_eq!(
            interval_label(secs),
            tr!("integration_setup_interval_seconds", seconds = secs)
        );
    }

    #[rstest]
    #[case::one_minute(60, 1)]
    #[case::several_minutes(300, 5)]
    fn interval_label_counts_minutes_when_whole(#[case] secs: i64, #[case] minutes: i64) {
        install_language(forge_storage::Language::En);

        assert_eq!(
            interval_label(secs),
            tr!("integration_setup_interval_minutes", minutes = minutes)
        );
    }

    #[rstest]
    #[case::below_min(10, false)]
    #[case::at_min(POLL_MIN_SECS, true)]
    #[case::at_max(POLL_MAX_SECS, true)]
    #[case::above_max(120, false)]
    fn interval_row_offers_presets_within_range(#[case] secs: i64, #[case] offered: bool) {
        let texts = shown_page(
            polling(ScriptedSetup::declaring(live(poll_setting()))),
            SetupMode::Connect,
            |_, _| {},
        );

        install_language(forge_storage::Language::En);
        assert_eq!(texts.shows(&interval_label(secs)), offered);
    }

    #[test]
    fn interval_row_is_hidden_until_value_is_known() {
        let texts = shown_page(
            ScriptedSetup::declaring(live(poll_setting())),
            SetupMode::Connect,
            |_, _| {},
        );

        install_language(forge_storage::Language::En);
        assert!(!texts.shows(&interval_label(POLL_MIN_SECS)));
    }
}
