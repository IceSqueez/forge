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
    install_integration_declarations(forge_host::integration_catalog::declarations());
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

#[test]
fn integration_and_platform_args_render_brand_names() {
    install(Language::En);
    let integration = MessageRef::new(MessageCode::from_static("probe", "service"))
        .with_arg("service", IntegrationId::from_static("discord"));
    let platform = MessageRef::new(MessageCode::from_static("probe", "site"))
        .with_arg("site", PlatformId::YouTube);

    assert_eq!(
        (primary(&integration), primary(&platform)),
        ("Via Discord".to_owned(), "On YouTube".to_owned())
    );
}

fn raw(arg: impl Into<MessageArg>) -> String {
    primary(&MessageRef::new(MessageCode::from_static("probe", "raw")).with_arg("text", arg))
}

#[test]
fn step_fields_render_each_key_by_its_short_label_or_by_the_key_when_it_has_none() {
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

#[test]
fn the_test_donation_label_resolves_in_the_active_language() {
    let label =
        forge_platform_core::test_donation_quick_action(&IntegrationId::new("donatello")).label;

    install_language(Language::En);
    let english = user_text_string(&label);
    install_language(Language::Uk);
    let ukrainian = user_text_string(&label);

    assert_eq!(
        (english.as_str(), ukrainian.as_str()),
        ("Send test donation", "Надіслати тестовий донат")
    );
}
