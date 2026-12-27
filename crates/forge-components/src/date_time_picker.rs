use crate::key_activation::KeyActivated;
use crate::presentation::ActivePresentation;
use forge_types::{datetime_from_text, datetime_to_text};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, EventEmitter, Rems, SharedString, Window, div,
    prelude::*,
};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

use crate::buttons::icon_button;
use crate::buttons::{ghost_button_with_icon, primary_button, secondary_button};
use crate::date_display::{DateShape, fmt_calendar_date, fmt_day_period};
use crate::display_formats::{ClockStyle, FirstWeekday};
use crate::display_zone::{DisplayZone, WallTime};
use crate::icons::Icon;
use crate::palette::ForgePalette;
use crate::tokens::{
    BORDER_THIN, Density, FONT_SM, FONT_XS, FONT_XXS, Radius, Spacing, design_rems, radius, spacing,
};

const PANEL_W: Rems = design_rems(284.0);
const CELL: Rems = design_rems(34.0);
const NAV_BTN: Rems = design_rems(26.0);
const NAV_GLYPH: Rems = design_rems(14.0);
const STEPPER_W: Rems = design_rems(40.0);

const HOURS_PER_DAY: i32 = 24;
const HOURS_PER_HALF_DAY: u8 = 12;
const MINUTES_PER_HOUR: i32 = 60;

const DAYS_PER_WEEK: u8 = 7;

pub struct DateTimePickerLabels {
    pub now: SharedString,
    pub set: SharedString,
    pub cancel: SharedString,
}

#[derive(Debug, Clone)]
pub enum DateTimePickerEvent {
    Picked(SharedString),
    Dismissed,
}

pub struct DateTimePicker {
    labels: DateTimePickerLabels,
    year: i32,
    month: Month,
    day: u8,
    hour: u8,
    minute: u8,
    first_day: FirstWeekday,
    clock: ClockStyle,
    zone: DisplayZone,
    repeated: Option<RepeatedWallTime>,
    later_in_repeat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RepeatedWallTime {
    earlier: UtcOffset,
    later: UtcOffset,
}

impl EventEmitter<DateTimePickerEvent> for DateTimePicker {}

impl DateTimePicker {
    pub fn new(initial: Option<&str>, zone: DisplayZone, labels: DateTimePickerLabels) -> Self {
        let seed = initial
            .and_then(datetime_from_text)
            .unwrap_or_else(OffsetDateTime::now_utc);
        let mut picker = Self {
            labels,
            year: seed.year(),
            month: seed.month(),
            day: seed.day(),
            hour: seed.hour(),
            minute: seed.minute(),
            first_day: FirstWeekday::Monday,
            clock: ClockStyle::TwentyFourHour,
            zone,
            repeated: None,
            later_in_repeat: false,
        };
        picker.show_local(seed);
        picker
    }

    #[must_use]
    pub fn first_day(mut self, first_day: FirstWeekday) -> Self {
        self.first_day = first_day;
        self
    }

    #[must_use]
    pub fn clock(mut self, clock: ClockStyle) -> Self {
        self.clock = clock;
        self
    }

    fn show_local(&mut self, instant: OffsetDateTime) {
        let wall = self.zone.wall_clock(instant);
        self.show_wall(wall);
        self.later_in_repeat = false;
        self.settle(true);
        self.later_in_repeat = self
            .repeated
            .is_some_and(|repeated| repeated.later == wall.offset());
    }

    fn show_wall(&mut self, wall: OffsetDateTime) {
        self.year = wall.year();
        self.month = wall.month();
        self.day = wall.day();
        self.hour = wall.hour();
        self.minute = wall.minute();
    }

    fn wall(&self) -> Option<PrimitiveDateTime> {
        let date = Date::from_calendar_date(self.year, self.month, self.day).ok()?;
        let time = Time::from_hms(self.hour, self.minute, 0).ok()?;
        Some(PrimitiveDateTime::new(date, time))
    }

    fn wall_time(&self) -> Option<WallTime> {
        self.zone.resolve(self.wall()?)
    }

