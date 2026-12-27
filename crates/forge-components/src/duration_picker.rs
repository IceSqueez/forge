use std::rc::Rc;

use gpui::{
    App, AppContext, ClickEvent, Context, ElementId, Entity, Focusable, IntoElement, ParentElement,
    Rems, RenderOnce, SharedString, Styled, Subscription, Window, div,
};

use crate::buttons::primary_button;
use crate::icons::Icon;
use crate::menu::{MenuItem, menu_divider, menu_header, menu_item, menu_panel};
use crate::palette::ForgePalette;
use crate::segmented::{segment, segmented};
use crate::text_input::{InputEvent, TextInput};
use crate::tokens::{FONT_XXS, Spacing, design_rems, spacing};
use crate::{ActivePresentation, tr};

const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 60 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: i64 = 24 * SECONDS_PER_HOUR;
const SECONDS_PER_WEEK: i64 = 7 * SECONDS_PER_DAY;
const PRESET_MINUTES: i64 = 10;
const PRESET_WEEKS: i64 = 2;

const DURATION_PRESETS: [i64; 5] = [
    PRESET_MINUTES * SECONDS_PER_MINUTE,
    SECONDS_PER_HOUR,
    SECONDS_PER_DAY,
    SECONDS_PER_WEEK,
    PRESET_WEEKS * SECONDS_PER_WEEK,
];

