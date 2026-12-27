use forge_components::{ActivePresentation, Density, ForgePalette, Spacing, spacing, tr};
use forge_registry::{TriggerCategory, TriggerKindDescriptor};
use forge_types::TriggerConfig;
use gpui::{AnyElement, App, div, prelude::*};

use crate::config_form::FILL_VAL_FS;
use forge_ui_base::resolve_user_text;

fn is_timer(descriptor: &dyn TriggerKindDescriptor) -> bool {
    descriptor.category() == TriggerCategory::Timer
}

pub fn cooldown_applies(descriptor: Option<&dyn TriggerKindDescriptor>) -> bool {
    !descriptor.is_some_and(is_timer)
}

pub fn condition_display(
    descriptor: Option<&dyn TriggerKindDescriptor>,
    config: &TriggerConfig,
) -> String {
    descriptor
        .map(|d| resolve_user_text(&d.condition_display(config)).primary)
        .unwrap_or_default()
}

pub fn timer_field_hints(
    descriptor: Option<&dyn TriggerKindDescriptor>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    if !descriptor.is_some_and(is_timer) {
        return None;
    }
    let hints = [
        tr!("triggers_timer_hint_interval"),
        tr!("triggers_timer_hint_live"),
        tr!("triggers_timer_hint_messages"),
    ];
    Some(
        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Xxs, density))
            .font_family(cx.body_family())
            .text_size(FILL_VAL_FS)
            .text_color(palette.text_faint)
            .children(hints.into_iter().map(|hint| div().child(hint)))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use forge_engine::TimerTickDescriptor;
    use forge_storage::Language;
    use forge_types::Variant;
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{Declares, StubTrigger};

    fn timer_config(interval: i64, live: bool, messages: i64) -> TriggerConfig {
        let mut config = TriggerConfig::new();
        config.insert("interval_minutes".to_owned(), Variant::Int(interval));
        config.insert("only_while_live".to_owned(), Variant::Bool(live));
        config.insert("min_chat_messages".to_owned(), Variant::Int(messages));
        config
    }

    fn plain(text: String) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    fn timer_summary(language: Language, interval: i64, live: bool, messages: i64) -> String {
        install_language(language);
        plain(condition_display(
            Some(&TimerTickDescriptor),
            &timer_config(interval, live, messages),
        ))
    }

    fn chat() -> StubTrigger {
        StubTrigger::new(
            "twitch.chat",
            "Chat",
            TriggerCategory::Chat,
            Declares::Nothing,
        )
    }

    mod condition_display {
        use super::*;

        #[rstest]
        #[case::interval_only(1, false, 0, "every 1 min")]
        #[case::while_live(60, true, 0, "every 60 min \u{b7} only while live")]
        #[case::one_message(1440, false, 1, "every 1440 min \u{b7} \u{2265}1 message")]
        #[case::every_condition(
            60,
            true,
            1,
            "every 60 min \u{b7} only while live \u{b7} \u{2265}1 message"
        )]
        #[case::many_messages_while_live(
            30,
            true,
            5,
            "every 30 min \u{b7} only while live \u{b7} \u{2265}5 messages"
        )]
        #[case::thousand_messages(1440, false, 1000, "every 1440 min \u{b7} \u{2265}1000 messages")]
        fn lists_active_timer_conditions_in_english(
            #[case] interval: i64,
            #[case] live: bool,
            #[case] messages: i64,
            #[case] expected: &str,
        ) {
            assert_eq!(
                timer_summary(Language::En, interval, live, messages),
                expected
            );
        }

        #[rstest]
        #[case::interval_only(1, false, 0, "кожні 1 хв")]
        #[case::while_live(60, true, 0, "кожні 60 хв \u{b7} лише під час ефіру")]
        #[case::one_message(1440, false, 1, "кожні 1440 хв \u{b7} \u{2265}1 повідомлення")]
        #[case::few_messages_while_live(
            60,
            true,
            2,
            "кожні 60 хв \u{b7} лише під час ефіру \u{b7} \u{2265}2 повідомлення"
        )]
        #[case::many_messages_while_live(
            30,
            true,
            5,
            "кожні 30 хв \u{b7} лише під час ефіру \u{b7} \u{2265}5 повідомлень"
        )]
        #[case::eleven_messages(1, false, 11, "кожні 1 хв \u{b7} \u{2265}11 повідомлень")]
        #[case::twenty_one_messages(1, false, 21, "кожні 1 хв \u{b7} \u{2265}21 повідомлення")]
        fn lists_active_timer_conditions_in_ukrainian(
            #[case] interval: i64,
            #[case] live: bool,
            #[case] messages: i64,
            #[case] expected: &str,
        ) {
            assert_eq!(
                timer_summary(Language::Uk, interval, live, messages),
                expected
            );
        }

        #[test]
        fn resolves_descriptor_text() {
            install_language(Language::En);
            let chat = chat();

            assert_eq!(
                condition_display(Some(&chat), &timer_config(15, true, 0)),
                "any"
            );
        }

        #[test]
        fn is_empty_without_descriptor() {
            install_language(Language::En);

            assert_eq!(condition_display(None, &timer_config(15, true, 0)), "");
        }
    }

    mod cooldown_applies {
        use super::*;

        #[test]
        fn skips_timer() {
            assert!(!cooldown_applies(Some(&TimerTickDescriptor)));
        }

        #[rstest]
        #[case::chat(Some(chat()))]
        #[case::unknown_kind(None)]
        fn covers_non_timer_trigger(#[case] descriptor: Option<StubTrigger>) {
            assert!(cooldown_applies(
                descriptor
                    .as_ref()
                    .map(|descriptor| descriptor as &dyn TriggerKindDescriptor)
            ));
        }
    }
}