    fn settle(&mut self, forward: bool) {
        let resolved = self.wall_time();
        if let Some(WallTime::Skipped {
            first_valid,
            last_before,
        }) = resolved
        {
            self.show_wall(if forward { first_valid } else { last_before });
        }
        let repeated = match resolved {
            Some(WallTime::Repeated { earlier, later }) => Some(RepeatedWallTime {
                earlier: earlier.offset(),
                later: later.offset(),
            }),
            _ => None,
        };
        if repeated.is_none() {
            self.later_in_repeat = false;
        }
        self.repeated = repeated;
    }

    fn choose_repeat(&mut self, later: bool, cx: &mut Context<Self>) {
        self.later_in_repeat = later;
        cx.notify();
    }

    fn wall_time_label(&self) -> String {
        match self.clock {
            ClockStyle::TwentyFourHour => format!("{:02}:{:02}", self.hour, self.minute),
            ClockStyle::TwelveHour => format!(
                "{}:{:02} {}",
                self.displayed_hour(),
                self.minute,
                fmt_day_period(day_period_sample(self.is_after_noon()))
            ),
        }
    }

    fn repeat_choice_label(&self, offset: UtcOffset) -> String {
        format!("{} ({})", self.wall_time_label(), offset_label(offset))
    }

    fn is_after_noon(&self) -> bool {
        self.hour >= HOURS_PER_HALF_DAY
    }

    fn displayed_hour(&self) -> u8 {
        match self.clock {
            ClockStyle::TwentyFourHour => self.hour,
            ClockStyle::TwelveHour => match self.hour % HOURS_PER_HALF_DAY {
                0 => HOURS_PER_HALF_DAY,
                hour => hour,
            },
        }
    }

    fn first_of_month(&self) -> Option<Date> {
        Date::from_calendar_date(self.year, self.month, 1).ok()
    }

    fn month_title(&self) -> String {
        self.first_of_month()
            .map(|first| capitalized(fmt_calendar_date(DateShape::MonthYear, first)))
            .unwrap_or_default()
    }

    fn weekday_titles(&self) -> Vec<String> {
        let Some(first) = self.first_of_month() else {
            return Vec::new();
        };
        let week_start = first.saturating_sub(Duration::days(i64::from(self.leading_blanks())));
        (0..i64::from(DAYS_PER_WEEK))
            .map(|offset| {
                capitalized(fmt_calendar_date(
                    DateShape::WeekdayShort,
                    week_start.saturating_add(Duration::days(offset)),
                ))
            })
            .collect()
    }

    fn leading_blanks(&self) -> u8 {
        self.first_of_month()
            .map(|d| {
                (d.weekday().number_days_from_monday() + DAYS_PER_WEEK
                    - self.first_day.days_from_monday())
                    % DAYS_PER_WEEK
            })
            .unwrap_or(0)
    }

    fn clamp_day(&mut self) {
        let len = self.month.length(self.year);
        if self.day > len {
            self.day = len;
        }
    }

    fn prev_month(&mut self, cx: &mut Context<Self>) {
        if self.month == Month::January {
            self.year -= 1;
        }
        self.month = self.month.previous();
        self.clamp_day();
        self.settle(true);
        cx.notify();
    }

    fn next_month(&mut self, cx: &mut Context<Self>) {
        if self.month == Month::December {
            self.year += 1;
        }
        self.month = self.month.next();
        self.clamp_day();
        self.settle(true);
        cx.notify();
    }

    fn pick_day(&mut self, day: u8, cx: &mut Context<Self>) {
        self.day = day;
        self.settle(true);
        cx.notify();
    }

    fn step_hour(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.hour = (i32::from(self.hour) + delta).rem_euclid(HOURS_PER_DAY) as u8;
        self.settle(delta >= 0);
        cx.notify();
    }

    fn set_day_period(&mut self, after_noon: bool, cx: &mut Context<Self>) {
        if self.is_after_noon() != after_noon {
            self.hour = (self.hour + HOURS_PER_HALF_DAY) % HOURS_PER_DAY as u8;
        }
        self.settle(true);
        cx.notify();
    }

    fn step_minute(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.minute = (i32::from(self.minute) + delta).rem_euclid(MINUTES_PER_HOUR) as u8;
        self.settle(delta >= 0);
        cx.notify();
    }