const AMOUNT_FIELD_WIDTH: Rems = design_rems(64.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurationPick {
    Seconds(i64),
    Permanent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DurationUnit {
    #[default]
    Minutes,
    Hours,
    Days,
}

impl DurationUnit {
    const ALL: [DurationUnit; 3] = [Self::Minutes, Self::Hours, Self::Days];

    const fn seconds(self) -> i64 {
        match self {
            Self::Minutes => SECONDS_PER_MINUTE,
            Self::Hours => SECONDS_PER_HOUR,
            Self::Days => SECONDS_PER_DAY,
        }
    }

    fn label(self) -> String {
        match self {
            Self::Minutes => tr!("duration_unit_minutes"),
            Self::Hours => tr!("duration_unit_hours"),
            Self::Days => tr!("duration_unit_days"),
        }
    }
}

fn custom_duration_seconds(amount: &str, unit: DurationUnit) -> Option<i64> {
    let amount = amount.trim().parse::<i64>().ok().filter(|n| *n >= 1)?;
    Some(amount.saturating_mul(unit.seconds()))
}

pub fn offered_presets(max_seconds: i64) -> impl Iterator<Item = i64> {
    DURATION_PRESETS
        .into_iter()
        .filter(move |seconds| *seconds <= max_seconds)
}

pub fn fmt_duration(seconds: i64) -> String {
    let seconds = seconds.max(1);
    let (key, count) = [
        ("fmt_duration_weeks", SECONDS_PER_WEEK),
        ("fmt_duration_days", SECONDS_PER_DAY),
        ("fmt_duration_hours", SECONDS_PER_HOUR),
        ("fmt_duration_minutes", SECONDS_PER_MINUTE),
    ]
    .into_iter()
    .find(|(_, unit)| seconds % unit == 0)
    .map_or(("fmt_duration_seconds", seconds), |(key, unit)| {
        (key, seconds / unit)
    });
    tr!(key, count = count)
}

type PickHandler = Rc<dyn Fn(DurationPick, &mut Window, &mut App) + 'static>;

struct CustomDraft {
    amount: Entity<TextInput>,
    unit: DurationUnit,
    open: bool,
    submit: Option<PickHandler>,
    _amount_sub: Subscription,
}

impl CustomDraft {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let amount = cx.new(|cx| TextInput::new(tr!("duration_amount_placeholder"), cx).compact());
        let amount_sub = cx.subscribe_in(
            &amount,
            window,
            |draft, _, event: &InputEvent, window, cx| match event {
                InputEvent::Changed(_) => cx.notify(),
                InputEvent::Submitted(_) => {
                    if let (Some(submit), Some(seconds)) =
                        (draft.submit.clone(), draft.requested_seconds(cx))
                    {
                        submit(DurationPick::Seconds(seconds), window, cx);
                    }
                }
                InputEvent::Cancelled => {
                    draft.open = false;
                    cx.notify();
                }
                InputEvent::Blurred(_) => {}
            },
        );
        Self {
            amount,
            unit: DurationUnit::default(),
            open: false,
            submit: None,
            _amount_sub: amount_sub,
        }
    }

    fn requested_seconds(&self, cx: &App) -> Option<i64> {
        custom_duration_seconds(self.amount.read(cx).content(), self.unit)
    }
}

#[derive(IntoElement)]
pub struct DurationPicker {
    id: ElementId,
    title: Option<SharedString>,
    timeout_max_seconds: Option<i64>,
    permanent: bool,
    limit_hint: SharedString,
    on_pick: Option<PickHandler>,
    palette: ForgePalette,
}

pub fn duration_picker(id: impl Into<ElementId>, palette: &ForgePalette) -> DurationPicker {
    DurationPicker {
        id: id.into(),
        title: None,
        timeout_max_seconds: None,
        permanent: false,
        limit_hint: SharedString::default(),
        on_pick: None,
        palette: *palette,
    }
}

impl DurationPicker {
    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn timeouts_up_to(
        mut self,
        max_seconds: Option<i64>,
        limit_hint: impl Into<SharedString>,
    ) -> Self {
        self.timeout_max_seconds = max_seconds.map(|max| max.max(1));
        self.limit_hint = limit_hint.into();
        self
    }

    #[must_use]
    pub fn permanent(mut self, offered: bool) -> Self {
        self.permanent = offered;
        self
    }

    #[must_use]
    pub fn on_pick(
        mut self,
        handler: impl Fn(DurationPick, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    fn pick_listener(
        &self,
        pick: DurationPick,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on_pick = self.on_pick.clone();
        move |_, window, cx| {
            if let Some(on_pick) = &on_pick {
                on_pick(pick, window, cx);
            }
        }
    }

    fn child_id(&self, suffix: impl Into<SharedString>) -> ElementId {
        ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), suffix.into())
    }

    fn entries(&self, draft: &Entity<CustomDraft>, custom_open: bool) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if let Some(title) = self.title.clone() {
            items.push(menu_header(title));
        }
        if let Some(max) = self.timeout_max_seconds {
            for seconds in offered_presets(max) {
                items.push(
                    menu_item(
                        self.child_id(format!("preset-{seconds}")),
                        fmt_duration(seconds),
                        self.pick_listener(DurationPick::Seconds(seconds)),
                    )
                    .icon(Icon::Clock)
                    .into(),
                );
            }
        }
        if self.permanent {
            if !items.is_empty() {
                items.push(menu_divider());
            }
            items.push(
                menu_item(
                    self.child_id("permanent"),
                    tr!("duration_permanent"),
                    self.pick_listener(DurationPick::Permanent),
                )
                .icon(Icon::BellOff)
                .color(self.palette.danger)
                .into(),
            );
        }
        if self.timeout_max_seconds.is_some() && !custom_open {
            items.push(menu_divider());
            let draft = draft.clone();
            items.push(
                menu_item(
                    self.child_id("custom"),
                    tr!("duration_other"),
                    move |_, window, cx| {
                        let amount = draft.update(cx, |draft, cx| {
                            draft.open = true;
                            cx.notify();
                            draft.amount.focus_handle(cx)
                        });
                        window.focus(&amount, cx);
                    },
                )
                .icon(Icon::Pencil)
                .into(),
            );
        }
        items
    }

    fn custom_form(
        &self,
        draft: &Entity<CustomDraft>,
        max_seconds: i64,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let density = cx.density();
        let state = draft.read(cx);
        let requested = state.requested_seconds(cx);
        let applied = requested.map(|seconds| seconds.min(max_seconds));
        let over_limit = requested.is_some_and(|seconds| seconds > max_seconds);

        let units = DurationUnit::ALL
            .into_iter()
            .map(|unit| {
                let draft = draft.clone();
                segment(
                    self.child_id(format!("unit-{unit:?}")),
                    unit.label(),
                    state.unit == unit,
                    move |_, _, cx| {
                        draft.update(cx, |draft, cx| {
                            draft.unit = unit;
                            cx.notify();
                        });
                    },
                )
            })
            .collect();

        let hint_ink = if over_limit {
            self.palette.warning
        } else {
            self.palette.text_faint
        };
        let apply_label = applied.map_or_else(
            || tr!("duration_apply_empty"),
            |seconds| tr!("duration_apply", duration = fmt_duration(seconds)),
        );
        let on_pick = self.on_pick.clone();
        let apply = primary_button(apply_label, &self.palette)
            .full_width()
            .disabled(applied.is_none())
            .on_click(self.child_id("apply"), move |_, window, cx| {
                if let (Some(on_pick), Some(seconds)) = (&on_pick, applied) {
                    on_pick(DurationPick::Seconds(seconds), window, cx);
                }
            });

        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .pt(spacing(Spacing::Xs, density))
            .px(spacing(Spacing::Sm, density))
            .pb(spacing(Spacing::Sm, density))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(
                        div()
                            .w(AMOUNT_FIELD_WIDTH)
                            .flex_none()
                            .child(state.amount.clone()),
                    )
                    .child(segmented(units, &self.palette)),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XXS)
                    .text_color(hint_ink)
                    .child(self.limit_hint.clone()),
            )
            .child(apply)
    }
}

