use forge_components::STICKY_TOAST;
use std::collections::BTreeSet;

use forge_components::{PushToast, ToastKind, duplicate_message_ids, tr};
use forge_host::INTEGRATION_MESSAGE_CATALOGS;
use forge_integration_lifecycle::LIFECYCLE_MESSAGES;
use forge_registry::{CONDITION_MESSAGES, CONFIG_MESSAGES};
use forge_runtime::CORE_MESSAGE_CATALOGS;
use forge_storage::Language;
use forge_types::{COMMON_MESSAGES, MessageCatalog, MessageCode, TypesError};
use gpui::{AppContext, Context};

use crate::app::i18n::app_catalogs;
use forge_ui_base::catalog_language;

const APP_CATALOGS: &[MessageCatalog] = &[
    COMMON_MESSAGES,
    CONDITION_MESSAGES,
    CONFIG_MESSAGES,
    LIFECYCLE_MESSAGES,
    forge_soundboard::vocabulary::messages::SOUNDBOARD_MESSAGES,
    forge_transfer::TRANSFER_MESSAGES,
    forge_speak_queue::vocabulary::messages::SPEAK_MESSAGES,
    forge_awake::AWAKE_MESSAGES,
    forge_audio::AUDIO_MESSAGES,
    forge_overlay::OVERLAY_MESSAGES,
    forge_ui_base::REPO_MESSAGES,
    forge_run_kit::SCRIPT_MESSAGES,
    forge_server_console::SERVER_CONSOLE_MESSAGES,
    forge_overlay_designer::OVERLAY_DESIGNER_MESSAGES,
];

fn namespace_owning_catalogs() -> Vec<MessageCatalog> {
    [APP_CATALOGS, INTEGRATION_MESSAGE_CATALOGS].concat()
}

fn registered_catalogs() -> Vec<MessageCatalog> {
    [CORE_MESSAGE_CATALOGS, &namespace_owning_catalogs()].concat()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CatalogProblem {
    Malformed(TypesError),
    DuplicateNamespace(&'static str),
    DuplicateCode(MessageCode),
    DuplicateMessageId { language: Language, id: String },
}

impl CatalogProblem {
    fn diagnostic(&self) -> String {
        match self {
            Self::Malformed(error) => error.to_string(),
            Self::DuplicateNamespace(namespace) => {
                format!("namespace {namespace} registered twice")
            }
            Self::DuplicateCode(code) => format!("{code} declared by two catalogs"),
            Self::DuplicateMessageId { language, id } => format!("{language}: {id} defined twice"),
        }
    }
}

pub(crate) fn fragments(lang: Language) -> impl Iterator<Item = &'static str> {
    registered_catalogs()
        .into_iter()
        .map(move |catalog| match lang {
            Language::En => catalog.en_ftl,
            Language::Uk => catalog.uk_ftl,
        })
}

fn catalog_problems(
    namespace_sharing: &[MessageCatalog],
    namespace_owning: &[MessageCatalog],
) -> Vec<CatalogProblem> {
    let mut problems: Vec<CatalogProblem> = namespace_sharing
        .iter()
        .chain(namespace_owning)
        .filter_map(|catalog| catalog.check().err())
        .map(CatalogProblem::Malformed)
        .collect();
    let shared: BTreeSet<&str> = namespace_sharing
        .iter()
        .map(|catalog| catalog.namespace)
        .collect();
    let mut owned = BTreeSet::new();
    problems.extend(
        namespace_owning
            .iter()
            .filter(|catalog| {
                shared.contains(catalog.namespace) || !owned.insert(catalog.namespace)
            })
            .map(|catalog| CatalogProblem::DuplicateNamespace(catalog.namespace)),
    );
    let mut declared = BTreeSet::new();
    problems.extend(
        namespace_sharing
            .iter()
            .chain(namespace_owning)
            .flat_map(|catalog| catalog.codes.iter().collect::<BTreeSet<_>>())
            .filter(|code| !declared.insert(*code))
            .map(|code| CatalogProblem::DuplicateCode(code.clone())),
    );
    problems
}

fn registered_catalog_problems() -> Vec<CatalogProblem> {
    let mut problems = catalog_problems(CORE_MESSAGE_CATALOGS, &namespace_owning_catalogs());
    for lang in [Language::En, Language::Uk] {
        problems.extend(
            duplicate_message_ids(catalog_language(lang), &app_catalogs(lang))
                .into_iter()
                .map(|id| CatalogProblem::DuplicateMessageId { language: lang, id }),
        );
    }
    problems
}

pub(crate) fn report_catalog_problems<T: 'static>(cx: &mut Context<T>) {
    cx.spawn(async move |_, cx| {
        let problems = cx
            .background_spawn(async { registered_catalog_problems() })
            .await;
        if problems.is_empty() {
            return;
        }
        let listed = problems
            .iter()
            .map(CatalogProblem::diagnostic)
            .collect::<Vec<_>>()
            .join("; ");
        tracing::error!(problems = %listed, "message catalogs conflict");
        cx.update(|cx| {
            cx.push_toast_full(
                ToastKind::Error,
                tr!("message_catalog_conflict", problems = listed),
                None,
                None,
                STICKY_TOAST,
            );
        });
    })
    .detach();
}
#[cfg(test)]
mod tests {
    use fluent::FluentResource;
    use forge_registry::TriggerRegistry;
    use forge_types::{DatePattern, MessageCode, MessageRef, TriggerConfig, Variant, VerbatimText};