    fn set_now(&mut self, cx: &mut Context<Self>) {
        self.show_local(OffsetDateTime::now_utc());
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(value) = self.picked_instant() {
            cx.emit(DateTimePickerEvent::Picked(datetime_to_text(&value).into()));
        }
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        cx.emit(DateTimePickerEvent::Dismissed);
    }

    fn picked_instant(&self) -> Option<OffsetDateTime> {
        match self.wall_time()? {
            WallTime::Exact(instant) => Some(instant),
            WallTime::Repeated { earlier, later } => {
                Some(if self.later_in_repeat { later } else { earlier })
            }
            WallTime::Skipped { first_valid, .. } => Some(first_valid),
        }
    }

    fn render_month_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(nav_btn(
                "forge-dtp-prev",
                Icon::ChevronLeft,
                &p,
                cx.listener(|this, _: &ClickEvent, _, cx| this.prev_month(cx)),
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .text_color(p.text_primary)
                    .child(self.month_title()),
            )
            .child(nav_btn(
                "forge-dtp-next",
                Icon::ChevronRight,
                &p,
                cx.listener(|this, _: &ClickEvent, _, cx| this.next_month(cx)),
            ))
            .into_any_element()
    }

    fn render_weekday_header(&self, cx: &App) -> AnyElement {
        let p = cx.palette();
        let mut row = div().flex();
        for title in self.weekday_titles() {
            row = row.child(
                div()
                    .w(CELL)
                    .flex()
                    .justify_center()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(p.text_faint)
                    .child(title),
            );
        }
        row.into_any_element()
    }

    fn render_day_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let lead = self.leading_blanks();
        let len = self.month.length(self.year);

        let mut grid = div().flex().flex_wrap().w(CELL * f32::from(DAYS_PER_WEEK));
        for _ in 0..lead {
            grid = grid.child(div().size(CELL));
        }
        for day in 1..=len {
            let selected = day == self.day;
            let hover_bg = p.surface_overlay;
            grid = grid.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "forge-dtp-day-{day}"
                    ))))
                    .size(CELL)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius(Radius::Sm))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .cursor_pointer()
                    .when(selected, |c| c.bg(p.brand).text_color(p.base))
                    .when(!selected, |c| {
                        c.text_color(p.text_primary).hover(move |s| s.bg(hover_bg))
                    })
                    .key_activated(p.text_primary)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_day(day, cx)),
                    )
                    .child(day.to_string()),
            );
        }
        grid.into_any_element()
    }

    fn render_time(&self, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let p = cx.palette();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(spacing(Spacing::Sm, density))
            .child(self.render_stepper(
                "hour",
                self.displayed_hour(),
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_hour(1, cx)),
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_hour(-1, cx)),
                density,
                cx,
            ))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_SM)
                    .text_color(p.text_faint)
                    .child(":"),
            )
            .child(self.render_stepper(
                "minute",
                self.minute,
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_minute(1, cx)),
                cx.listener(|this, _: &ClickEvent, _, cx| this.step_minute(-1, cx)),
                density,
                cx,
            ))
            .when(self.clock == ClockStyle::TwelveHour, |row| {
                row.child(self.render_day_period(cx))
            })
            .into_any_element()
    }

    fn render_day_period(&self, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let after_noon = self.is_after_noon();
        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .child(self.render_day_period_option(false, !after_noon, cx))
            .child(self.render_day_period_option(true, after_noon, cx))
            .into_any_element()
    }

    fn render_day_period_option(
        &self,
        after_noon: bool,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let id = if after_noon {
            "forge-dtp-after-noon"
        } else {
            "forge-dtp-before-noon"
        };
        choice_chip(
            id,
            fmt_day_period(day_period_sample(after_noon)),
            selected,
            &cx.palette(),
            density,
            cx,
        )
        .w(STEPPER_W)
        .on_click(
            cx.listener(move |this, _: &ClickEvent, _, cx| this.set_day_period(after_noon, cx)),
        )
        .into_any_element()
    }

    fn render_repeat_choices(
        &self,
        repeated: RepeatedWallTime,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        div()
            .w_full()
            .flex()
            .gap(spacing(Spacing::Xs, density))
            .child(
                choice_chip(
                    "forge-dtp-repeat-earlier",
                    self.repeat_choice_label(repeated.earlier),
                    !self.later_in_repeat,
                    &cx.palette(),
                    density,
                    cx,
                )
                .flex_1()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.choose_repeat(false, cx))),
            )
            .child(
                choice_chip(
                    "forge-dtp-repeat-later",
                    self.repeat_choice_label(repeated.later),
                    self.later_in_repeat,
                    &cx.palette(),
                    density,
                    cx,
                )
                .flex_1()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.choose_repeat(true, cx))),
            )
            .into_any_element()
    }

    fn render_stepper(
        &self,
        id: &str,
        value: u8,
        on_up: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_down: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let p = cx.palette();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(nav_btn(
                ElementId::Name(SharedString::from(format!("forge-dtp-{id}-up"))),
                Icon::ChevronUp,
                &p,
                on_up,
            ))
            .child(
                div()
                    .w(STEPPER_W)
                    .flex()
                    .justify_center()
                    .font_family(cx.mono_family())
                    .text_size(FONT_SM)
                    .text_color(p.text_primary)
                    .child(format!("{value:02}")),
            )
            .child(nav_btn(
                ElementId::Name(SharedString::from(format!("forge-dtp-{id}-down"))),
                Icon::ChevronDown,
                &p,
                on_down,
            ))
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let p = cx.palette();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(Spacing::Xs, density))
            .child(
                ghost_button_with_icon(Icon::Clock, self.labels.now.clone(), &p).on_click(
                    "forge-dtp-now",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.set_now(cx)),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(secondary_button(self.labels.cancel.clone(), &p).on_click(
                        "forge-dtp-cancel",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx)),
                    ))
                    .child(primary_button(self.labels.set.clone(), &p).on_click(
                        "forge-dtp-set",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
                    )),
            )
            .into_any_element()
    }
}