impl RenderOnce for DurationPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let draft = window.use_keyed_state(self.child_id("draft"), cx, CustomDraft::new);
        let custom_open = draft.read(cx).open;
        let submit = self
            .on_pick
            .clone()
            .zip(self.timeout_max_seconds)
            .map(|(on_pick, max)| {
                let submit: PickHandler = Rc::new(move |pick, window, cx| {
                    let pick = match pick {
                        DurationPick::Seconds(seconds) => DurationPick::Seconds(seconds.min(max)),
                        DurationPick::Permanent => DurationPick::Permanent,
                    };
                    on_pick(pick, window, cx);
                });
                submit
            });
        draft.update(cx, |draft, _| draft.submit = submit);

        let panel = menu_panel(self.entries(&draft, custom_open), &self.palette, cx);
        match self.timeout_max_seconds.filter(|_| custom_open) {
            Some(max) => panel.child(self.custom_form(&draft, max, cx)),
            None => panel,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{DurationUnit, custom_duration_seconds, fmt_duration, offered_presets};
    use crate::locale::{CatalogLanguage, install_thread_language};

    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;

    fn unmarked(text: String) -> String {
        text.replace(['\u{2068}', '\u{2069}'], "")
    }

    mod offered_presets {
        use super::*;

        #[rstest]
        #[case::at_two_weeks(2 * WEEK, vec![10 * MINUTE, HOUR, DAY, WEEK, 2 * WEEK])]
        #[case::under_two_weeks(2 * WEEK - 1, vec![10 * MINUTE, HOUR, DAY, WEEK])]
        #[case::at_week(WEEK, vec![10 * MINUTE, HOUR, DAY, WEEK])]
        #[case::at_day(DAY, vec![10 * MINUTE, HOUR, DAY])]
        #[case::under_day(DAY - 1, vec![10 * MINUTE, HOUR])]
        #[case::at_smallest(10 * MINUTE, vec![10 * MINUTE])]
        #[case::under_smallest(10 * MINUTE - 1, Vec::new())]
        #[case::unbounded(i64::MAX, vec![10 * MINUTE, HOUR, DAY, WEEK, 2 * WEEK])]
        fn keep_exactly_those_at_or_under_maximum(#[case] max: i64, #[case] expected: Vec<i64>) {
            assert_eq!(offered_presets(max).collect::<Vec<_>>(), expected);
        }
    }

    mod custom_duration_seconds {
        use super::*;

        #[rstest]
        #[case::one_minute("1", DurationUnit::Minutes, MINUTE)]
        #[case::ninety_minutes("90", DurationUnit::Minutes, 90 * MINUTE)]
        #[case::padded_hours(" 2 ", DurationUnit::Hours, 2 * HOUR)]
        #[case::days("3", DurationUnit::Days, 3 * DAY)]
        #[case::saturates_at_max("9223372036854775807", DurationUnit::Days, i64::MAX)]
        fn counts_whole_units(
            #[case] amount: &str,
            #[case] unit: DurationUnit,
            #[case] expected: i64,
        ) {
            assert_eq!(custom_duration_seconds(amount, unit), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::zero("0")]
        #[case::negative("-1")]
        #[case::decimal("1.5")]
        #[case::word("ten")]
        #[case::suffixed("5m")]
        #[case::overflow("99999999999999999999")]
        fn requests_nothing_for_non_positive_whole_number(#[case] amount: &str) {
            assert_eq!(custom_duration_seconds(amount, DurationUnit::Minutes), None);
        }
    }

    mod fmt_duration {
        use super::*;

        #[rstest]
        #[case::en_zero(CatalogLanguage::En, 0, "1 s")]
        #[case::en_seconds(CatalogLanguage::En, 45, "45 s")]
        #[case::en_seconds_not_whole_minute(CatalogLanguage::En, 90, "90 s")]
        #[case::en_minutes(CatalogLanguage::En, 10 * MINUTE, "10 min")]
        #[case::en_minutes_not_whole_hour(CatalogLanguage::En, 90 * MINUTE, "90 min")]
        #[case::en_hour(CatalogLanguage::En, HOUR, "1 h")]
        #[case::en_hours_not_whole_day(CatalogLanguage::En, 25 * HOUR, "25 h")]
        #[case::en_day(CatalogLanguage::En, DAY, "1 day")]
        #[case::en_days(CatalogLanguage::En, 2 * DAY, "2 days")]
        #[case::en_week(CatalogLanguage::En, WEEK, "1 week")]
        #[case::en_weeks(CatalogLanguage::En, 2 * WEEK, "2 weeks")]
        #[case::en_days_not_whole_week(CatalogLanguage::En, 8 * DAY, "8 days")]
        #[case::uk_seconds(CatalogLanguage::Uk, 45, "45 с")]
        #[case::uk_minutes(CatalogLanguage::Uk, 10 * MINUTE, "10 хв")]
        #[case::uk_hour(CatalogLanguage::Uk, HOUR, "1 год")]
        #[case::uk_day_one(CatalogLanguage::Uk, DAY, "1 день")]
        #[case::uk_days_few(CatalogLanguage::Uk, 2 * DAY, "2 дні")]
        #[case::uk_days_many(CatalogLanguage::Uk, 5 * DAY, "5 днів")]
        #[case::uk_days_eleven(CatalogLanguage::Uk, 11 * DAY, "11 днів")]
        #[case::uk_week_one(CatalogLanguage::Uk, WEEK, "1 тиждень")]
        #[case::uk_weeks_few(CatalogLanguage::Uk, 2 * WEEK, "2 тижні")]
        #[case::uk_weeks_many(CatalogLanguage::Uk, 5 * WEEK, "5 тижнів")]
        fn names_largest_unit_dividing_exactly(
            #[case] language: CatalogLanguage,
            #[case] seconds: i64,
            #[case] expected: &str,
        ) {
            install_thread_language(language, &[]);

            assert_eq!(unmarked(fmt_duration(seconds)), expected);
        }
    }
}
