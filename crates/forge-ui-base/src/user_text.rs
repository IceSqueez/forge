use forge_components::{DateShape, TrArgs, fmt_display, fmt_uptime, tr, tr_find_warned};
use forge_types::{MessageArg, MessageRef, UPSTREAM_FAILURE, UserText, VariantKind};

use crate::integration_names::integration_name;
use crate::integration_names::platform_display_name;
use crate::step_field_copy::step_field_label;

const LIST_JOINER: &str = ", ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedText {
    pub primary: String,
    pub secondary: Option<String>,
}

impl ResolvedText {
    pub fn inline(self) -> String {
        match self.secondary {
            Some(secondary) => format!("{} ({secondary})", self.primary),
            None => self.primary,
        }
    }
}

pub fn resolve_user_text(text: &UserText) -> ResolvedText {
    match text {
        UserText::Message(message) => resolve_message(message),
        UserText::Verbatim(verbatim) => ResolvedText {
            primary: verbatim.as_str().to_owned(),
            secondary: None,
        },
    }
}

pub fn user_text_string(text: &UserText) -> String {
    resolve_user_text(text).inline()
}

pub fn resolve_message(message: &MessageRef) -> ResolvedText {
    let detail = message.detail().map(|detail| detail.as_str().to_owned());
    let args = message.args().fold(TrArgs::new(), |args, (name, value)| {
        with_message_arg(args, name, value)
    });
    if let Some(primary) = tr_find_warned(&message.code().ftl_key(), Some(&args)) {
        return ResolvedText {
            primary,
            secondary: detail,
        };
    }
    let diagnostic = message.code().to_string();
    match tr_find_warned(&UPSTREAM_FAILURE.ftl_key(), None) {
        Some(primary) => ResolvedText {
            primary,
            secondary: detail.or(Some(diagnostic)),
        },
        None => ResolvedText {
            primary: diagnostic,
            secondary: detail,
        },
    }
}

fn with_message_arg<'a>(args: TrArgs<'a>, name: &'a str, value: &MessageArg) -> TrArgs<'a> {
    match value {
        MessageArg::Int(number) => args.set(name, *number),
        MessageArg::Float(number) => args.set(name, number.get()),
        MessageArg::Datetime(at) => args.set(name, fmt_display(DateShape::DateTime, *at)),
        MessageArg::TimeOfDay(at) => args.set(name, fmt_display(DateShape::TimeWithSeconds, *at)),
        MessageArg::Duration(span) => args.set(name, fmt_uptime(span.as_secs())),
        MessageArg::Verbatim(text) => args.set(name, text.as_str().to_owned()),
        MessageArg::Integration(id) => args.set(name, integration_name(id).to_string()),
        MessageArg::Platform(platform) => args.set(name, platform_display_name(*platform)),
        MessageArg::ValueKind(kind) => args.set(name, value_kind_name(*kind)),
        MessageArg::StepFields { kind, keys } => {
            let labels: Vec<String> = keys.iter().map(|key| step_field_label(kind, key)).collect();
            args.set(name, labels.join(LIST_JOINER))
        }
        MessageArg::Message(nested) => args.set(name, resolve_message(nested).primary),
    }
}