impl Render for DateTimePicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let p = cx.palette();
        div()
            .occlude()
            .w(PANEL_W)
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .p(spacing(Spacing::Sm, density))
            .bg(p.elevated)
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(p.border_input)
            .child(self.render_month_nav(cx))
            .child(self.render_weekday_header(cx))
            .child(self.render_day_grid(cx))
            .child(div().w_full().h(BORDER_THIN).bg(p.border_regular))
            .child(self.render_time(cx))
            .when_some(self.repeated, |panel, repeated| {
                panel.child(self.render_repeat_choices(repeated, cx))
            })
            .child(self.render_footer(cx))
    }
}

fn nav_btn(
    id: impl Into<ElementId>,
    glyph: Icon,
    palette: &ForgePalette,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    icon_button(glyph, palette)
        .square(NAV_BTN)
        .glyph_size(NAV_GLYPH)
        .ink(palette.text_secondary)
        .hover_fill(palette.surface_overlay)
        .focus_ring(palette.text_primary)
        .on_click(id, handler)
        .into_any_element()
}

fn day_period_sample(after_noon: bool) -> Time {
    let hour = if after_noon { HOURS_PER_HALF_DAY } else { 0 };
    Time::from_hms(hour, 0, 0).unwrap_or(Time::MIDNIGHT)
}

fn choice_chip(
    id: &'static str,
    label: String,
    selected: bool,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let p = *palette;
    let hover_bg = p.surface_overlay;
    div()
        .id(id)
        .flex()
        .justify_center()
        .py(spacing(Spacing::Xxs, density))
        .rounded(radius(Radius::Sm))
        .font_family(cx.mono_family())
        .text_size(FONT_XS)
        .key_activated(p.text_primary)
        .cursor_pointer()
        .when(selected, |c| c.bg(p.brand).text_color(p.base))
        .when(!selected, |c| {
            c.text_color(p.text_secondary)
                .hover(move |s| s.bg(hover_bg))
        })
        .child(label)
}

fn offset_label(offset: UtcOffset) -> String {
    let sign = if offset.is_negative() { '-' } else { '+' };
    format!(
        "{sign}{:02}:{:02}",
        offset.whole_hours().unsigned_abs(),
        offset.minutes_past_hour().unsigned_abs()
    )
}

