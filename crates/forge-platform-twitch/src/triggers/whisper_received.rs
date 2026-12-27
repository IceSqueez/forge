use super::spec::TwitchTriggerSpec;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, ConfigProblem, ConfigReason, FormField,
    TriggerCategory, TriggerVariables, joined_condition,
};
use forge_types::{
    DeclaredVariable, MessageRef, RecoverMutex, TriggerConfig, UserText, Variant, VariantKind,
};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tracing::warn;

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::whisper as whisper_fields;
use crate::vocabulary::{event_kinds, messages, trigger_ids};

const COMPILED_PATTERN_CACHE_LIMIT: usize = 64;
const MATCH_TEXT_KEY: &str = "match_text";
const MATCH_IS_REGEX_KEY: &str = "match_is_regex";

fn compiled_pattern(pattern: &str) -> Option<Regex> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Regex>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock_recover();
    if let Some(compiled) = cache.get(pattern) {
        return compiled.clone();
    }
    if cache.len() >= COMPILED_PATTERN_CACHE_LIMIT {
        cache.clear();
    }
    let compiled = match Regex::new(pattern) {
        Ok(compiled) => Some(compiled),
        Err(e) => {
            warn!(error = %e, "whisper trigger pattern does not compile; the trigger never matches");
            None
        }
    };
    cache.insert(pattern.to_owned(), compiled.clone());
    compiled
}

fn match_text(config: &TriggerConfig) -> &str {
    config
        .get(MATCH_TEXT_KEY)
        .and_then(Variant::as_str)
        .unwrap_or("")
        .trim()
}

fn match_is_regex(config: &TriggerConfig) -> bool {
    config
        .get(MATCH_IS_REGEX_KEY)
        .and_then(Variant::as_bool)
        .unwrap_or(false)
}

fn config_fields() -> Vec<FormField> {
    vec![
        FormField::Text {
            key: "from_user",
            label: "From user (login)",
            placeholder: "any",
        },
        FormField::Text {
            key: MATCH_TEXT_KEY,
            label: "Match text",
            placeholder: "leave empty to match all",
        },
        FormField::Toggle {
            key: MATCH_IS_REGEX_KEY,
            label: "Use regex",
        },
    ]
}

fn check_config(config: &TriggerConfig) -> Result<(), ConfigProblem> {
    let pattern = match_text(config);
    if !match_is_regex(config) || pattern.is_empty() {
        return Ok(());
    }
    Regex::new(pattern).map(drop).map_err(|error| {
        ConfigProblem::field(
            MATCH_TEXT_KEY,
            ConfigReason::Coded(messages::whisper_pattern_invalid(&error.to_string())),
        )
    })
}

fn condition_display(config: &TriggerConfig) -> UserText {
    let filter_text = |key: &str| {
        config
            .get(key)
            .and_then(Variant::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let parts: Vec<MessageRef> = filter_text("from_user")
        .map(messages::condition_whisper_from)
        .into_iter()
        .chain(filter_text(MATCH_TEXT_KEY).map(messages::condition_whisper_text))
        .collect();
    if parts.is_empty() {
        messages::CONDITION_ANY_WHISPER.into()
    } else {
        joined_condition(parts)
    }
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let from_user = config
        .get("from_user")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();

    if !from_user.is_empty() {
        let sender_login = event
            .payload
            .get(whisper_fields::USER)
            .and_then(|u| u.get(whisper_fields::USER_LOGIN))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        if sender_login != from_user {
            return false;
        }
    }

    let wanted_text = match_text(config);

    if wanted_text.is_empty() {
        return true;
    }

    let whisper_text = event
        .payload
        .get(whisper_fields::WHISPER)
        .and_then(|w| w.get(whisper_fields::WHISPER_TEXT))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if match_is_regex(config) {
        compiled_pattern(wanted_text).is_some_and(|re| re.is_match(whisper_text))
    } else {
        whisper_text.contains(wanted_text)
    }
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), sender_identity)
            .message_text(whisper_text)
            .event_specific(
                DeclaredVariable {
                    name: "whisper.thread_id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::text(event, whisper_fields::WHISPER_THREAD_ID))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "user.color".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        whisper_fields::USER,
                        whisper_fields::USER_COLOR,
                    ))
                },
            )
            .legacy("whisper.text", CanonicalVariable::MessageText)
            .legacy(
                "user.id",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Id),
            )
            .legacy(
                "user.login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            )
            .legacy(
                "user.display_name",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHAT_WHISPER,
    category: TriggerCategory::Chat,
    label: "Whisper received",
    summary: "Fires when the bot account receives a whisper",
    search_text: "twitch whisper dm direct message private received bot chat",
    icon: "message-circle",
    kind: event_kinds::USER_WHISPER_MESSAGE,
    variables,
    matches,
    config_fields,
    condition_display,
    check_config,
    ..TwitchTriggerSpec::BASE
};

fn sender_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(whisper_fields::USER),
        whisper_fields::USER_ID,
        whisper_fields::USER_LOGIN,
        whisper_fields::USER_DISPLAY_NAME,
    )
}

