use forge_components::{fmt_uptime, tr};
use forge_events::ConnectionState;
use forge_platform_core::{HealthMetricId, HealthText};

use forge_ui_base::{resolve_message, resolve_user_text};

pub(crate) fn health_metric_label(id: &HealthMetricId) -> String {
    resolve_message(&id.label()).primary
}

pub(crate) fn health_text(text: &HealthText) -> String {
    match text {
        HealthText::Text(text) => resolve_user_text(text).inline(),
        HealthText::Count(count) => count.to_string(),
        HealthText::Span(span) => fmt_uptime(span.as_secs()),
        HealthText::Connection(state) => connection_label(*state),
    }
}

pub(crate) fn connection_label(state: ConnectionState) -> String {
    match state {
        ConnectionState::Connected => tr!("common_status_connected"),
        ConnectionState::Connecting => tr!("integration_state_connecting_title"),
        ConnectionState::Reconnecting => tr!("integration_state_reconnecting_title"),
        ConnectionState::Disconnected => tr!("common_status_not_connected"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_storage::Language;
    use forge_types::{
        HEALTH_VIEWERS, MessageCode, MessageRef, UpstreamDetail, UserText, VerbatimText,
    };
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;

    fn plain(text: String) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn coded(raw_code: &str) -> MessageRef {
        MessageRef::new(MessageCode::parse(raw_code).unwrap())
    }

    fn rendered(message: MessageRef) -> String {
        plain(health_text(&HealthText::from(UserText::from(message))))
    }

    mod connection_label {
        use super::*;

        #[rstest]
        #[case::en_connected(Language::En, ConnectionState::Connected, "Connected")]
        #[case::en_connecting(Language::En, ConnectionState::Connecting, "Connecting...")]
        #[case::en_reconnecting(Language::En, ConnectionState::Reconnecting, "Reconnecting...")]
        #[case::en_disconnected(Language::En, ConnectionState::Disconnected, "Not connected")]
        #[case::uk_connected(Language::Uk, ConnectionState::Connected, "Підключено")]
        #[case::uk_connecting(Language::Uk, ConnectionState::Connecting, "Підключення...")]
        #[case::uk_reconnecting(
            Language::Uk,
            ConnectionState::Reconnecting,
            "Повторне підключення..."
        )]
        #[case::uk_disconnected(Language::Uk, ConnectionState::Disconnected, "Не підключено")]
        fn reads_header_label(
            #[case] language: Language,
            #[case] state: ConnectionState,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(connection_label(state), expected);
        }

        #[test]
        fn connection_slot_reads_same_label() {
            install_language(Language::En);

            assert_eq!(
                health_text(&HealthText::Connection(ConnectionState::Reconnecting)),
                connection_label(ConnectionState::Reconnecting)
            );
        }
    }

    mod slot {
        use super::*;

        #[rstest]
        #[case::zero(0, "0")]
        #[case::millions(1_234_567, "1234567")]
        #[case::max(u64::MAX, "18446744073709551615")]
        fn count_prints_every_digit_without_grouping(#[case] count: u64, #[case] expected: &str) {
            install_language(Language::Uk);

            assert_eq!(health_text(&HealthText::Count(count)), expected);
        }

        #[rstest]
        #[case::en_hours(Language::En, Duration::from_secs(3_725), "1h 2m")]
        #[case::en_sub_second_dropped(Language::En, Duration::from_millis(61_900), "1m 1s")]
        #[case::uk_hours(Language::Uk, Duration::from_secs(3_725), "1 год 2 хв")]
        fn span_renders_as_uptime(
            #[case] language: Language,
            #[case] span: Duration,
            #[case] expected: &str,
        ) {
            install_language(language);

            assert_eq!(plain(health_text(&HealthText::Span(span))), expected);
        }

        #[rstest]
        fn verbatim_text_shows_as_stored(#[values(Language::En, Language::Uk)] language: Language) {
            install_language(language);

            assert_eq!(
                health_text(&HealthText::Text(VerbatimText::new("#streamer").into())),
                "#streamer"
            );
        }

        #[rstest]
        #[case::en(Language::En, "Viewers")]
        #[case::uk(Language::Uk, "Глядачі")]
        fn coded_text_resolves_through_catalog(#[case] language: Language, #[case] expected: &str) {
            install_language(language);

            assert_eq!(
                health_text(&HealthText::from(UserText::from(MessageRef::new(
                    HEALTH_VIEWERS
                )))),
                expected
            );
        }

        #[test]
        fn coded_text_inlines_upstream_detail_after_message() {
            install_language(Language::En);
            let message = MessageRef::new(HEALTH_VIEWERS)
                .with_detail(UpstreamDetail::from_redacted("stale by 30s"));

            assert_eq!(
                health_text(&HealthText::from(UserText::from(message))),
                "Viewers (stale by 30s)"
            );
        }

        #[rstest]
        fn placeholder_reads_dash(#[values(Language::En, Language::Uk)] language: Language) {
            install_language(language);

            assert_eq!(health_text(&HealthText::placeholder()), "-");
        }
    }

    mod metric_label {
        use super::*;

        #[rstest]
        #[case::en(Language::En, "Viewers")]
        #[case::uk(Language::Uk, "Глядачі")]
        fn resolves_from_id(#[case] language: Language, #[case] expected: &str) {
            install_language(language);

            assert_eq!(health_metric_label(&HealthMetricId::VIEWERS), expected);
        }

        #[test]
        fn shows_generic_failure_when_catalog_lacks_entry() {
            install_language(Language::En);
            let unknown = HealthMetricId::new(MessageCode::from_static("stub", "not_catalogued"));

            assert_eq!(
                health_metric_label(&unknown),
                "The service reported an error"
            );
        }
    }

    mod obs_tiles {
        use super::*;

        #[rstest]
        #[case::en_figures(Language::En, 12.3, 59.9, "12.3% \u{b7} 59.9")]
        #[case::en_zero_padded(Language::En, 0.0, 60.0, "0.0% \u{b7} 60.0")]
        #[case::uk_figures(Language::Uk, 12.3, 59.9, "12,3% \u{b7} 59,9")]
        #[case::uk_zero_padded(Language::Uk, 0.0, 60.0, "0,0% \u{b7} 60,0")]
        #[case::en_cut_to_declared_digits(Language::En, 12.3456, 59.94, "12.3% \u{b7} 59.9")]
        fn cpu_pads_both_figures_to_one_decimal(
            #[case] language: Language,
            #[case] cpu: f64,
            #[case] fps: f64,
            #[case] expected: &str,
        ) {
            install_language(language);
            let message = coded("obs.health_cpu_fps_value")
                .with_arg("cpu", cpu)
                .with_arg("fps", fps);

            assert_eq!(rendered(message), expected);
        }

        #[rstest]
        #[case::en_zero(Language::En, 0.0, "0.00%")]
        #[case::en_half(Language::En, 0.5, "0.50%")]
        #[case::en_full(Language::En, 100.0, "100.00%")]
        #[case::uk_zero(Language::Uk, 0.0, "0,00%")]
        #[case::uk_half(Language::Uk, 0.5, "0,50%")]
        #[case::uk_full(Language::Uk, 100.0, "100,00%")]
        #[case::en_cut_to_declared_digits(Language::En, 100.0 / 3.0, "33.33%")]
        fn dropped_share_pads_to_two_decimals(
            #[case] language: Language,
            #[case] percent: f64,
            #[case] expected: &str,
        ) {
            install_language(language);
            let message = coded("obs.health_dropped_share").with_arg("percent", percent);

            assert_eq!(rendered(message), expected);
        }

        #[rstest]
        #[case::en_one(Language::En, 1, "1 frame")]
        #[case::en_zero(Language::En, 0, "0 frames")]
        #[case::en_twenty_one(Language::En, 21, "21 frames")]
        #[case::uk_one(Language::Uk, 1, "1 кадр")]
        #[case::uk_few(Language::Uk, 3, "3 кадри")]
        #[case::uk_many(Language::Uk, 5, "5 кадрів")]
        #[case::uk_eleven(Language::Uk, 11, "11 кадрів")]
        #[case::uk_twenty_two(Language::Uk, 22, "22 кадри")]
        fn dropped_count_follows_plural_rules(
            #[case] language: Language,
            #[case] count: u64,
            #[case] expected: &str,
        ) {
            install_language(language);
            let message = coded("obs.health_dropped_count").with_arg("count", count);

            assert_eq!(rendered(message), expected);
        }
    }

    mod twitch_tiles {
        use super::*;

        #[rstest]
        #[case::en_one(Language::En, 1, "1 subscription")]
        #[case::en_two(Language::En, 2, "2 subscriptions")]
        #[case::en_zero(Language::En, 0, "0 subscriptions")]
        #[case::uk_one(Language::Uk, 1, "1 підписка")]
        #[case::uk_twenty_one(Language::Uk, 21, "21 підписка")]
        #[case::uk_few(Language::Uk, 3, "3 підписки")]
        #[case::uk_twenty_four(Language::Uk, 24, "24 підписки")]
        #[case::uk_many(Language::Uk, 5, "5 підписок")]
        #[case::uk_eleven(Language::Uk, 11, "11 підписок")]
        #[case::uk_zero(Language::Uk, 0, "0 підписок")]
        fn eventsub_follows_plural_rules(
            #[case] language: Language,
            #[case] count: u64,
            #[case] expected: &str,
        ) {
            install_language(language);
            let message = coded("twitch.health_eventsub_subs").with_arg("count", count);

            assert_eq!(rendered(message), expected);
        }
    }
}
