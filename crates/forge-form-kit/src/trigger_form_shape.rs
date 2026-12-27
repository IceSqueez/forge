use forge_registry::{
    FormField, IGNORE_BOT_MESSAGES_KEY, KindPlatformContract, TriggerKindDescriptor,
};
use forge_types::{PlatformId, TriggerConfig, Variant};

const IGNORE_BOT_MESSAGES_LABEL: &str = "Ignore the bot's messages";

fn offers_bot_filter(descriptor: Option<&dyn TriggerKindDescriptor>) -> bool {
    descriptor.is_some_and(|descriptor| {
        descriptor.chat_trigger_family().is_some()
            && matches!(
                descriptor.platform_contract(),
                KindPlatformContract::Universal
                    | KindPlatformContract::PlatformSpecific(PlatformId::Twitch)
            )
    })
}

pub fn trigger_form_defaults(descriptor: Option<&dyn TriggerKindDescriptor>) -> TriggerConfig {
    let mut defaults = descriptor
        .map(TriggerKindDescriptor::default_config)
        .unwrap_or_default();
    if offers_bot_filter(descriptor) {
        defaults
            .entry(IGNORE_BOT_MESSAGES_KEY.to_owned())
            .or_insert(Variant::Bool(true));
    }
    defaults
}

pub fn trigger_form_specs(descriptor: Option<&dyn TriggerKindDescriptor>) -> Vec<FormField> {
    let mut specs = descriptor
        .map(TriggerKindDescriptor::config_fields)
        .unwrap_or_default();
    if offers_bot_filter(descriptor)
        && !specs
            .iter()
            .any(|spec| spec.key() == IGNORE_BOT_MESSAGES_KEY)
    {
        specs.push(FormField::Toggle {
            key: IGNORE_BOT_MESSAGES_KEY,
            label: IGNORE_BOT_MESSAGES_LABEL,
        });
    }
    specs
}

#[cfg(test)]
mod tests {
    use forge_registry::{
        ChatTriggerFamily, FormField, IGNORE_BOT_MESSAGES_KEY, KindPlatformContract,
        TriggerCategory, TriggerKindDescriptor,
    };
    use forge_types::{PlatformId, TriggerConfig, Variant};
    use rstest::rstest;

    use super::{trigger_form_defaults, trigger_form_specs};
    use crate::test_support::{Declares, StubTrigger};

    const KEYWORD: FormField = FormField::Text {
        key: "keyword",
        label: "Keyword",
        placeholder: "",
    };

    fn chat_trigger(family: ChatTriggerFamily) -> StubTrigger {
        StubTrigger::new(
            "twitch.chat.message",
            "Chat message",
            TriggerCategory::Chat,
            Declares::Nothing,
        )
        .with_fields(vec![KEYWORD])
        .in_chat_family(family)
    }

    fn follow_trigger() -> StubTrigger {
        StubTrigger::new(
            "twitch.follow",
            "Follow",
            TriggerCategory::Chat,
            Declares::Nothing,
        )
        .with_fields(vec![KEYWORD])
    }

    fn bot_toggles(specs: &[FormField]) -> usize {
        specs
            .iter()
            .filter(|spec| spec.key() == IGNORE_BOT_MESSAGES_KEY)
            .count()
    }

    fn follow() -> Option<StubTrigger> {
        Some(follow_trigger())
    }

    fn as_descriptor(descriptor: &Option<StubTrigger>) -> Option<&dyn TriggerKindDescriptor> {
        descriptor
            .as_ref()
            .map(|descriptor| descriptor as &dyn TriggerKindDescriptor)
    }

    mod trigger_form_specs {
        use super::*;

