use forge_components::STICKY_TOAST;

use forge_components::{PushToast, ToastAction, ToastKind, tr};
use forge_host::{BootWarning, BootWarnings};
use gpui::App;

use forge_ui_base::{Navigator, Screen, SettingsSection};

fn message_key(warning: BootWarning) -> &'static str {
    match warning {
        BootWarning::Scripts => "boot_warning_scripts",
        BootWarning::CoreSubActions => "boot_warning_core_sub_actions",
        BootWarning::ScheduledRunSubActions => "boot_warning_scheduled_run_sub_actions",
        BootWarning::DonationSubActions => "boot_warning_donation_sub_actions",
        BootWarning::LatestValueSubActions => "boot_warning_latest_value_sub_actions",
        BootWarning::CoreTriggers => "boot_warning_core_triggers",
        BootWarning::SoundboardSubActions => "boot_warning_soundboard_sub_actions",
        BootWarning::SpeechSubActions => "boot_warning_speech_sub_actions",
        BootWarning::TriggerDefaults => "boot_warning_trigger_defaults",
        BootWarning::Queues => "boot_warning_queues",
        BootWarning::OverlayTypes => "boot_warning_overlay_types",
        BootWarning::BotAccounts => "boot_warning_bot_accounts",
        BootWarning::VoiceGate => "boot_warning_voice_gate",
        BootWarning::VoiceAliases => "boot_warning_voice_aliases",
        BootWarning::ServerBindAddress => "boot_warning_server_bind_address",
    }
}

pub(crate) fn boot_warning_message(warning: BootWarning) -> String {
    tr!(message_key(warning))
}

pub fn raise_boot_warnings(warnings: &BootWarnings, navigator: Navigator, cx: &mut App) {
    if warnings.is_empty() {
        return;
    }
    let count = i64::try_from(warnings.len()).unwrap_or(i64::MAX);
    let action = ToastAction::new(tr!("boot_warnings_open"), move |_window, cx| {
        navigator.open(Screen::Settings(Some(SettingsSection::Diagnostics)), cx);
    });
    cx.push_toast_full(
        ToastKind::Warn,
        tr!("boot_warnings_toast", count = count),
        None,
        Some(action),
        STICKY_TOAST,
    );
}

#[cfg(test)]
mod tests {
    use forge_components::Toasts;
    use forge_components::tr_find_warned;
    use forge_storage::Language;
    use gpui::TestAppContext;
    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;

    const EVERY_WARNING: [BootWarning; 14] = [
        BootWarning::Scripts,
        BootWarning::CoreSubActions,
        BootWarning::ScheduledRunSubActions,
        BootWarning::DonationSubActions,
        BootWarning::LatestValueSubActions,
        BootWarning::CoreTriggers,
        BootWarning::SoundboardSubActions,
        BootWarning::SpeechSubActions,
        BootWarning::TriggerDefaults,
        BootWarning::Queues,
        BootWarning::OverlayTypes,
        BootWarning::BotAccounts,
        BootWarning::VoiceGate,
        BootWarning::VoiceAliases,
    ];

    fn raised(warnings: &BootWarnings, cx: &mut TestAppContext) -> Vec<(ToastKind, String, bool)> {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Toasts::new());
            raise_boot_warnings(warnings, Navigator::new(|_, _| {}), cx);
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| {
                    (
                        toast.kind,
                        toast
                            .message
                            .replace(crate::test_support::FORMAT_ISOLATES, ""),
                        toast.action.is_some(),
                    )
                })
                .collect()
        })
    }

    fn degraded_boot(cx: &mut TestAppContext) -> Vec<(ToastKind, String, bool)> {
        let mut warnings = BootWarnings::default();
        warnings.record(BootWarning::Queues);
        warnings.record(BootWarning::VoiceGate);
        raised(&warnings, cx)
    }

    mod record {
        use super::*;

        #[test]
        fn dedupes_in_first_seen_order() {
            let mut warnings = BootWarnings::default();

            for warning in [
                BootWarning::Queues,
                BootWarning::Scripts,
                BootWarning::Queues,
            ] {
                warnings.record(warning);
            }

            assert_eq!(
                warnings.iter().collect::<Vec<_>>(),
                [BootWarning::Queues, BootWarning::Scripts]
            );
        }
    }

    mod message {
        use super::*;

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn every_warning_has_text(#[case] language: Language) {
            install_language(language);

            let missing: Vec<BootWarning> = EVERY_WARNING
                .into_iter()
                .filter(|warning| tr_find_warned(message_key(*warning), None).is_none())
                .collect();

            assert_eq!(missing, Vec::new());
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn every_warning_text_is_distinct(#[case] language: Language) {
            install_language(language);

            let texts: std::collections::BTreeSet<String> = EVERY_WARNING
                .into_iter()
                .map(boot_warning_message)
                .collect();

            assert_eq!(texts.len(), EVERY_WARNING.len());
        }
    }

    mod raise {
        use super::*;

        #[gpui::test]
        fn clean_boot_raises_nothing(cx: &mut TestAppContext) {
            assert_eq!(raised(&BootWarnings::default(), cx), Vec::new());
        }

        #[gpui::test]
        fn degraded_boot_raises_one_warning(cx: &mut TestAppContext) {
            let kinds: Vec<ToastKind> = degraded_boot(cx).into_iter().map(|t| t.0).collect();

            assert_eq!(kinds, vec![ToastKind::Warn]);
        }

        #[gpui::test]
        fn warning_counts_failures(cx: &mut TestAppContext) {
            let toasts = degraded_boot(cx);

            assert!(toasts[0].1.contains('2'), "{}", toasts[0].1);
        }

        #[gpui::test]
        fn warning_offers_details(cx: &mut TestAppContext) {
            let toasts = degraded_boot(cx);

            assert!(toasts[0].2);
        }
    }
}