    use super::*;
    use crate::app::i18n::install_language;
    use forge_ui_base::{resolve_message, resolve_user_text};
    use rstest::rstest;

    const GOOD_CODES: &[MessageCode] = &[MessageCode::from_static("alpha", "one")];
    const OTHER_CODES: &[MessageCode] = &[MessageCode::from_static("beta", "one")];
    const SECOND_ALPHA_CODES: &[MessageCode] = &[MessageCode::from_static("alpha", "two")];
    const DUPLICATE_CODES: &[MessageCode] = &[
        MessageCode::from_static("alpha", "one"),
        MessageCode::from_static("alpha", "one"),
    ];

    const fn catalog(namespace: &'static str, codes: &'static [MessageCode]) -> MessageCatalog {
        MessageCatalog {
            namespace,
            codes,
            en_ftl: "",
            uk_ftl: "",
        }
    }

    fn ftl_ids(source: &str) -> BTreeSet<String> {
        source
            .lines()
            .filter(|line| !line.starts_with([' ', '#']))
            .filter_map(|line| line.split_once('=').map(|(id, _)| id.trim().to_owned()))
            .collect()
    }

    fn produced_codes() -> Vec<MessageCode> {
        let mut codes = vec![
            forge_types::UPSTREAM_FAILURE,
            forge_types::INTEGRATION_DISABLED,
            forge_types::NO_CHAT_PLATFORM_ENABLED,
            forge_types::NO_WHISPER_PLATFORM_ENABLED,
            forge_types::WHISPERS_UNSUPPORTED,
            forge_types::UNKNOWN_CHAT_TARGET,
            forge_platform_youtube::vocabulary::messages::STORED_SIGN_IN_UNREADABLE,
            forge_platform_kick::vocabulary::messages::STORED_SIGN_IN_UNREADABLE,
            forge_midi::vocabulary::messages::BACKEND_UNAVAILABLE,
            forge_hotkey::vocabulary::messages::PORTAL_UNAVAILABLE,
            forge_hotkey::vocabulary::messages::PERMISSION_DENIED,
            forge_hotkey::vocabulary::messages::COMBO_REJECTED,
            forge_hotkey::vocabulary::messages::ENGINE_STOPPED,
            forge_hotkey::vocabulary::messages::BACKEND_FAILED,
            forge_types::HEALTH_VIEWERS,
            forge_platform_twitch::vocabulary::messages::HEALTH_CHAT,
            forge_platform_twitch::vocabulary::messages::HEALTH_EVENTSUB,
            forge_platform_twitch::vocabulary::messages::HEALTH_API_CALLS,
            forge_platform_youtube::vocabulary::messages::HEALTH_LIVE_CHAT,
            forge_platform_youtube::vocabulary::messages::HEALTH_EVENTS,
            forge_platform_youtube::vocabulary::messages::HEALTH_API_CALLS,
            forge_platform_kick::vocabulary::messages::HEALTH_LIVE_CHAT,
            forge_platform_kick::vocabulary::messages::HEALTH_EVENTS,
            forge_platform_kick::vocabulary::messages::HEALTH_API_CALLS,
            forge_obs::vocabulary::messages::HEALTH_STREAM,
            forge_obs::vocabulary::messages::HEALTH_RECORDING,
            forge_obs::vocabulary::messages::HEALTH_CPU_FPS,
            forge_obs::vocabulary::messages::HEALTH_DROPPED_FRAMES,
            forge_vtube::vocabulary::messages::HEALTH_MODEL,
            forge_vtube::vocabulary::messages::HEALTH_EXPRESSIONS,
            forge_vtube::vocabulary::messages::HEALTH_ITEMS,
            forge_vtube::vocabulary::messages::HEALTH_TRACKING,
            forge_midi::vocabulary::messages::HEALTH_INPUT_PORTS,
            forge_midi::vocabulary::messages::HEALTH_OUTPUT_PORTS,
            forge_midi::vocabulary::messages::HEALTH_LAST_NOTE_ON,
            forge_midi::vocabulary::messages::HEALTH_EVENTS_PER_MINUTE,
            forge_hotkey::vocabulary::messages::HEALTH_REGISTERED,
            forge_hotkey::vocabulary::messages::HEALTH_LAST_TRIGGERED,
            forge_hotkey::vocabulary::messages::HEALTH_CONFLICTS,
            forge_hotkey::vocabulary::messages::HEALTH_PORTAL,
            forge_hotkey::vocabulary::messages::HEALTH_BACKEND,
            forge_discord::vocabulary::messages::HEALTH_WEBHOOK_LATENCY,
            forge_discord::vocabulary::messages::HEALTH_RATE_LIMIT,
            forge_discord::vocabulary::messages::HEALTH_LAST_SEND,
            forge_discord::vocabulary::messages::HEALTH_ERRORS,
        ];
        codes.extend(
            [
                "lifecycle.start_timed_out",
                "lifecycle.state_not_saved",
                "lifecycle.signed_out",
                "lifecycle.start_interrupted",
            ]
            .map(|raw| MessageCode::parse(raw).unwrap()),
        );
        codes
    }

