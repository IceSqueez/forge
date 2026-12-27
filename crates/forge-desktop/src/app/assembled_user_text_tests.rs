use forge_components::{
    ClockStyle, DateFormatChoice, DisplayFormats, FirstWeekday, install_display_formats,
    install_thread_language,
};
use forge_storage::Language;
use forge_types::{IntegrationId, MessageArg, MessageCode, MessageRef, PlatformId};
use forge_ui_base::{
    catalog_language, install_integration_declarations, resolve_message, user_text_string,
};

use crate::app::i18n::{app_catalogs, install_language};
use rstest::rstest;

const PROBE_EN: &str = "msg-probe-count = { $count ->\n    [one] { $count } item\n   *[other] { $count } items\n}\nmsg-probe-when = At { $when }\nmsg-probe-took = Took { $span }\nmsg-probe-service = Via { $service }\nmsg-probe-site = On { $site }\nmsg-probe-raw = Said { $text }\nmsg-probe-ratio = Ratio { $ratio }\nmsg-probe-plain = Plain\n";

const PROBE_UK: &str = "msg-probe-count = { $count ->\n    [one] { $count } елемент\n    [few] { $count } елементи\n   *[many] { $count } елементів\n}\nmsg-probe-when = О { $when }\nmsg-probe-took = Тривало { $span }\nmsg-probe-service = Через { $service }\nmsg-probe-site = На { $site }\nmsg-probe-raw = Сказано { $text }\nmsg-probe-ratio = Частка { $ratio }\nmsg-probe-plain = Просто\n";

fn formats(date_format: DateFormatChoice, clock: ClockStyle) -> DisplayFormats {
    DisplayFormats {
        date_format,
        clock,
        first_day: FirstWeekday::Monday,
    }
}

fn install(language: Language) {
    install_integration_declarations(forge_host::declarations());
    let mut sources = app_catalogs(language);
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
    text.replace(forge_ui_base::test_support::FORMAT_ISOLATES, "")
}

fn primary(message: &MessageRef) -> String {
    plain(&resolve_message(message).primary)
}

#[rstest]
#[case::integration_arg(
    MessageRef::new(MessageCode::from_static("probe", "service"))
        .with_arg("service", IntegrationId::from_static("discord")),
    "Via Discord"
)]
#[case::platform_arg(
    MessageRef::new(MessageCode::from_static("probe", "site")).with_arg("site", PlatformId::YouTube),
    "On YouTube"
)]
fn brand_arg_renders_brand_name(#[case] message: MessageRef, #[case] expected: &str) {
    install(Language::En);

    assert_eq!(primary(&message), expected);
}

fn raw(arg: impl Into<MessageArg>) -> String {
    primary(&MessageRef::new(MessageCode::from_static("probe", "raw")).with_arg("text", arg))
}

fn time_format_field(key: &str) -> MessageArg {
    MessageArg::StepFields {
        kind: "core.time.format".to_owned(),
        keys: vec![key.to_owned()],
    }
}

#[rstest]
#[case::labelled("format_string", "Said Date pattern")]
#[case::unlabelled("no_such_field", "Said no_such_field")]
fn step_field_renders_short_label_falling_back_to_key(#[case] key: &str, #[case] expected: &str) {
    install(Language::En);

    assert_eq!(raw(time_format_field(key)), expected);
}

#[test]
fn step_fields_render_joined_in_declared_order() {
    install(Language::En);

    let rendered = raw(MessageArg::StepFields {
        kind: "core.time.format".to_owned(),
        keys: vec![
            "format_string".to_owned(),
            "skip_if_late".to_owned(),
            "no_such_field".to_owned(),
        ],
    });

    assert_eq!(
        rendered,
        "Said Date pattern, Skip instead of running late if forge was closed, no_such_field"
    );
}

#[rstest]
#[case::en(Language::En, "Send test donation")]
#[case::uk(Language::Uk, "Надіслати тестовий донат")]
fn donation_quick_action_label_resolves_in_active_language(
    #[case] language: Language,
    #[case] expected: &str,
) {
    let label =
        forge_platform_core::test_donation_quick_action(&IntegrationId::new("donatello")).label;

    install_language(language);

    assert_eq!(user_text_string(&label), expected);
}
