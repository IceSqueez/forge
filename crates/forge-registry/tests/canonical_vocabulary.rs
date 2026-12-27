use std::collections::BTreeSet;

use forge_events::{Event, EventSource};
use forge_registry::{ActorBlock, ActorIdentity, LoginSlot, TriggerVariables, money_value};
use forge_registry::{
    ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, MoneySlot, VariableStanding,
};
use rstest::rstest;

use forge_types::{CurrencyCode, DeclaredVariable, MoneyAmount, PlatformId, Variant, VariantKind};

const CANONICAL_ROSTER: &[(&str, VariantKind)] = &[
    ("user_id", VariantKind::String),
    ("user_name", VariantKind::String),
    ("user_login", VariantKind::String),
    ("user_platform", VariantKind::String),
    ("moderator_id", VariantKind::String),
    ("moderator_name", VariantKind::String),
    ("moderator_login", VariantKind::String),
    ("moderator_platform", VariantKind::String),
    ("gifter_id", VariantKind::String),
    ("gifter_name", VariantKind::String),
    ("gifter_login", VariantKind::String),
    ("gifter_platform", VariantKind::String),
    ("recipient_id", VariantKind::String),
    ("recipient_name", VariantKind::String),
    ("recipient_login", VariantKind::String),
    ("recipient_platform", VariantKind::String),
    ("message_text", VariantKind::String),
    ("message_id", VariantKind::String),
    ("viewer_count", VariantKind::Int),
    ("bits_amount", VariantKind::Int),
    ("gift_count", VariantKind::Int),
    ("sub_cumulative_months", VariantKind::Int),
    ("sub_streak_months", VariantKind::Int),
    ("sub_tier", VariantKind::String),
    ("amount_micros", VariantKind::Int),
    ("amount", VariantKind::Float),
    ("currency", VariantKind::String),
    ("amount_formatted", VariantKind::String),
];

fn no_payload() -> Event {
    Event::new(EventSource::Core, "test.event", serde_json::Value::Null)
}

fn twitch_block(role: ActorRole) -> ActorBlock {
    ActorBlock {
        role,
        platform: PlatformId::Twitch,
        login: LoginSlot::Declared,
    }
}

fn identity(id: &str, display_name: &str, login: Option<&str>) -> ActorIdentity {
    ActorIdentity {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
        login: login.map(str::to_owned),
    }
}

fn text(value: &'static str) -> DeclaredVariable {
    DeclaredVariable {
        name: value.to_owned(),
        kind: VariantKind::String,
        synthesis: None,
    }
}

fn flag(value: &'static str) -> DeclaredVariable {
    DeclaredVariable {
        name: value.to_owned(),
        kind: VariantKind::Bool,
        synthesis: None,
    }
}

fn one_of_every_entry_kind() -> TriggerVariables {
    TriggerVariables::new()
        .legacy("sub_message", CanonicalVariable::MessageText)
        .event_specific(flag("share_streak"), |_| Variant::Bool(true))
        .sub_tier(|_| "1000".to_owned())
        .message_text(|_| "thanks for the stream".to_owned())
        .actor(twitch_block(ActorRole::Principal), |_| {
            identity("222", "LoyalFan", Some("loyalfan"))
        })
        .count(CanonicalCount::SubStreakMonths, |_| 6)
        .event_specific(text("followed_at"), |_| {
            Variant::String("2026-09-21T00:00:00Z".to_owned())
        })
}

fn declared_names(variables: &TriggerVariables) -> Vec<String> {
    variables
        .declarations()
        .into_iter()
        .map(|variable| variable.declared.name.clone())
        .collect()
}

fn legacy_aliases_of_a_twitch_chatter() -> TriggerVariables {
    TriggerVariables::new()
        .legacy(
            "display_name",
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
        )
        .legacy("count", CanonicalVariable::Count(CanonicalCount::GiftCount))
        .actor(twitch_block(ActorRole::Principal), |_| {
            identity("222", "", Some("loyalfan"))
        })
        .count(CanonicalCount::GiftCount, |_| 0)
}

fn standings(variables: &TriggerVariables) -> Vec<(String, Option<&'static str>)> {
    variables
        .declarations()
        .into_iter()
        .map(|variable| {
            (
                variable.declared.name.clone(),
                variable
                    .standing
                    .superseded_by()
                    .map(CanonicalVariable::name),
            )
        })
        .collect()
}

mod roster {
    use super::*;

