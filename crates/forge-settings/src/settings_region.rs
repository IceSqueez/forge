use forge_components::design_rems;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, ClockStyle, DateDisplay, DateFormatChoice, DateShape, DisplayFormatChoices,
    DisplayFormats, FirstWeekday, ForgePalette, FormatChoice, FormatOption, Region, choice_trigger,
    drive_overlay_focus, dropdown, dropdown_list, dropdown_row, setting_row, setting_rows, tr,
    ui_names_language,
};
use forge_storage::settings::core_settings;
use forge_storage::{OptionalText, Setting, SettingsRepo, write_setting};
use forge_types::PatternZone;
use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, Rems, SharedString, Window, div, prelude::*,
};
use time::OffsetDateTime;

use forge_ui_base::KeyedSnapshotWriters;
use forge_ui_base::apply_display_formats;

const SELECT_WIDTH: Rems = design_rems(240.0);

#[derive(Debug, Clone, Copy, PartialEq)]
enum RegionRow {
    Region,
    DateFormat,
    TimeFormat,
    FirstDay,
}

impl RegionRow {
    const ALL: &[RegionRow] = &[
        RegionRow::Region,
        RegionRow::DateFormat,
        RegionRow::TimeFormat,
        RegionRow::FirstDay,
    ];

    fn title_key(self) -> &'static str {
        match self {
            RegionRow::Region => "settings_region_region",
            RegionRow::DateFormat => "settings_region_date_format",
            RegionRow::TimeFormat => "settings_region_time_format",
            RegionRow::FirstDay => "settings_region_first_day",
        }
    }

    fn id(self) -> &'static str {
        match self {
            RegionRow::Region => "region",
            RegionRow::DateFormat => "date-format",
            RegionRow::TimeFormat => "time-format",
            RegionRow::FirstDay => "first-day",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegionPick {
    Region(Region),
    DateFormat(FormatChoice<DateFormatChoice>),
    TimeFormat(FormatChoice<ClockStyle>),
    FirstDay(FormatChoice<FirstWeekday>),
}

#[derive(Debug)]
struct RegionOption {
    label: String,
    sample: Option<String>,
    pick: RegionPick,
}

pub(crate) struct SettingsRegionView {
    settings: Arc<dyn SettingsRepo>,
    writers: KeyedSnapshotWriters<std::mem::Discriminant<RegionPick>>,
    choices: DisplayFormatChoices,
    open: Option<RegionRow>,
    overlay_focus: FocusHandle,
    focus_restore: Option<FocusHandle>,
}

impl SettingsRegionView {
    pub(crate) fn new(
        settings: Arc<dyn SettingsRepo>,
        rt_handle: tokio::runtime::Handle,
        choices: DisplayFormatChoices,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            settings,
            writers: KeyedSnapshotWriters::new(&rt_handle),
            choices,
            open: None,
            overlay_focus: cx.focus_handle(),
            focus_restore: None,
        }
    }

    fn toggle_menu(&mut self, row: RegionRow, cx: &mut Context<Self>) {
        self.open = if self.open == Some(row) {
            None
        } else {
            Some(row)
        };
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            cx.notify();
        }
    }

    fn apply_pick(
        &mut self,
        pick: RegionPick,
    ) -> Option<(&'static Setting<OptionalText>, &'static str)> {
        let before = self.choices;
        let write = match pick {
            RegionPick::Region(region) => {
                self.choices.region = region;
                (&core_settings::REGION, region.code())
            }
            RegionPick::DateFormat(choice) => {
                self.choices.date_format = choice;
                (&core_settings::DATE_FORMAT, choice.code())
            }
            RegionPick::TimeFormat(choice) => {
                self.choices.clock = choice;
                (&core_settings::TIME_FORMAT, choice.code())
            }
            RegionPick::FirstDay(choice) => {
                self.choices.first_day = choice;
                (&core_settings::FIRST_DAY_OF_WEEK, choice.code())
            }
        };
        (self.choices != before).then_some(write)
    }

    fn pick(&mut self, pick: RegionPick, cx: &mut Context<Self>) {
        self.open = None;
        let writer_key = std::mem::discriminant(&pick);
        if let Some((setting, code)) = self.apply_pick(pick) {
            apply_display_formats(self.choices, cx);
            let settings = Arc::clone(&self.settings);
            self.writers.write_reporting(
                writer_key,
                async move { write_setting(settings.as_ref(), setting, &Some(code.to_owned())).await },
                tr!("settings_region_persist_failed"),
                cx,
            );
            cx.refresh_windows();
        }
        cx.notify();
    }

    fn sample_display(&self, formats: DisplayFormats) -> DateDisplay {
        DateDisplay::new(formats, ui_names_language(), PatternZone::Local)
    }

    fn date_sample(&self, date_format: DateFormatChoice, now: OffsetDateTime) -> String {
        let formats = DisplayFormats {
            date_format,
            ..self.choices.resolve()
        };
        self.sample_display(formats).format(DateShape::Date, now)
    }

    fn time_sample(&self, clock: ClockStyle, now: OffsetDateTime) -> String {
        let formats = DisplayFormats {
            clock,
            ..self.choices.resolve()
        };
        self.sample_display(formats).format(DateShape::Time, now)
    }

    fn option_label(&self, pick: RegionPick, now: OffsetDateTime) -> String {
        let defaults = self.choices.region.defaults();
        match pick {
            RegionPick::Region(region) => tr!(region.name_key()),
            RegionPick::DateFormat(FormatChoice::Fixed(choice)) => self.date_sample(choice, now),
            RegionPick::DateFormat(FormatChoice::RegionDefault) => tr!(
                "settings_region_default",
                value = self.date_sample(defaults.date_format, now)
            ),
            RegionPick::TimeFormat(FormatChoice::Fixed(clock)) => tr!(clock.label_key()),
            RegionPick::TimeFormat(FormatChoice::RegionDefault) => tr!(
                "settings_region_default",
                value = tr!(defaults.clock.label_key())
            ),
            RegionPick::FirstDay(FormatChoice::Fixed(day)) => tr!(day.label_key()),
            RegionPick::FirstDay(FormatChoice::RegionDefault) => tr!(
                "settings_region_default",
                value = tr!(defaults.first_day.label_key())
            ),
        }
    }

    fn option_sample(&self, pick: RegionPick, now: OffsetDateTime) -> Option<String> {
        match pick {
            RegionPick::TimeFormat(choice) => {
                Some(self.time_sample(choice.resolve(self.choices.region.defaults().clock), now))
            }
            _ => None,
        }
    }

    fn current_pick(&self, row: RegionRow) -> RegionPick {
        match row {
            RegionRow::Region => RegionPick::Region(self.choices.region),
            RegionRow::DateFormat => RegionPick::DateFormat(self.choices.date_format),
            RegionRow::TimeFormat => RegionPick::TimeFormat(self.choices.clock),
            RegionRow::FirstDay => RegionPick::FirstDay(self.choices.first_day),
        }
    }

    fn picks(row: RegionRow) -> Vec<RegionPick> {
        match row {
            RegionRow::Region => Region::ALL.into_iter().map(RegionPick::Region).collect(),
            RegionRow::DateFormat => format_picks(RegionPick::DateFormat),
            RegionRow::TimeFormat => format_picks(RegionPick::TimeFormat),
            RegionRow::FirstDay => format_picks(RegionPick::FirstDay),
        }
    }

    fn options(&self, row: RegionRow, now: OffsetDateTime) -> Vec<RegionOption> {
        Self::picks(row)
            .into_iter()
            .map(|pick| RegionOption {
                label: self.option_label(pick, now),
                sample: self.option_sample(pick, now),
                pick,
            })
            .collect()
    }

    fn select_control(
        &self,
        row: RegionRow,
        now: OffsetDateTime,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let current = self.current_pick(row);
        let trigger = choice_trigger(
            SharedString::from(format!("settings-region-{}-trigger", row.id())),
            self.option_label(current, now).into(),
            true,
            palette,
            cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_menu(row, cx)),
            density,
            cx,
        );
        let mut field = div()
            .relative()
            .w(SELECT_WIDTH)
            .min_w(SELECT_WIDTH)
            .max_w(SELECT_WIDTH)
            .child(trigger);
        if self.open == Some(row) {
            field = field.child(self.menu(row, current, now, palette, cx));
        }
        field.into_any_element()
    }

    fn menu(
        &self,
        row: RegionRow,
        current: RegionPick,
        now: OffsetDateTime,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut panel = dropdown_list(
            SharedString::from(format!("settings-region-{}-list", row.id())),
            palette,
        );
        for (idx, option) in self.options(row, now).into_iter().enumerate() {
            let pick = option.pick;
            panel = panel.child(
                dropdown_row(
                    (
                        SharedString::from(format!("settings-region-{}", row.id())),
                        idx,
                    ),
                    option.label,
                    palette,
                )
                .suffix(option.sample.map(SharedString::from))
                .current(pick == current)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick(pick, cx))),
            );
        }
        let view = cx.entity();
        dropdown(panel)
            .dismiss_on_escape(&self.overlay_focus)
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_menu(cx));
            })
            .into_any_element()
    }
}