        #[rstest]
        #[case::message(ChatTriggerFamily::Message)]
        #[case::command(ChatTriggerFamily::Command)]
        fn chat_family_keeps_own_fields_first(#[case] family: ChatTriggerFamily) {
            let descriptor = chat_trigger(family);

            let specs = trigger_form_specs(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert_eq!(specs.first().map(FormField::key), Some("keyword"));
        }

        #[rstest]
        #[case::message(ChatTriggerFamily::Message)]
        #[case::command(ChatTriggerFamily::Command)]
        fn chat_family_appends_one_ignore_bot_toggle_last(#[case] family: ChatTriggerFamily) {
            let descriptor = chat_trigger(family);

            let specs = trigger_form_specs(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert!(
                matches!(specs.last(), Some(FormField::Toggle { key, .. }) if *key == IGNORE_BOT_MESSAGES_KEY)
            );
            assert_eq!(bot_toggles(&specs), 1);
        }

        #[rstest]
        #[case::non_chat(follow())]
        #[case::unknown(None)]
        fn offers_no_bot_toggle_outside_chat(#[case] descriptor: Option<StubTrigger>) {
            assert_eq!(
                bot_toggles(&trigger_form_specs(as_descriptor(&descriptor))),
                0
            );
        }

        #[test]
        fn keeps_descriptor_declared_toggle_without_duplicate() {
            let descriptor = self_declaring_trigger();

            let specs = trigger_form_specs(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert!(matches!(
                specs.as_slice(),
                [FormField::Toggle {
                    label: "Skip bot",
                    ..
                }]
            ));
        }

        #[rstest]
        #[case::universal(KindPlatformContract::Universal, true)]
        #[case::twitch(KindPlatformContract::PlatformSpecific(PlatformId::Twitch), true)]
        #[case::kick(KindPlatformContract::PlatformSpecific(PlatformId::Kick), false)]
        #[case::youtube(KindPlatformContract::PlatformSpecific(PlatformId::YouTube), false)]
        fn offers_bot_toggle_only_where_twitch_bot_can_post(
            #[case] contract: KindPlatformContract,
            #[case] offered: bool,
        ) {
            let descriptor = chat_trigger(ChatTriggerFamily::Message).with_contract(contract);

            let specs = trigger_form_specs(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert_eq!(bot_toggles(&specs) == 1, offered);
        }
    }

    mod trigger_form_defaults {
        use super::*;

        #[test]
        fn chat_family_ignores_bot() {
            let descriptor = chat_trigger(ChatTriggerFamily::Message);

            let defaults = trigger_form_defaults(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert_eq!(
                defaults.get(IGNORE_BOT_MESSAGES_KEY),
                Some(&Variant::Bool(true))
            );
        }

        #[rstest]
        #[case::non_chat(follow())]
        #[case::unknown(None)]
        fn sets_no_bot_default_outside_chat(#[case] descriptor: Option<StubTrigger>) {
            let defaults = trigger_form_defaults(as_descriptor(&descriptor));

            assert!(!defaults.contains_key(IGNORE_BOT_MESSAGES_KEY));
        }

        #[test]
        fn keeps_descriptor_declared_default() {
            let descriptor = self_declaring_trigger();

            let defaults = trigger_form_defaults(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert_eq!(
                defaults.get(IGNORE_BOT_MESSAGES_KEY),
                Some(&Variant::Bool(false))
            );
        }

        #[rstest]
        #[case::universal(KindPlatformContract::Universal, true)]
        #[case::twitch(KindPlatformContract::PlatformSpecific(PlatformId::Twitch), true)]
        #[case::kick(KindPlatformContract::PlatformSpecific(PlatformId::Kick), false)]
        #[case::youtube(KindPlatformContract::PlatformSpecific(PlatformId::YouTube), false)]
        fn sets_bot_default_only_where_twitch_bot_can_post(
            #[case] contract: KindPlatformContract,
            #[case] offered: bool,
        ) {
            let descriptor = chat_trigger(ChatTriggerFamily::Message).with_contract(contract);

            let defaults = trigger_form_defaults(Some(&descriptor as &dyn TriggerKindDescriptor));

            assert_eq!(defaults.contains_key(IGNORE_BOT_MESSAGES_KEY), offered);
        }
    }

    fn self_declaring_trigger() -> StubTrigger {
        chat_trigger(ChatTriggerFamily::Command)
            .with_fields(vec![FormField::Toggle {
                key: IGNORE_BOT_MESSAGES_KEY,
                label: "Skip bot",
            }])
            .with_defaults(TriggerConfig::from([(
                IGNORE_BOT_MESSAGES_KEY.to_owned(),
                Variant::Bool(false),
            )]))
    }
}