    #[test]
    fn is_this_list_of_names_with_kinds_in_this_order() {
        let actual: Vec<(&str, VariantKind)> = CanonicalVariable::all()
            .into_iter()
            .map(|canonical| (canonical.name(), canonical.kind()))
            .collect();

        assert_eq!(actual, CANONICAL_ROSTER);
    }

    #[test]
    fn every_variable_holds_distinct_place_in_declaration_order() {
        let orders: Vec<u16> = CanonicalVariable::all()
            .into_iter()
            .map(CanonicalVariable::order)
            .collect();

        assert!(
            orders.windows(2).all(|pair| pair[0] < pair[1]),
            "{orders:?}"
        );
    }
}

mod actor_block {
    use super::*;

    fn youtube_viewer() -> TriggerVariables {
        TriggerVariables::new().actor(
            ActorBlock {
                role: ActorRole::Principal,
                platform: PlatformId::YouTube,
                login: LoginSlot::PlatformHasNone,
            },
            |_| identity("UC123", "Chat Watcher", None),
        )
    }

    #[test]
    fn platform_without_logins_omits_login_from_schema() {
        assert_eq!(
            declared_names(&youtube_viewer()),
            ["user_id", "user_name", "user_platform"]
        );
    }

    #[test]
    fn platform_without_logins_omits_login_from_arg_stack() {
        assert_eq!(
            youtube_viewer()
                .arg_stack(&no_payload())
                .snapshot()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            ["user_id", "user_name", "user_platform"]
        );
    }

    #[rstest]
    #[case::display_name_and_login("LoyalFan", Some("loyalfan"), "LoyalFan")]
    #[case::display_name_only("LoyalFan", None, "LoyalFan")]
    #[case::login_only("", Some("loyalfan"), "loyalfan")]
    #[case::neither("", None, "")]
    fn shown_name_falls_back_to_login(
        #[case] display_name: &'static str,
        #[case] login: Option<&'static str>,
        #[case] expected: &str,
    ) {
        let stack = TriggerVariables::new()
            .actor(twitch_block(ActorRole::Principal), move |_| {
                identity("222", display_name, login)
            })
            .arg_stack(&no_payload());

        assert_eq!(
            stack.get("user_name"),
            Some(&Variant::String(expected.to_owned()))
        );
    }

    #[rstest]
    #[case::display_name_and_login("LoyalFan", Some("loyalfan"), "loyalfan")]
    #[case::display_name_only("LoyalFan", None, "")]
    #[case::login_only("", Some("loyalfan"), "loyalfan")]
    #[case::neither("", None, "")]
    fn login_is_empty_only_when_platform_sent_none(
        #[case] display_name: &'static str,
        #[case] login: Option<&'static str>,
        #[case] expected: &str,
    ) {
        let stack = TriggerVariables::new()
            .actor(twitch_block(ActorRole::Principal), move |_| {
                identity("222", display_name, login)
            })
            .arg_stack(&no_payload());

        assert_eq!(
            stack.get("user_login"),
            Some(&Variant::String(expected.to_owned()))
        );
    }
}

mod declaration {
    use super::*;

    fn declared_set() -> BTreeSet<String> {
        one_of_every_entry_kind()
            .schema()
            .variables
            .iter()
            .map(|variable| variable.name.clone())
            .collect()
    }