fn format_picks<T: FormatOption>(wrap: fn(FormatChoice<T>) -> RegionPick) -> Vec<RegionPick> {
    std::iter::once(FormatChoice::RegionDefault)
        .chain(T::ALL.iter().copied().map(FormatChoice::Fixed))
        .map(wrap)
        .collect()
}

impl Render for SettingsRegionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive_overlay_focus(
            self.open.is_some(),
            &self.overlay_focus,
            &mut self.focus_restore,
            window,
            cx,
        );
        let palette = cx.palette();
        let density = cx.density();
        let now = OffsetDateTime::now_utc();
        let mut rows = setting_rows(&palette);
        for &row in RegionRow::ALL {
            let control = self.select_control(row, now, &palette, cx);
            rows = rows.row(setting_row(
                tr!(row.title_key()),
                None,
                control,
                &palette,
                density,
            ));
        }
        rows.in_card(&palette)
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{FOLLOW_REGION_CODE, active_display_formats};
    use forge_storage::SettingDisclosure::Verbatim;
    use forge_storage::SettingPortability::Portable;
    use forge_storage::settings::core_settings::{
        DATE_FORMAT, FIRST_DAY_OF_WEEK, REGION, TIME_FORMAT,
    };
    use forge_storage::test_support::{MemorySettings, StoredSettingRow};
    use forge_storage::{Language, RowClasses};
    use forge_types::RecoverMutex;
    use gpui::{Entity, TestAppContext};
    use time::{Date, Month, Time};

    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{in_test_app, install_presentation, pump, runtime, test_backend};

    static PROCESS_FORMATS_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn process_formats_turn() -> std::sync::MutexGuard<'static, ()> {
        PROCESS_FORMATS_TESTS.lock_recover()
    }

    fn noon() -> OffsetDateTime {
        OffsetDateTime::new_utc(
            Date::from_calendar_date(2026, Month::March, 15).unwrap(),
            Time::from_hms(12, 0, 0).unwrap(),
        )
    }

    fn plain(text: &str) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn digit_shape(text: &str) -> String {
        plain(text)
            .chars()
            .map(|c| if c.is_ascii_digit() { 'd' } else { c })
            .collect()
    }

    fn label_of(view: &SettingsRegionView, row: RegionRow, pick: RegionPick) -> String {
        view.options(row, noon())
            .into_iter()
            .find(|option| option.pick == pick)
            .map(|option| option.label)
            .unwrap()
    }

    fn mount(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        choices: DisplayFormatChoices,
    ) -> (
        Entity<SettingsRegionView>,
        tokio::sync::mpsc::UnboundedReceiver<(String, String)>,
    ) {
        install_presentation(cx);
        install_language(Language::En);
        let (backend, writes) = test_backend();
        let view = cx.update(|cx| {
            cx.new(|cx| {
                SettingsRegionView::new(backend.settings_repo(), rt.handle().clone(), choices, cx)
            })
        });
        (view, writes)
    }

    fn picked_live(cx: &mut TestAppContext, pick: RegionPick) -> Option<(String, String)> {
        let rt = runtime();
        let (view, mut writes) = mount(cx, &rt, DisplayFormatChoices::following(Region::Ukraine));

        view.update(cx, |view, cx| view.pick(pick, cx));
        pump(&rt);
        writes.try_recv().ok()
    }

    fn ymd() -> RegionPick {
        RegionPick::DateFormat(FormatChoice::Fixed(DateFormatChoice::YearMonthDay))
    }

    mod pick {
        use super::*;

        #[gpui::test]
        fn persists_format_code(cx: &mut TestAppContext) {
            let _turn = process_formats_turn();

            let written = picked_live(cx, ymd());

            assert_eq!(
                written,
                Some((DATE_FORMAT.name().to_owned(), "ymd".to_owned()))
            );
        }

        #[gpui::test]
        fn applies_format_live(cx: &mut TestAppContext) {
            let _turn = process_formats_turn();

            picked_live(cx, ymd());

            assert_eq!(
                (
                    active_display_formats().date_format,
                    cx.update(|cx| cx
                        .global::<forge_ui_base::LocaleState>()
                        .formats
                        .date_format),
                ),
                (
                    DateFormatChoice::YearMonthDay,
                    FormatChoice::Fixed(DateFormatChoice::YearMonthDay),
                )
            );
        }

        #[gpui::test]
        fn persists_region_code(cx: &mut TestAppContext) {
            let _turn = process_formats_turn();

            let written = picked_live(cx, RegionPick::Region(Region::UnitedStates));

            assert_eq!(written, Some((REGION.name().to_owned(), "US".to_owned())));
        }

        #[gpui::test]
        fn moves_region_default_rows_live(cx: &mut TestAppContext) {
            let _turn = process_formats_turn();

            picked_live(cx, RegionPick::Region(Region::UnitedStates));

            assert_eq!(
                active_display_formats(),
                DisplayFormatChoices::following(Region::UnitedStates).resolve()
            );
        }

        #[rstest]
        #[case::region(RegionPick::Region(Region::UnitedStates), REGION.name(), "US")]
        #[case::date(ymd(), DATE_FORMAT.name(), "ymd")]
        #[case::time(
            RegionPick::TimeFormat(FormatChoice::Fixed(ClockStyle::TwelveHour)),
            TIME_FORMAT.name(),
            "12h"
        )]
        #[case::first_day(
            RegionPick::FirstDay(FormatChoice::Fixed(FirstWeekday::Saturday)),
            FIRST_DAY_OF_WEEK.name(),
            "sat"
        )]
        fn stamps_declared_row_classes(
            #[case] pick: RegionPick,
            #[case] key: &'static str,
            #[case] value: &'static str,
        ) {
            let _turn = process_formats_turn();
            in_test_app(move |cx| {
                let rt = runtime();
                install_presentation(cx);
                install_language(Language::En);
                let memory = Arc::new(MemorySettings::new());
                let repo: Arc<dyn SettingsRepo> = memory.clone();
                let view = cx.update(|cx| {
                    cx.new(|cx| {
                        SettingsRegionView::new(
                            repo,
                            rt.handle().clone(),
                            DisplayFormatChoices::following(Region::Ukraine),
                            cx,
                        )
                    })
                });

                view.update(cx, |view, cx| view.pick(pick, cx));
                pump(&rt);

                assert_eq!(
                    memory.row(key),
                    Some(StoredSettingRow {
                        key: key.to_owned(),
                        value: value.to_owned(),
                        classes: RowClasses {
                            portability: Portable,
                            disclosure: Verbatim,
                        },
                    })
                );
            });
        }
    }

    mod apply_pick {
        use super::*;

        #[rstest]
        #[case::region(RegionPick::Region(Region::Ukraine))]
        #[case::date(RegionPick::DateFormat(FormatChoice::RegionDefault))]
        #[case::time(RegionPick::TimeFormat(FormatChoice::Fixed(ClockStyle::TwelveHour)))]
        #[case::first_day(RegionPick::FirstDay(FormatChoice::RegionDefault))]
        fn current_choice_writes_nothing(#[case] pick: RegionPick) {
            in_test_app(move |cx| {
                let rt = runtime();
                let mut choices = DisplayFormatChoices::following(Region::Ukraine);
                choices.clock = FormatChoice::Fixed(ClockStyle::TwelveHour);
                let (view, _writes) = mount(cx, &rt, choices);

                let write = view.update(cx, |view, _| view.apply_pick(pick));

                assert_eq!(write, None);
            });
        }

        #[rstest]
        #[case::time(RegionPick::TimeFormat(FormatChoice::RegionDefault), TIME_FORMAT.name())]
        #[case::first_day(RegionPick::FirstDay(FormatChoice::RegionDefault), FIRST_DAY_OF_WEEK.name())]
        fn region_default_stores_follow_code(#[case] pick: RegionPick, #[case] key: &'static str) {
            in_test_app(move |cx| {
                let rt = runtime();
                let mut choices = DisplayFormatChoices::following(Region::Ukraine);
                choices.clock = FormatChoice::Fixed(ClockStyle::TwelveHour);
                choices.first_day = FormatChoice::Fixed(FirstWeekday::Saturday);
                let (view, _writes) = mount(cx, &rt, choices);

                let write = view.update(cx, |view, _| view.apply_pick(pick));

                assert_eq!(
                    write.map(|(setting, code)| (setting.name(), code)),
                    Some((key, FOLLOW_REGION_CODE))
                );
            });
        }
    }

    mod options {
        use super::*;

        type Shape = fn(&str) -> String;

        fn label_across_region_change(
            row: RegionRow,
            pick: RegionPick,
            shape: Shape,
        ) -> (String, String) {
            let labels = std::rc::Rc::new(std::cell::RefCell::new(None));
            let read = std::rc::Rc::clone(&labels);
            in_test_app(move |cx| {
                let rt = runtime();
                let (view, _writes) =
                    mount(cx, &rt, DisplayFormatChoices::following(Region::Ukraine));

                let before = view.update(cx, |view, _| shape(&label_of(view, row, pick)));
                let after = view.update(cx, |view, _| {
                    view.apply_pick(RegionPick::Region(Region::UnitedStates));
                    shape(&label_of(view, row, pick))
                });
                *read.borrow_mut() = Some((before, after));
            });
            labels.take().expect("labels read")
        }

        #[rstest]
        #[case::date(
            RegionRow::DateFormat,
            RegionPick::DateFormat(FormatChoice::RegionDefault),
            digit_shape as Shape,
            "Region default (dd.dd.dddd)",
            "Region default (dd/dd/dddd)"
        )]
        #[case::time(
            RegionRow::TimeFormat,
            RegionPick::TimeFormat(FormatChoice::RegionDefault),
            plain as Shape,
            "Region default (24-hour)",
            "Region default (12-hour)"
        )]
        #[case::first_day(
            RegionRow::FirstDay,
            RegionPick::FirstDay(FormatChoice::RegionDefault),
            plain as Shape,
            "Region default (Monday)",
            "Region default (Sunday)"
        )]
        fn region_default_label_follows_region(
            #[case] row: RegionRow,
            #[case] pick: RegionPick,
            #[case] shape: Shape,
            #[case] before: &'static str,
            #[case] after: &'static str,
        ) {
            assert_eq!(
                label_across_region_change(row, pick, shape),
                (before.to_owned(), after.to_owned())
            );
        }

        #[test]
        fn manual_label_stays_across_region_change() {
            assert_eq!(
                label_across_region_change(RegionRow::DateFormat, ymd(), digit_shape),
                ("dddd-dd-dd".to_owned(), "dddd-dd-dd".to_owned())
            );
        }

        #[gpui::test]
        fn time_sample_uses_own_clock(cx: &mut TestAppContext) {
            let rt = runtime();
            let (view, _writes) = mount(cx, &rt, DisplayFormatChoices::following(Region::Ukraine));

            let samples = view.update(cx, |view, _| {
                view.options(RegionRow::TimeFormat, noon())
                    .into_iter()
                    .map(|option| (option.pick, option.sample.unwrap_or_default()))
                    .collect::<Vec<_>>()
            });

            for (pick, sample) in samples {
                let twelve_hour = matches!(
                    pick,
                    RegionPick::TimeFormat(FormatChoice::Fixed(ClockStyle::TwelveHour))
                );
                assert_eq!(
                    sample.ends_with(" AM") || sample.ends_with(" PM"),
                    twelve_hour,
                    "{pick:?} {sample:?}"
                );
            }
        }
    }
}