    mod registered_catalogs {
        use super::*;

        #[test]
        fn catalog_every_produced_code() {
            for code in produced_codes() {
                let catalog = registered_catalogs()
                    .into_iter()
                    .find(|catalog| catalog.namespace == code.namespace())
                    .unwrap_or_else(|| panic!("no registered catalog for {code}"));
                assert!(catalog.codes.contains(&code), "{code} is not catalogued");
            }
        }

        #[rstest]
        #[case::en(|catalog: &MessageCatalog| catalog.en_ftl)]
        #[case::uk(|catalog: &MessageCatalog| catalog.uk_ftl)]
        fn declare_exactly_their_codes_as_ftl_ids(
            #[case] source: fn(&MessageCatalog) -> &'static str,
        ) {
            for catalog in registered_catalogs() {
                let expected: BTreeSet<String> = catalog.ftl_keys().collect();
                assert_eq!(ftl_ids(source(&catalog)), expected, "{}", catalog.namespace);
            }
        }

        #[rstest]
        #[case::en(|catalog: &MessageCatalog| catalog.en_ftl)]
        #[case::uk(|catalog: &MessageCatalog| catalog.uk_ftl)]
        fn parse_without_syntax_errors(#[case] source: fn(&MessageCatalog) -> &'static str) {
            for catalog in registered_catalogs() {
                assert!(
                    FluentResource::try_new(source(&catalog).to_owned()).is_ok(),
                    "{} has a syntax error",
                    catalog.namespace
                );
            }
        }

        #[test]
        fn have_no_problems() {
            assert_eq!(registered_catalog_problems(), Vec::new());
        }