fn whisper_text(event: &Event) -> String {
    payload_read::nested_text(event, whisper_fields::WHISPER, whisper_fields::WHISPER_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn whisper_event(from_login: &str, text: &str) -> Event {
        twitch_event(
            "twitch.user.whisper.message",
            serde_json::json!({
                "user": { "id": "42", "login": from_login, "display_name": "BobX", "color": "#00FF00" },
                "whisper": { "text": text },
                "whisper_thread_id": "thread-7"
            }),
        )
    }

    fn regex_config(pattern: &str) -> TriggerConfig {
        config(&[
            ("match_text", text(pattern)),
            ("match_is_regex", Variant::Bool(true)),
        ])
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::no_filters(TriggerConfig::new(), "bobx", "hi", true)]
        #[case::sender_other_case(config(&[("from_user", text("BobX"))]), "bobx", "hi", true)]
        #[case::other_sender(config(&[("from_user", text("bobx"))]), "alice", "hi", false)]
        #[case::substring_present(config(&[("match_text", text("secret"))]), "bobx", "the secret code", true)]
        #[case::substring_absent(config(&[("match_text", text("secret"))]), "bobx", "nothing here", false)]
        #[case::regex_hit(regex_config(r"^!play\s+\d+$"), "bobx", "!play 42", true)]
        #[case::regex_miss(regex_config(r"^!play\s+\d+$"), "bobx", "!play later", false)]
        #[case::invalid_regex(regex_config("["), "bobx", "[bracket", false)]
        #[case::sender_with_text_both_pass(config(&[("from_user", text("bobx")), ("match_text", text("hello"))]), "bobx", "well hello", true)]
        #[case::sender_with_text_text_fails(config(&[("from_user", text("bobx")), ("match_text", text("hello"))]), "bobx", "goodbye", false)]
        #[case::sender_with_text_sender_fails(config(&[("from_user", text("bobx")), ("match_text", text("hello"))]), "alice", "well hello", false)]
        fn filters_admit_matching_whisper(
            #[case] cfg: TriggerConfig,
            #[case] from_login: &str,
            #[case] message: &str,
            #[case] fires: bool,
        ) {
            assert_eq!(
                SPEC.matches_trigger(&cfg, &whisper_event(from_login, message)),
                fires
            );
        }

        #[test]
        fn invalid_pattern_warns_once_across_repeated_matches() {
            let cfg = regex_config("(unclosed-group-only-this-test-uses");
            let event = whisper_event("bobx", "anything");

            let (_, lines) =
                forge_test_support::log_capture::capture_blocking(tracing::Level::WARN, async {
                    [
                        SPEC.matches_trigger(&cfg, &event),
                        SPEC.matches_trigger(&cfg, &event),
                    ]
                });

            let warnings = lines
                .iter()
                .filter(|line| line.message().contains("does not compile"))
                .count();
            assert_eq!(warnings, 1);
        }

        #[test]
        fn repeated_patterns_keep_own_verdicts() {
            let event = whisper_event("bobx", "hello");
            let hits = regex_config("^hel+o$");
            let misses = regex_config("^bye$");

            let verdicts =
                [&hits, &misses, &hits, &misses].map(|cfg| SPEC.matches_trigger(cfg, &event));

            assert_eq!(verdicts, [true, false, true, false]);
        }
    }

    mod check_config {
        use super::*;

        #[rstest]
        #[case::open_bracket("[")]
        #[case::unclosed_group("  (unclosed  ")]
        fn refuses_uncompilable_pattern_on_text_field(#[case] pattern: &str) {
            let problem = SPEC.check_config(&regex_config(pattern)).unwrap_err();

            let ConfigReason::Coded(message) = problem.reason else {
                panic!("{pattern:?} must be refused with a coded reason");
            };
            assert_eq!(
                (
                    problem.field.as_deref(),
                    message.code().to_string(),
                    message.detail().is_some()
                ),
                (
                    Some("match_text"),
                    "twitch.whisper_pattern_invalid".to_owned(),
                    true
                )
            );
        }

        #[rstest]
        #[case::empty_config(TriggerConfig::new())]
        #[case::empty_pattern(regex_config(""))]
        #[case::blank_pattern(regex_config("   "))]
        #[case::valid_pattern(regex_config(r"^!play\s+\d+$"))]
        #[case::padded_pattern(regex_config(" ^trimmed$ "))]
        #[case::plain_text_bracket(config(&[("match_text", text("["))]))]
        #[case::regex_off_bracket(config(&[("match_text", text("[")), ("match_is_regex", Variant::Bool(false))]))]
        fn accepts_pattern_matcher_never_compiles_or_compiles_cleanly(#[case] cfg: TriggerConfig) {
            assert_eq!(SPEC.check_config(&cfg), Ok(()));
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_whisper_with_sender() {
            let stack = SPEC.build_arg_stack(&whisper_event("bobx", "the message"));
            let (actual, wanted) = published(
                &stack,
                &[
                    ("whisper.text", text("the message")),
                    ("whisper.thread_id", text("thread-7")),
                    ("user.id", text("42")),
                    ("user.login", text("bobx")),
                    ("user.display_name", text("BobX")),
                    ("user.color", text("#00FF00")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn names_sender_by_login_without_display_name() {
            let event = twitch_event(
                "twitch.user.whisper.message",
                serde_json::json!({
                    "user": { "id": "42", "login": "bobx", "display_name": "" },
                    "whisper": { "text": "psst" }
                }),
            );
            assert_eq!(
                SPEC.build_arg_stack(&event).get("user.display_name"),
                Some(&text("bobx"))
            );
        }
    }
}