fn value_kind_name(kind: VariantKind) -> String {
    match kind {
        VariantKind::Int => tr!("value_kind_int"),
        VariantKind::Float => tr!("value_kind_float"),
        VariantKind::Bool => tr!("value_kind_bool"),
        VariantKind::String => tr!("value_kind_string"),
        VariantKind::Datetime => tr!("value_kind_datetime"),
        VariantKind::Array => tr!("value_kind_array"),
        VariantKind::Object => tr!("value_kind_object"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::catalog_language;
    use crate::test_support::own_catalogs;
    use forge_components::{
        CatalogLanguage, ClockStyle, DateDisplay, DateFormatChoice, DisplayFormats, FirstWeekday,
        install_display_formats, install_thread_language,
    };
    use forge_storage::Language;
    use forge_types::{
        MESSAGE_KEY_PREFIX, MessageCode, NamesLanguage, PatternZone, UpstreamDetail, VerbatimText,
    };
    use std::time::Duration;
    use time::{Date, Month, OffsetDateTime, Time};

    const PROBE_EN: &str = "msg-probe-count = { $count ->\n    [one] { $count } item\n   *[other] { $count } items\n}\nmsg-probe-when = At { $when }\nmsg-probe-took = Took { $span }\nmsg-probe-service = Via { $service }\nmsg-probe-site = On { $site }\nmsg-probe-raw = Said { $text }\nmsg-probe-ratio = Ratio { $ratio }\nmsg-probe-plain = Plain\n";

    const PROBE_UK: &str = "msg-probe-count = { $count ->\n    [one] { $count } елемент\n    [few] { $count } елементи\n   *[many] { $count } елементів\n}\nmsg-probe-when = О { $when }\nmsg-probe-took = Тривало { $span }\nmsg-probe-service = Через { $service }\nmsg-probe-site = На { $site }\nmsg-probe-raw = Сказано { $text }\nmsg-probe-ratio = Частка { $ratio }\nmsg-probe-plain = Просто\n";

    const PROBE_PLAIN: MessageCode = MessageCode::from_static("probe", "plain");

    const PROBE_COUNT: MessageCode = MessageCode::from_static("probe", "count");

    const PROBE_ABSENT: MessageCode = MessageCode::from_static("probe", "absent");

    fn formats(date_format: DateFormatChoice, clock: ClockStyle) -> DisplayFormats {
        DisplayFormats {
            date_format,
            clock,
            first_day: FirstWeekday::Monday,
        }
    }

    fn install(language: Language) {
        let mut sources = own_catalogs(language);
        sources.push(match language {
            Language::En => PROBE_EN,
            Language::Uk => PROBE_UK,
        });
        install_thread_language(catalog_language(language), &sources);
        install_display_formats(formats(
            DateFormatChoice::YearMonthDay,
            ClockStyle::TwentyFourHour,
        ));
    }

    fn plain(text: &str) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn primary(message: &MessageRef) -> String {
        plain(&resolve_message(message).primary)
    }

    fn noon_utc() -> OffsetDateTime {
        OffsetDateTime::new_utc(
            Date::from_calendar_date(2026, Month::March, 5).unwrap(),
            Time::from_hms(12, 0, 0).unwrap(),
        )
    }

    fn detail(text: &str) -> UpstreamDetail {
        UpstreamDetail::from_redacted(text)
    }

    fn raw(arg: impl Into<MessageArg>) -> String {
        primary(&MessageRef::new(MessageCode::from_static("probe", "raw")).with_arg("text", arg))
    }

    mod args {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::en_one(Language::En, 1, "1 item")]
        #[case::en_other(Language::En, 2, "2 items")]
        #[case::uk_one(Language::Uk, 1, "1 елемент")]
        #[case::uk_few(Language::Uk, 2, "2 елементи")]
        #[case::uk_many(Language::Uk, 5, "5 елементів")]
        #[case::uk_twenty_one(Language::Uk, 21, "21 елемент")]
        fn int_selects_plural_branch(
            #[case] language: Language,
            #[case] count: i64,
            #[case] expected: &str,
        ) {
            install(language);

            assert_eq!(
                primary(&MessageRef::new(PROBE_COUNT).with_arg("count", count)),
                expected
            );
        }

        #[test]
        fn float_passes_as_number() {
            install(Language::En);
            let message = MessageRef::new(MessageCode::from_static("probe", "ratio"))
                .with_arg("ratio", 2.5_f64);

            assert_eq!(primary(&message), "Ratio 2.5");
        }

        #[test]
        fn datetime_follows_installed_display_formats() {
            install(Language::En);
            let message = MessageRef::new(MessageCode::from_static("probe", "when"))
                .with_arg("when", noon_utc());
            let choices = [
                (DateFormatChoice::YearMonthDay, ClockStyle::TwentyFourHour),
                (DateFormatChoice::MonthDayYearSlash, ClockStyle::TwelveHour),
            ];

            let rendered: Vec<String> = choices
                .into_iter()
                .map(|(date_format, clock)| {
                    install_display_formats(formats(date_format, clock));
                    primary(&message)
                })
                .collect();
            let expected: Vec<String> = choices
                .into_iter()
                .map(|(date_format, clock)| {
                    let shown = DateDisplay::new(
                        formats(date_format, clock),
                        NamesLanguage::En,
                        PatternZone::Local,
                    )
                    .format(DateShape::DateTime, noon_utc());
                    format!("At {shown}")
                })
                .collect();

            assert_eq!(
                (rendered.clone(), rendered[0] != rendered[1]),
                (expected, true)
            );
        }

        #[test]
        fn duration_renders_as_uptime_span() {
            install(Language::En);
            let message = MessageRef::new(MessageCode::from_static("probe", "took"))
                .with_arg("span", Duration::from_secs(3_725));

            assert_eq!(primary(&message), "Took 1h 2m");
        }

        #[test]
        fn verbatim_inserted_unchanged() {
            install(Language::Uk);
            let message = MessageRef::new(MessageCode::from_static("probe", "raw"))
                .with_arg("text", VerbatimText::new("{ $x } <b> ключ"));

            assert_eq!(primary(&message), "Сказано { $x } <b> ключ");
        }

        #[rstest]
        #[case::en_int(Language::En, VariantKind::Int, "Said a whole number")]
        #[case::en_float(Language::En, VariantKind::Float, "Said a decimal number")]
        #[case::en_bool(Language::En, VariantKind::Bool, "Said a true/false value")]
        #[case::en_string(Language::En, VariantKind::String, "Said text")]
        #[case::en_datetime(Language::En, VariantKind::Datetime, "Said a date and time")]
        #[case::en_array(Language::En, VariantKind::Array, "Said an array")]
        #[case::en_object(Language::En, VariantKind::Object, "Said an object")]
        #[case::uk_int(Language::Uk, VariantKind::Int, "Сказано ціле число")]
        #[case::uk_float(Language::Uk, VariantKind::Float, "Сказано дробове число")]
        #[case::uk_bool(Language::Uk, VariantKind::Bool, "Сказано логічне значення")]
        #[case::uk_string(Language::Uk, VariantKind::String, "Сказано текст")]
        #[case::uk_datetime(Language::Uk, VariantKind::Datetime, "Сказано дату й час")]
        #[case::uk_array(Language::Uk, VariantKind::Array, "Сказано масив")]
        #[case::uk_object(Language::Uk, VariantKind::Object, "Сказано об'єкт")]
        fn value_kind_renders_translated_kind_name(
            #[case] language: Language,
            #[case] kind: VariantKind,
            #[case] expected: &str,
        ) {
            install(language);

            assert_eq!(raw(kind), expected);
        }

        #[test]
        fn nested_message_renders_translated_primary_without_detail() {
            install(Language::Uk);
            let nested = MessageRef::new(PROBE_COUNT)
                .with_arg("count", 2_i64)
                .with_detail(detail("upstream cause"));

            assert_eq!(raw(nested), "Сказано 2 елементи");
        }
    }

    #[rstest::rstest]
    #[case::en(Language::En, "Plain")]
    #[case::uk(Language::Uk, "Просто")]
    fn resolved_message_follows_installed_language(
        #[case] language: Language,
        #[case] expected: &str,
    ) {
        install(language);

        assert_eq!(primary(&MessageRef::new(PROBE_PLAIN)), expected);
    }

    mod detail {
        use super::*;

        #[test]
        fn lands_in_secondary_only() {
            install(Language::En);
            let message = MessageRef::new(PROBE_PLAIN).with_detail(detail("upstream said no"));

            assert_eq!(
                resolve_message(&message),
                ResolvedText {
                    primary: "Plain".to_owned(),
                    secondary: Some("upstream said no".to_owned()),
                }
            );
        }

        #[test]
        fn absent_leaves_no_secondary() {
            install(Language::En);

            assert_eq!(
                resolve_message(&MessageRef::new(PROBE_PLAIN)).secondary,
                None
            );
        }
    }

    mod missing_key {
        use rstest::rstest;

        use super::*;

        #[test]
        fn falls_back_to_generic_failure_with_detail() {
            install(Language::En);
            let message = MessageRef::new(PROBE_ABSENT).with_detail(detail("boom"));

            assert_eq!(
                resolve_message(&message),
                ResolvedText {
                    primary: "The service reported an error".to_owned(),
                    secondary: Some("boom".to_owned()),
                }
            );
        }

        #[test]
        fn shows_code_as_secondary_without_detail() {
            install(Language::Uk);

            assert_eq!(
                resolve_message(&MessageRef::new(PROBE_ABSENT)),
                ResolvedText {
                    primary: "Сервіс повідомив про помилку".to_owned(),
                    secondary: Some("probe.absent".to_owned()),
                }
            );
        }

        #[test]
        fn shows_code_as_primary_when_generic_message_missing() {
            install_thread_language(CatalogLanguage::En, &[]);
            let message = MessageRef::new(PROBE_ABSENT).with_detail(detail("boom"));

            assert_eq!(
                resolve_message(&message),
                ResolvedText {
                    primary: "probe.absent".to_owned(),
                    secondary: Some("boom".to_owned()),
                }
            );
        }

        #[rstest]
        #[case::without_generic_message(false)]
        #[case::with_generic_message(true)]
        fn never_exposes_raw_message_key(#[case] generic_installed: bool) {
            if generic_installed {
                install(Language::En);
            } else {
                install_thread_language(CatalogLanguage::En, &[]);
            }

            let text = resolve_message(&MessageRef::new(PROBE_ABSENT));

            assert!(
                [Some(text.primary), text.secondary]
                    .into_iter()
                    .flatten()
                    .all(|shown| !shown.contains(MESSAGE_KEY_PREFIX))
            );
        }
    }

    mod resolve_user_text {
        use super::*;

        #[test]
        fn returns_verbatim_text_without_catalog_lookup() {
            install_thread_language(CatalogLanguage::En, &[]);
            let text = UserText::Verbatim(VerbatimText::new("msg-probe-plain { $x }"));

            assert_eq!(
                resolve_user_text(&text),
                ResolvedText {
                    primary: "msg-probe-plain { $x }".to_owned(),
                    secondary: None,
                }
            );
        }

        #[test]
        fn resolves_message_through_catalog() {
            install(Language::En);
            let text = UserText::Message(MessageRef::new(PROBE_PLAIN));

            assert_eq!(resolve_user_text(&text).primary, "Plain");
        }
    }
}