        #[rstest]
        #[case::en(Language::En, |catalog: &MessageCatalog| catalog.en_ftl)]
        #[case::uk(Language::Uk, |catalog: &MessageCatalog| catalog.uk_ftl)]
        fn yield_their_source_as_language_fragments(
            #[case] language: Language,
            #[case] source: fn(&MessageCatalog) -> &'static str,
        ) {
            let yielded: Vec<&str> = fragments(language).collect();

            assert_eq!(
                yielded,
                registered_catalogs().iter().map(source).collect::<Vec<_>>()
            );
        }
    }

    mod catalog_problems {
        use super::*;

        #[test]
        fn reports_malformed_namespace() {
            assert_eq!(
                super::super::catalog_problems(&[], &[catalog("Bad-Space", GOOD_CODES)]),
                vec![CatalogProblem::Malformed(TypesError::MalformedNamespace(
                    "Bad-Space"
                ))]
            );
        }

        #[rstest]
        #[case::foreign(
            OTHER_CODES,
            TypesError::ForeignCode {
                namespace: "alpha",
                code: MessageCode::from_static("beta", "one"),
            }
        )]
        #[case::repeated(
            DUPLICATE_CODES,
            TypesError::DuplicateCode(MessageCode::from_static("alpha", "one"))
        )]
        fn reports_malformed_code(
            #[case] codes: &'static [MessageCode],
            #[case] problem: TypesError,
        ) {
            assert_eq!(
                super::super::catalog_problems(&[], &[catalog("alpha", codes)]),
                vec![CatalogProblem::Malformed(problem)]
            );
        }

        #[rstest]
        #[case::owning_namespace_registered_twice(
            &[],
            &[catalog("alpha", GOOD_CODES), catalog("alpha", SECOND_ALPHA_CODES)]
        )]
        #[case::owning_catalog_uses_shared_namespace(
            &[catalog("alpha", GOOD_CODES)],
            &[catalog("alpha", SECOND_ALPHA_CODES)]
        )]
        fn reports_duplicate_namespace(
            #[case] shared: &[MessageCatalog],
            #[case] owning: &[MessageCatalog],
        ) {
            assert_eq!(
                super::super::catalog_problems(shared, owning),
                vec![CatalogProblem::DuplicateNamespace("alpha")]
            );
        }

        #[test]
        fn accepts_namespace_shared_inside_shared_list() {
            assert_eq!(
                super::super::catalog_problems(
                    &[
                        catalog("alpha", GOOD_CODES),
                        catalog("alpha", SECOND_ALPHA_CODES)
                    ],
                    &[]
                ),
                Vec::new()
            );
        }

        #[test]
        fn reports_code_declared_by_two_shared_catalogs() {
            assert_eq!(
                super::super::catalog_problems(
                    &[catalog("alpha", GOOD_CODES), catalog("alpha", GOOD_CODES)],
                    &[]
                ),
                vec![CatalogProblem::DuplicateCode(MessageCode::from_static(
                    "alpha", "one"
                ))]
            );
        }

        #[test]
        fn accepts_distinct_well_formed_catalogs() {
            assert_eq!(
                super::super::catalog_problems(
                    &[],
                    &[catalog("alpha", GOOD_CODES), catalog("beta", OTHER_CODES)]
                ),
                Vec::new()
            );
        }
    }

    fn plain(text: String) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    mod ukrainian_condition {
        use super::*;

        fn every_trigger() -> TriggerRegistry {
            let mut registry = TriggerRegistry::new();
            forge_engine::register_core_triggers(&mut registry).unwrap();
            forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
            forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
            forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
            forge_obs::register_obs_triggers(&mut registry).unwrap();
            forge_vtube::register_vtube_triggers(&mut registry).unwrap();
            forge_midi::register_midi_triggers(&mut registry).unwrap();
            forge_hotkey::register_hotkey_triggers(&mut registry).unwrap();
            registry
        }

        fn config<const N: usize>(entries: [(&str, Variant); N]) -> TriggerConfig {
            entries
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect()
        }

        fn text(value: &str) -> Variant {
            Variant::String(value.to_owned())
        }

        fn shown(kind: &str, config: &TriggerConfig) -> String {
            install_language(Language::Uk);
            let registry = every_trigger();
            let descriptor = registry
                .get(kind)
                .unwrap_or_else(|| panic!("unknown trigger {kind}"));
            plain(resolve_user_text(&descriptor.condition_display(config)).primary)
        }

        #[rstest]
        #[case::twitch_any_message("twitch.chat.message", config([]), "будь-який")]
        #[case::twitch_first_chatters(
            "twitch.chat.message",
            config([("first_chatters_only", Variant::Bool(true))]),
            "нові глядачі чату"
        )]
        #[case::kick_command_phrase(
            "kick.chat.command",
            config([("phrase", text("!hi"))]),
            "\"!hi\""
        )]
        #[case::youtube_any_command("youtube.chat.command", config([]), "будь-який")]
        fn renders_shared_chat_condition(
            #[case] kind: &str,
            #[case] config: TriggerConfig,
            #[case] expected: &str,
        ) {
            assert_eq!(shown(kind, &config), expected);
        }

        #[rstest]
        #[case::any_donation("donation.received", config([]), "будь-який сервіс донатів")]
        #[case::donation_provider(
            "donation.received",
            config([("provider", text("monobank"))]),
            "сервіс = monobank"
        )]
        #[case::any_custom_event("script.event.custom", config([]), "будь-яка подія")]
        #[case::named_custom_event(
            "script.event.custom",
            config([("event_name", text("boss"))]),
            "подія = boss"
        )]
        fn renders_core_condition(
            #[case] kind: &str,
            #[case] config: TriggerConfig,
            #[case] expected: &str,
        ) {
            assert_eq!(shown(kind, &config), expected);
        }

        #[rstest]
        #[case::cheer_one_bit(
            "twitch.support.cheer",
            config([("min_bits", Variant::Int(1))]),
            ">= 1 біт"
        )]
        #[case::cheer_few_bits(
            "twitch.support.cheer",
            config([("min_bits", Variant::Int(3))]),
            ">= 3 біти"
        )]
        #[case::cheer_many_bits(
            "twitch.support.cheer",
            config([("min_bits", Variant::Int(5))]),
            ">= 5 бітів"
        )]
        #[case::cheer_message_range(
            "twitch.chat.cheer_message",
            config([("min_bits", Variant::Int(5)), ("max_bits", Variant::Int(21))]),
            "5-21 біт"
        )]
        #[case::charity_amount(
            "twitch.support.charity_donation",
            config([("min_amount_cents", Variant::Int(11))]),
            "сума >= 11 центів"
        )]
        #[case::hype_train_level(
            "twitch.support.hype_train_progress",
            config([("min_level", Variant::Int(2))]),
            "рівень >= 2"
        )]
        #[case::known_redemption_status(
            "twitch.channel_points.redemption_updated",
            config([("status_filter", text("fulfilled"))]),
            "статус = виконано"
        )]
        #[case::unknown_redemption_status(
            "twitch.channel_points.redemption_updated",
            config([("status_filter", text("custom"))]),
            "статус = custom"
        )]
        #[case::whisper_sender_text(
            "twitch.chat.whisper",
            config([("from_user", text("ann")), ("match_text", text("hi"))]),
            "від ann · текст збігається з \"hi\""
        )]
        fn renders_twitch_condition(
            #[case] kind: &str,
            #[case] config: TriggerConfig,
            #[case] expected: &str,
        ) {
            assert_eq!(shown(kind, &config), expected);
        }

        #[rstest]
        #[case::youtube_permanent_ban(
            "youtube.channel.user_banned",
            config([("ban_type_filter", text("permanent"))]),
            "лише постійне блокування"
        )]
        #[case::obs_scene(
            forge_obs::vocabulary::trigger_ids::SCENE_CHANGED,
            config([("scene", text("Gameplay"))]),
            "сцена = Gameplay"
        )]
        #[case::obs_recording_started(
            forge_obs::vocabulary::trigger_ids::RECORDING_STARTED,
            config([]),
            "запис розпочато"
        )]
        #[case::vtube_any_model("vtube.model.loaded", config([]), "будь-яка модель")]
        #[case::any_hotkey("hotkey.global.pressed", config([]), "будь-яка гаряча клавіша")]
        fn renders_integration_condition(
            #[case] kind: &str,
            #[case] config: TriggerConfig,
            #[case] expected: &str,
        ) {
            assert_eq!(shown(kind, &config), expected);
        }

        #[rstest]
        #[case::any_note(
            "midi.input.note_on",
            config([]),
            "будь-яка нота · будь-який канал"
        )]
        #[case::joined_parts(
            "midi.input.note_on",
            config([
                ("note", Variant::Int(60)),
                ("channel", Variant::Int(2)),
                ("device", text("Pad")),
            ]),
            "нота=60 · канал=3 · пристрій=Pad"
        )]
        #[case::known_direction(
            "midi.device.connected",
            config([("direction", text("input"))]),
            "напрямок=вхід"
        )]
        #[case::unknown_direction(
            "midi.device.connected",
            config([("direction", text("thru"))]),
            "напрямок=thru"
        )]
        fn renders_midi_condition(
            #[case] kind: &str,
            #[case] config: TriggerConfig,
            #[case] expected: &str,
        ) {
            assert_eq!(shown(kind, &config), expected);
        }
    }

    mod date_pattern_reason {
        use super::*;

        fn date_reason(name: &'static str) -> MessageRef {
            MessageRef::new(MessageCode::from_static("condition", name))
        }

        fn empty() -> MessageRef {
            date_reason("date_pattern_empty")
        }

        fn unterminated_quote() -> MessageRef {
            date_reason("date_pattern_unterminated_quote").with_arg("position", 0_usize)
        }

        fn unsupported_letter() -> MessageRef {
            date_reason("date_pattern_unsupported_letter")
                .with_arg("letter", VerbatimText::new("q"))
                .with_arg("position", 0_usize)
        }

        fn unsupported_length() -> MessageRef {
            date_reason("date_pattern_unsupported_length")
                .with_arg("letter", VerbatimText::new("H"))
                .with_arg("spelling", VerbatimText::new("HHH"))
                .with_arg("position", 0_usize)
        }

        fn replaced_spelling() -> MessageRef {
            date_reason("date_pattern_replaced_spelling")
                .with_arg("spelling", VerbatimText::new("tt"))
                .with_arg("replacement", VerbatimText::new("a"))
                .with_arg("position", 0_usize)
        }

        #[rstest]
        #[case::empty("", empty())]
        #[case::unterminated_quote("'HH", unterminated_quote())]
        #[case::unsupported_letter("qq", unsupported_letter())]
        #[case::unsupported_length("HHH", unsupported_length())]
        #[case::replaced_spelling("tt", replaced_spelling())]
        fn reads_like_parser_error_in_english(#[case] pattern: &str, #[case] reason: MessageRef) {
            install_language(Language::En);
            let parser_error = DatePattern::parse(pattern).unwrap_err().to_string();

            assert_eq!(plain(resolve_message(&reason).primary), parser_error);
        }

        #[rstest]
        #[case::empty(empty(), "шаблон дати порожній")]
        #[case::unterminated_quote(
            unterminated_quote(),
            "текст у лапках, що починається на позиції 0, не закрито символом '"
        )]
        #[case::unsupported_letter(
            unsupported_letter(),
            "'q' на позиції 0 не є літерою шаблону дати; візьміть звичайний текст в одинарні лапки"
        )]
        #[case::unsupported_length(
            unsupported_length(),
            "'HHH' на позиції 0 має непідтримувану довжину для 'H'"
        )]
        #[case::replaced_spelling(
            replaced_spelling(),
            "'tt' на позиції 0 не підтримується; використайте 'a'"
        )]
        fn renders_in_ukrainian(#[case] reason: MessageRef, #[case] expected: &str) {
            install_language(Language::Uk);

            assert_eq!(plain(resolve_message(&reason).primary), expected);
        }
    }
}