fn capitalized(text: String) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::date_display::fmt_display;
    use crate::locale::{CatalogLanguage, set_thread_language};
    use crate::test_support::in_test_app;

    const WEST_OF_UTC_PROBE: &str = "FORGE_DATE_PICKER_WEST_OF_UTC_PROBE";
    const FIVE_HOURS_WEST_OF_UTC: &str = "EST5";
    const WEST_OF_UTC_TEST: &str =
        "date_time_picker::tests::month_title::keeps_month_in_zone_west_of_utc";

    mod month_title {
        use super::*;

        #[test]
        fn is_capitalized_stand_alone_name_in_calendar_order() {
            set_thread_language(CatalogLanguage::Uk);
            let titles = [
                Month::January,
                Month::February,
                Month::March,
                Month::April,
                Month::May,
                Month::June,
                Month::July,
                Month::August,
                Month::September,
                Month::October,
                Month::November,
                Month::December,
            ]
            .map(|month| picker(2026, month, FirstWeekday::Monday).month_title());

            assert_eq!(
                titles,
                [
                    "Січень 2026",
                    "Лютий 2026",
                    "Березень 2026",
                    "Квітень 2026",
                    "Травень 2026",
                    "Червень 2026",
                    "Липень 2026",
                    "Серпень 2026",
                    "Вересень 2026",
                    "Жовтень 2026",
                    "Листопад 2026",
                    "Грудень 2026",
                ]
            );
        }

        #[test]
        fn keeps_month_in_zone_west_of_utc() {
            if std::env::var_os(WEST_OF_UTC_PROBE).is_none() {
                let probe = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", WEST_OF_UTC_TEST])
                    .env("TZ", FIVE_HOURS_WEST_OF_UTC)
                    .env(WEST_OF_UTC_PROBE, "1")
                    .output()
                    .unwrap();
                assert!(
                    probe.status.success(),
                    "{}",
                    String::from_utf8_lossy(&probe.stdout)
                );
                return;
            }

            set_thread_language(CatalogLanguage::En);
            let first = Date::from_calendar_date(2026, Month::October, 1).unwrap();
            assert_eq!(
                (
                    fmt_display(DateShape::MonthYear, first.midnight().assume_utc()),
                    picker(2026, Month::October, FirstWeekday::Monday).month_title(),
                ),
                ("September 2026".to_owned(), "October 2026".to_owned())
            );
        }
    }

    #[test]
    fn year_outside_calendar_range_renders_empty_headers_instead_of_panicking() {
        let beyond = picker(10_000, Month::January, FirstWeekday::Monday);

        assert_eq!(
            (beyond.month_title(), beyond.weekday_titles()),
            (String::new(), Vec::<String>::new())
        );
    }

    fn picker(year: i32, month: Month, first_day: FirstWeekday) -> DateTimePicker {
        DateTimePicker {
            labels: DateTimePickerLabels {
                now: SharedString::default(),
                set: SharedString::default(),
                cancel: SharedString::default(),
            },
            year,
            month,
            day: 1,
            hour: 0,
            minute: 0,
            first_day,
            clock: ClockStyle::TwentyFourHour,
            zone: DisplayZone::fixed(UtcOffset::UTC),
            repeated: None,
            later_in_repeat: false,
        }
    }

    fn at_time(clock: ClockStyle, hour: u8, minute: u8) -> DateTimePicker {
        let mut at = picker(2026, Month::October, FirstWeekday::Monday);
        at.clock = clock;
        at.hour = hour;
        at.minute = minute;
        at
    }

    fn zone(name: &str) -> DisplayZone {
        DisplayZone::named(name).unwrap()
    }

    fn instant(text: &str) -> OffsetDateTime {
        datetime_from_text(text).unwrap()
    }

    fn showing(zone: DisplayZone, seed: &str) -> DateTimePicker {
        let mut shown = picker(2000, Month::January, FirstWeekday::Monday);
        shown.zone = zone;
        shown.show_local(instant(seed));
        shown
    }

    fn after(
        cx: &mut gpui::TestAppContext,
        start: DateTimePicker,
        act: impl FnOnce(&mut DateTimePicker, &mut Context<DateTimePicker>),
    ) -> DateTimePicker {
        let entity = cx.update(|cx| cx.new(|_| start));
        entity.update(cx, act);
        entity.read_with(cx, |p, _| DateTimePicker {
            labels: DateTimePickerLabels {
                now: p.labels.now.clone(),
                set: p.labels.set.clone(),
                cancel: p.labels.cancel.clone(),
            },
            zone: p.zone.clone(),
            ..*p
        })
    }

    fn hm(p: &DateTimePicker) -> (u8, u8) {
        (p.hour, p.minute)
    }

    mod displayed_hour {
        use super::*;

        #[rstest]
        #[case::midnight(0, 12)]
        #[case::one_am(1, 1)]
        #[case::eleven_am(11, 11)]
        #[case::noon(12, 12)]
        #[case::one_pm(13, 1)]
        #[case::eleven_pm(23, 11)]
        fn twelve_hour_clock_counts_one_to_twelve(#[case] hour: u8, #[case] shown: u8) {
            assert_eq!(
                at_time(ClockStyle::TwelveHour, hour, 0).displayed_hour(),
                shown
            );
        }

        #[rstest]
        #[case::midnight(0)]
        #[case::noon(12)]
        #[case::last_hour(23)]
        fn twenty_four_hour_clock_shows_stored_hour(#[case] hour: u8) {
            assert_eq!(
                at_time(ClockStyle::TwentyFourHour, hour, 0).displayed_hour(),
                hour
            );
        }
    }

    mod step_hour {
        use super::*;

        #[rstest]
        #[case::twelve_hour_into_noon(ClockStyle::TwelveHour, 11, 1, 12)]
        #[case::twelve_hour_out_of_noon(ClockStyle::TwelveHour, 12, -1, 11)]
        #[case::twelve_hour_into_midnight(ClockStyle::TwelveHour, 23, 1, 0)]
        #[case::twelve_hour_out_of_midnight(ClockStyle::TwelveHour, 0, -1, 23)]
        #[case::twelve_hour_morning(ClockStyle::TwelveHour, 5, 1, 6)]
        #[case::twenty_four_hour_wraps_up(ClockStyle::TwentyFourHour, 23, 1, 0)]
        #[case::twenty_four_hour_wraps_down(ClockStyle::TwentyFourHour, 0, -1, 23)]
        #[case::twenty_four_hour_into_noon(ClockStyle::TwentyFourHour, 11, 1, 12)]
        fn moves_one_wall_clock_hour(
            #[case] clock: ClockStyle,
            #[case] start: u8,
            #[case] delta: i32,
            #[case] expected: u8,
        ) {
            in_test_app(move |cx| {
                let stepped = after(cx, at_time(clock, start, 30), |p, cx| {
                    p.step_hour(delta, cx)
                });

                assert_eq!(hm(&stepped), (expected, 30));
            });
        }
    }

    mod set_day_period {
        use super::*;

        #[rstest]
        #[case::midnight_to_noon(0, true, 12)]
        #[case::noon_to_midnight(12, false, 0)]
        #[case::morning_to_evening(9, true, 21)]
        #[case::evening_to_morning(21, false, 9)]
        fn moves_twelve_hours_keeping_minutes(
            #[case] start: u8,
            #[case] after_noon: bool,
            #[case] expected: u8,
        ) {
            in_test_app(move |cx| {
                let moved = after(cx, at_time(ClockStyle::TwelveHour, start, 47), |p, cx| {
                    p.set_day_period(after_noon, cx)
                });

                assert_eq!(hm(&moved), (expected, 47));
            });
        }

        #[rstest]
        #[case::midnight(0, false)]
        #[case::before_noon(11, false)]
        #[case::noon(12, true)]
        #[case::before_midnight(23, true)]
        fn keeps_time_when_period_already_shown(#[case] start: u8, #[case] after_noon: bool) {
            in_test_app(move |cx| {
                let kept = after(cx, at_time(ClockStyle::TwelveHour, start, 15), |p, cx| {
                    p.set_day_period(after_noon, cx)
                });

                assert_eq!(hm(&kept), (start, 15));
            });
        }
    }

    mod picked_instant {
        use super::*;

        #[rstest]
        #[case::kyiv_summer("Europe/Kyiv", "2026-10-21T14:30:00+03:00")]
        #[case::kyiv_after_spring_gap("Europe/Kyiv", "2026-03-29T01:00:00Z")]
        #[case::kyiv_before_spring_gap("Europe/Kyiv", "2026-03-29T00:59:00Z")]
        #[case::kyiv_earlier_repeat("Europe/Kyiv", "2026-10-25T00:30:00Z")]
        #[case::kyiv_later_repeat("Europe/Kyiv", "2026-10-25T01:30:00Z")]
        #[case::new_york_autumn("America/New_York", "2026-10-21T14:30:00-05:00")]
        #[case::new_york_earlier_repeat("America/New_York", "2026-11-01T05:30:00Z")]
        #[case::new_york_later_repeat("America/New_York", "2026-11-01T06:30:00Z")]
        #[case::new_york_year_end("America/New_York", "2026-12-31T23:59:00-05:00")]
        #[case::utc("UTC", "2026-10-21T14:30:00+00:00")]
        fn reads_back_as_seeded_instant(#[case] name: &str, #[case] seed: &str) {
            let picked = datetime_to_text(&showing(zone(name), seed).picked_instant().unwrap());

            assert_eq!(datetime_from_text(&picked), Some(instant(seed)), "{picked}");
        }

        #[rstest]
        #[case::kyiv_summer("Europe/Kyiv", "2026-10-21T11:30:00Z", "2026-10-21T14:30:00+03:00")]
        #[case::kyiv_winter("Europe/Kyiv", "2026-12-01T12:30:00Z", "2026-12-01T14:30:00+02:00")]
        #[case::new_york_summer(
            "America/New_York",
            "2026-10-21T19:30:00Z",
            "2026-10-21T15:30:00-04:00"
        )]
        #[case::new_york_winter(
            "America/New_York",
            "2026-12-01T19:30:00Z",
            "2026-12-01T14:30:00-05:00"
        )]
        fn writes_zone_offset_of_shown_wall_time(
            #[case] name: &str,
            #[case] seed: &str,
            #[case] expected: &str,
        ) {
            let picked = showing(zone(name), seed).picked_instant().unwrap();

            assert_eq!(datetime_to_text(&picked), expected);
        }
    }

    mod repeated_hour {
        use super::*;

        #[rstest]
        #[case::earlier("2026-10-25T00:30:00Z", false)]
        #[case::later("2026-10-25T01:30:00Z", true)]
        fn seeded_instant_shows_same_wall_time_with_its_choice(
            #[case] seed: &str,
            #[case] later: bool,
        ) {
            let shown = showing(zone("Europe/Kyiv"), seed);

            assert_eq!(
                (hm(&shown), shown.later_in_repeat, shown.repeated.is_some()),
                ((3, 30), later, true)
            );
        }

        #[rstest]
        #[case::kyiv(
            "Europe/Kyiv",
            "2026-10-25T00:30:00Z",
            "2026-10-25T03:30:00+03:00",
            "2026-10-25T03:30:00+02:00"
        )]
        #[case::new_york(
            "America/New_York",
            "2026-11-01T05:30:00Z",
            "2026-11-01T01:30:00-04:00",
            "2026-11-01T01:30:00-05:00"
        )]
        fn each_choice_emits_its_own_instant(
            #[case] name: &'static str,
            #[case] seed: &'static str,
            #[case] earlier: &'static str,
            #[case] later: &'static str,
        ) {
            in_test_app(move |cx| {
                let picked = [false, true].map(|choice| {
                    let chosen = after(cx, showing(zone(name), seed), |p, cx| {
                        p.choose_repeat(choice, cx)
                    });
                    datetime_to_text(&chosen.picked_instant().unwrap())
                });

                assert_eq!(picked, [earlier, later]);
            });
        }

        #[test]
        fn choices_are_labelled_with_their_offsets() {
            let shown = showing(zone("Europe/Kyiv"), "2026-10-25T00:30:00Z");
            let repeated = shown.repeated.unwrap();
            assert_eq!(
                [
                    shown.repeat_choice_label(repeated.earlier),
                    shown.repeat_choice_label(repeated.later)
                ],
                ["03:30 (+03:00)", "03:30 (+02:00)"]
            );
        }

        #[gpui::test]
        fn stepping_out_forgets_later_choice(cx: &mut gpui::TestAppContext) {
            let left = after(
                cx,
                showing(zone("Europe/Kyiv"), "2026-10-25T01:30:00Z"),
                |p, cx| p.step_hour(1, cx),
            );
            assert_eq!(
                (hm(&left), left.repeated, left.later_in_repeat),
                ((4, 30), None, false)
            );
        }
    }

    mod skipped_spring_time {
        use super::*;

        #[rstest]
        #[case::kyiv("Europe/Kyiv", "2026-03-29T00:30:00Z", "2026-03-29T04:00:00+03:00")]
        #[case::new_york(
            "America/New_York",
            "2026-03-08T06:30:00Z",
            "2026-03-08T03:00:00-04:00"
        )]
        fn forward_step_jumps_to_first_valid_minute(
            #[case] name: &'static str,
            #[case] seed: &'static str,
            #[case] expected: &'static str,
        ) {
            in_test_app(move |cx| {
                let stepped = after(cx, showing(zone(name), seed), |p, cx| p.step_hour(1, cx));

                assert_eq!(
                    datetime_to_text(&stepped.picked_instant().unwrap()),
                    expected
                );
            });
        }

        #[rstest]
        #[case::kyiv("Europe/Kyiv", "2026-03-29T01:30:00Z", "2026-03-29T02:59:00+02:00")]
        #[case::new_york(
            "America/New_York",
            "2026-03-08T07:30:00Z",
            "2026-03-08T01:59:00-05:00"
        )]
        fn back_step_lands_on_last_valid_minute(
            #[case] name: &'static str,
            #[case] seed: &'static str,
            #[case] expected: &'static str,
        ) {
            in_test_app(move |cx| {
                let stepped = after(cx, showing(zone(name), seed), |p, cx| p.step_hour(-1, cx));

                assert_eq!(
                    datetime_to_text(&stepped.picked_instant().unwrap()),
                    expected
                );
            });
        }

        #[gpui::test]
        fn picked_day_moves_to_first_valid_minute(cx: &mut gpui::TestAppContext) {
            let picked = after(
                cx,
                showing(zone("Europe/Kyiv"), "2026-03-28T01:30:00Z"),
                |p, cx| p.pick_day(29, cx),
            );

            assert_eq!(
                datetime_to_text(&picked.picked_instant().unwrap()),
                "2026-03-29T04:00:00+03:00"
            );
        }
    }

    #[rstest]
    #[case::monday(FirstWeekday::Monday, ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Нд"])]
    #[case::sunday(FirstWeekday::Sunday, ["Нд", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"])]
    #[case::saturday(FirstWeekday::Saturday, ["Сб", "Нд", "Пн", "Вт", "Ср", "Чт", "Пт"])]
    fn weekday_headers_start_on_chosen_first_day_in_installed_language(
        #[case] first_day: FirstWeekday,
        #[case] expected: [&str; 7],
    ) {
        set_thread_language(CatalogLanguage::Uk);

        assert_eq!(
            picker(2026, Month::October, first_day).weekday_titles(),
            expected
        );
    }

    #[rstest]
    #[case::october(Month::October, [3, 4, 5])]
    #[case::june(Month::June, [0, 1, 2])]
    #[case::february(Month::February, [6, 0, 1])]
    #[case::august(Month::August, [5, 6, 0])]
    fn day_grid_offsets_first_of_month_from_chosen_first_day(
        #[case] month: Month,
        #[case] blanks: [u8; 3],
    ) {
        let shown = [
            FirstWeekday::Monday,
            FirstWeekday::Sunday,
            FirstWeekday::Saturday,
        ]
        .map(|first_day| picker(2026, month, first_day).leading_blanks());

        assert_eq!(shown, blanks);
    }
}