    #[test]
    fn every_declared_name_carries_value() {
        let published: BTreeSet<String> = one_of_every_entry_kind()
            .arg_stack(&no_payload())
            .snapshot()
            .keys()
            .cloned()
            .collect();

        assert!(
            declared_set().is_subset(&published),
            "{:?}",
            declared_set().difference(&published).collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_published_value_has_declared_name() {
        let published: BTreeSet<String> = one_of_every_entry_kind()
            .arg_stack(&no_payload())
            .snapshot()
            .keys()
            .cloned()
            .collect();

        assert!(
            published.is_subset(&declared_set()),
            "{:?}",
            published.difference(&declared_set()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_published_value_has_its_declared_kind() {
        let variables = one_of_every_entry_kind();
        let stack = variables.arg_stack(&no_payload()).snapshot();

        for variable in &variables.schema().variables {
            assert_eq!(
                stack.get(&variable.name).map(VariantKind::from_variant),
                Some(variable.kind),
                "'{}'",
                variable.name,
            );
        }
    }

    #[test]
    fn canonical_entries_come_ahead_of_event_specific_then_legacy_entries() {
        assert_eq!(
            declared_names(&one_of_every_entry_kind()),
            [
                "user_id",
                "user_name",
                "user_login",
                "user_platform",
                "message_text",
                "sub_streak_months",
                "sub_tier",
                "share_streak",
                "followed_at",
                "sub_message",
            ]
        );
    }
}

mod legacy_entry {
    use super::*;

    #[test]
    fn carries_its_canonical_twins_value() {
        let stack = one_of_every_entry_kind().arg_stack(&no_payload());

        assert_eq!(
            stack.get("sub_message"),
            Some(&Variant::String("thanks for the stream".to_owned()))
        );
    }

    #[test]
    fn names_twin_it_defers_to() {
        let standings = standings(&one_of_every_entry_kind());

        assert_eq!(
            standings
                .iter()
                .find(|(name, _)| name == "sub_message")
                .map(|(_, superseded_by)| *superseded_by),
            Some(Some("message_text"))
        );
    }

    #[test]
    fn is_only_entry_naming_canonical_replacement() {
        let standings = standings(&one_of_every_entry_kind());

        assert!(
            standings
                .iter()
                .filter(|(name, _)| name != "sub_message")
                .all(|(_, superseded_by)| superseded_by.is_none()),
            "{standings:?}"
        );
    }

    #[test]
    fn declares_its_twins_kind_with_synthesis_hint_under_its_own_name() {
        let declarations = legacy_aliases_of_a_twitch_chatter().declarations();
        let twin_of = |canonical: CanonicalVariable| {
            declarations
                .iter()
                .find(|variable| variable.standing == VariableStanding::Canonical(canonical))
                .map(|variable| variable.declared.clone())
        };

        let legacy: Vec<Option<DeclaredVariable>> = declarations
            .iter()
            .filter(|variable| variable.standing.superseded_by().is_some())
            .map(|variable| Some(variable.declared.clone()))
            .collect();
        let expected: Vec<Option<DeclaredVariable>> = [
            (
                "display_name",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name),
            ),
            ("count", CanonicalVariable::Count(CanonicalCount::GiftCount)),
        ]
        .into_iter()
        .map(|(name, canonical)| {
            twin_of(canonical).map(|twin| DeclaredVariable {
                name: name.to_owned(),
                ..twin
            })
        })
        .collect();
        assert_eq!(legacy, expected);
    }

    #[test]
    fn takes_value_its_twin_publishes_after_twins_own_fallbacks() {
        let stack = legacy_aliases_of_a_twitch_chatter().arg_stack(&no_payload());

        assert_eq!(
            (stack.get("display_name"), stack.get("count")),
            (
                Some(&Variant::String("loyalfan".to_owned())),
                Some(&Variant::Int(CanonicalCount::GiftCount.floor())),
            )
        );
    }

    fn twinless() -> TriggerVariables {
        TriggerVariables::new()
            .legacy(
                "months",
                CanonicalVariable::Count(CanonicalCount::SubCumulativeMonths),
            )
            .message_text(|_| "hi".to_owned())
    }

    #[test]
    fn without_canonical_twin_is_still_declared() {
        assert!(declared_names(&twinless()).contains(&"months".to_owned()));
    }

    #[test]
    fn without_canonical_twin_is_left_out_of_arg_stack() {
        assert_eq!(twinless().arg_stack(&no_payload()).get("months"), None);
    }
}

mod money {
    use super::*;

    #[test]
    fn amount_beyond_int_range_saturates_micros_slot_instead_of_wrapping() {
        let huge = MoneyAmount::from_micros(u64::MAX, CurrencyCode::parse("UAH").unwrap());

        assert_eq!(
            money_value(MoneySlot::AmountMicros, Some(&huge)),
            Variant::Int(i64::MAX)
        );
    }
}

mod chat_message_id {
    use super::*;

    fn message_id_variables() -> TriggerVariables {
        TriggerVariables::new().chat_message_id(|_| "msg-7".to_owned())
    }

    #[rstest]
    #[case::canonical("message_id")]
    #[case::legacy_alias("chat.message_id")]
    fn publishes_id_under(#[case] name: &str) {
        let stack = message_id_variables().arg_stack(&no_payload());

        assert_eq!(stack.get(name), Some(&Variant::String("msg-7".to_owned())));
    }

    #[test]
    fn declares_legacy_alias_deferring_to_canonical_name() {
        let standings: Vec<(String, VariableStanding)> = message_id_variables()
            .declarations()
            .into_iter()
            .map(|variable| (variable.declared.name.clone(), variable.standing))
            .collect();

        assert_eq!(
            standings,
            [
                (
                    "message_id".to_owned(),
                    VariableStanding::Canonical(CanonicalVariable::MessageId)
                ),
                (
                    "chat.message_id".to_owned(),
                    VariableStanding::Legacy(CanonicalVariable::MessageId)
                ),
            ]
        );
    }
}
