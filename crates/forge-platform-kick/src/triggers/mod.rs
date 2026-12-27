pub(crate) mod ban;
pub(crate) mod chat;
pub(crate) mod chat_command;
pub(crate) mod host;
pub(crate) mod livestream_metadata;
pub(crate) mod livestream_status;
pub(crate) mod message_deleted;
mod payload_read;
pub(crate) mod reward_redeemed;
pub(crate) mod sub;
pub(crate) mod sub_gift;

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource};
    use forge_registry::{
        ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, TriggerKindDescriptor,
        TriggerRegistry,
    };
    use rstest::rstest;
    use serde_json::json;

    use super::payload_read;
    use crate::register_kick_triggers;

    fn kick_registry() -> TriggerRegistry {
        let mut registry = TriggerRegistry::new();
        register_kick_triggers(&mut registry).unwrap();
        registry
    }

    fn declared_names(descriptor: &dyn TriggerKindDescriptor) -> Vec<String> {
        descriptor
            .output_schema()
            .map(|schema| {
                schema
                    .variables
                    .into_iter()
                    .map(|variable| variable.name)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn field_event(value: serde_json::Value) -> Event {
        Event::new(EventSource::Kick, "kick.probe", json!({ "field": value }))
    }

    mod payload_reads {
        use super::*;

        fn flat_text(wire: serde_json::Value) -> String {
            payload_read::text(&field_event(wire), "field")
        }

        fn nested_text(wire: serde_json::Value) -> String {
            payload_read::nested_text(Some(&json!({ "field": wire })), "field")
        }

        #[rstest]
        #[case::string(json!("hello stream"), "hello stream")]
        #[case::empty_string(json!(""), "")]
        #[case::null(json!(null), "")]
        #[case::integer(json!(7), "")]
        #[case::boolean(json!(true), "")]
        #[case::array(json!([]), "")]
        #[case::object(json!({}), "")]
        fn text_reads_only_json_string(
            #[case] wire: serde_json::Value,
            #[case] expected: &str,
            #[values(flat_text, nested_text)] read: fn(serde_json::Value) -> String,
        ) {
            assert_eq!(read(wire), expected);
        }

        #[test]
        fn text_is_empty_when_field_is_absent() {
            assert_eq!(payload_read::text(&field_event(json!(1)), "absent"), "");
        }

        #[test]
        fn nested_text_is_empty_without_parent() {
            assert_eq!(payload_read::nested_text(None, "field"), "");
        }

        #[rstest]
        #[case::positive(json!(300), 300)]
        #[case::zero(json!(0), 0)]
        #[case::negative(json!(-5), -5)]
        #[case::float(json!(3.7), 0)]
        #[case::numeric_string(json!("300"), 0)]
        #[case::null(json!(null), 0)]
        #[case::boolean(json!(true), 0)]
        #[case::array(json!([1]), 0)]
        #[case::object(json!({}), 0)]
        fn number_reads_only_json_integer(#[case] wire: serde_json::Value, #[case] expected: i64) {
            assert_eq!(payload_read::number(&field_event(wire), "field"), expected);
        }

        #[test]
        fn number_is_zero_when_field_is_absent() {
            assert_eq!(payload_read::number(&field_event(json!(1)), "absent"), 0);
        }

        #[rstest]
        #[case::true_flag(json!(true), true)]
        #[case::false_flag(json!(false), false)]
        #[case::string(json!("true"), false)]
        #[case::integer(json!(1), false)]
        #[case::null(json!(null), false)]
        #[case::array(json!([]), false)]
        fn flag_reads_only_json_boolean(#[case] wire: serde_json::Value, #[case] expected: bool) {
            assert_eq!(payload_read::flag(&field_event(wire), "field"), expected);
        }

        #[test]
        fn flag_is_false_when_field_is_absent() {
            assert!(!payload_read::flag(&field_event(json!(true)), "absent"));
        }

        #[rstest]
        #[case::small(json!(42), "42")]
        #[case::zero(json!(0), "0")]
        #[case::max(json!(u64::MAX), "18446744073709551615")]
        #[case::negative(json!(-1), "")]
        #[case::numeric_string(json!("42"), "")]
        #[case::float(json!(4.2), "")]
        #[case::null(json!(null), "")]
        #[case::object(json!({}), "")]
        fn numeric_id_stringifies_only_unsigned_number(
            #[case] wire: serde_json::Value,
            #[case] expected: &str,
        ) {
            assert_eq!(
                payload_read::numeric_id(Some(&json!({ "id": wire })), "id"),
                expected
            );
        }

        #[rstest]
        #[case::missing_key(Some(json!({})))]
        #[case::non_object_parent(Some(json!(7)))]
        #[case::no_parent(None)]
        fn numeric_id_is_empty_without_readable_field(#[case] parent: Option<serde_json::Value>) {
            assert_eq!(payload_read::numeric_id(parent.as_ref(), "id"), "");
        }

        #[rstest]
        #[case::full(Some(json!({ "id": 9, "username": "slug", "display_name": "Shown" })))]
        #[case::null_id(Some(json!({ "id": null })))]
        #[case::empty_object(Some(json!({})))]
        #[case::non_object(Some(json!(7)))]
        #[case::absent(None)]
        fn identity_always_offers_login_slot(#[case] entity: Option<serde_json::Value>) {
            assert!(payload_read::identity(entity.as_ref()).login.is_some());
        }
    }

    mod declared_variables {
        use super::*;

        fn hostile_object() -> serde_json::Value {
            json!({
                "sender": 1,
                "content": [],
                "message_id": {},
                "reply_to_message_id": [],
                "deleted_by": "d",
                "banned_user": true,
                "moderator": 0,
                "duration_seconds": [],
                "reason": 1,
                "subscriber": [],
                "months": "3",
                "tier": 1,
                "gifter": "x",
                "giftees": {},
                "count": {},
                "host": 1.5,
                "viewer_count": null,
                "is_live": "yes",
                "stream_title": true,
                "category": "c",
                "reward": 7,
                "redeemer": [],
                "user_input": 9
            })
        }

        #[rstest]
        #[case::null(json!(null))]
        #[case::array(json!([]))]
        #[case::bare_string(json!("bare string where an object belongs"))]
        #[case::mistyped_fields(hostile_object())]
        fn match_set_variables_for_hostile_payload(#[case] payload: serde_json::Value) {
            for descriptor in kick_registry().all() {
                let mut declared = declared_names(descriptor);
                declared.sort();
                let event = Event::new(EventSource::Kick, descriptor.id(), payload.clone());
                let set: Vec<String> = descriptor
                    .build_arg_stack(&event)
                    .snapshot()
                    .into_keys()
                    .collect();
                assert_eq!(set, declared, "{}", descriptor.id());
            }
        }
    }

    mod legacy_variables {
        use super::*;

        fn legacy_twins(
            descriptor: &dyn TriggerKindDescriptor,
        ) -> Vec<(forge_registry::TriggerVariable, CanonicalVariable)> {
            forge_registry::declared_variables(descriptor)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|variable| {
                    let canonical = variable.standing.superseded_by()?;
                    Some((variable, canonical))
                })
                .collect()
        }

        #[test]
        fn share_kind_with_hint_of_canonical_twin() {
            for descriptor in kick_registry().all() {
                let declarations =
                    forge_registry::declared_variables(descriptor).unwrap_or_default();
                for (legacy, canonical) in legacy_twins(descriptor) {
                    let twin = declarations.iter().find(|variable| {
                        variable.standing == forge_registry::VariableStanding::Canonical(canonical)
                    });
                    assert_eq!(
                        twin.map(|twin| (twin.declared.kind, twin.declared.synthesis.clone())),
                        Some((legacy.declared.kind, legacy.declared.synthesis.clone())),
                        "'{}' legacy '{}' defers to '{}'",
                        descriptor.id(),
                        legacy.declared.name,
                        canonical.name()
                    );
                }
            }
        }

        fn twin_its_name_describes(legacy: &str) -> Option<CanonicalVariable> {
            let role = [
                ("moderator", ActorRole::Moderator),
                ("gifter", ActorRole::Gifter),
                ("recipient", ActorRole::Recipient),
            ]
            .into_iter()
            .find(|(word, _)| legacy.contains(word))
            .map_or(ActorRole::Principal, |(_, role)| role);
            let actor = |slot| Some(CanonicalVariable::actor(role, slot));
            let ends = |suffixes: &[&str]| suffixes.iter().any(|suffix| legacy.ends_with(suffix));
            if ends(&["tier", "level_name"]) {
                Some(CanonicalVariable::SubTier)
            } else if ends(&["display_name"]) {
                actor(ActorSlot::Name)
            } else if ends(&["login", "username"]) {
                actor(ActorSlot::Login)
            } else if ends(&["message_id"]) {
                Some(CanonicalVariable::MessageId)
            } else if ends(&["id"]) {
                actor(ActorSlot::Id)
            } else if ends(&["bits"]) {
                Some(CanonicalVariable::Count(CanonicalCount::BitsAmount))
            } else if ends(&["viewer_count"]) {
                Some(CanonicalVariable::Count(CanonicalCount::ViewerCount))
            } else if ends(&["count"]) {
                Some(CanonicalVariable::Count(CanonicalCount::GiftCount))
            } else if ends(&["month", "months"]) {
                Some(CanonicalVariable::Count(
                    CanonicalCount::SubCumulativeMonths,
                ))
            } else if ends(&["content", "input", "text", "message"]) {
                Some(CanonicalVariable::MessageText)
            } else {
                None
            }
        }

        #[test]
        fn defer_to_canonical_named_by_suffix() {
            for descriptor in kick_registry().all() {
                for (legacy, canonical) in legacy_twins(descriptor) {
                    assert_eq!(
                        twin_its_name_describes(&legacy.declared.name),
                        Some(canonical),
                        "'{}' legacy '{}'",
                        descriptor.id(),
                        legacy.declared.name
                    );
                }
            }
        }
    }

    mod livestream_triggers {
        use super::*;

        #[rstest]
        #[case::status("kick.livestream.status.updated")]
        #[case::metadata("kick.livestream.metadata.updated")]
        fn declare_no_actor_variable(#[case] id: &str) {
            let declared = declared_names(kick_registry().get(id).unwrap());
            let actor_names: Vec<&str> = ActorRole::ALL
                .into_iter()
                .flat_map(|role| {
                    ActorSlot::ALL
                        .into_iter()
                        .map(move |slot| CanonicalVariable::actor(role, slot).name())
                })
                .filter(|name| declared.iter().any(|declared| declared == name))
                .collect();
            assert_eq!(actor_names, Vec::<&str>::new());
        }

        #[rstest]
        #[case::status("kick.livestream.status.updated")]
        #[case::metadata("kick.livestream.metadata.updated")]
        fn set_no_actor_variable(#[case] id: &str) {
            let stack = kick_registry()
                .get(id)
                .unwrap()
                .build_arg_stack(&Event::new(EventSource::Kick, id, json!({})));
            let actor_names: Vec<&str> = ActorRole::ALL
                .into_iter()
                .flat_map(|role| {
                    ActorSlot::ALL
                        .into_iter()
                        .map(move |slot| CanonicalVariable::actor(role, slot).name())
                })
                .filter(|name| stack.get(name).is_some())
                .collect();
            assert_eq!(actor_names, Vec::<&str>::new());
        }
    }

    mod chat_event_kind {
        use super::*;

        use crate::vocabulary::trigger_ids;
        use forge_registry::ChatEventKind;

        #[test]
        fn is_set_only_on_stream_event_triggers() {
            let expected = std::collections::HashMap::from([
                (trigger_ids::CHANNEL_SUBSCRIBED, ChatEventKind::Subscription),
                (
                    trigger_ids::CHANNEL_SUBSCRIPTION_GIFTS,
                    ChatEventKind::GiftSubscription,
                ),
                (trigger_ids::CHANNEL_HOSTED, ChatEventKind::Raid),
            ]);
            let registry = kick_registry();

            for id in expected.keys() {
                assert!(registry.get(id).is_some(), "missing kind id: {id}");
            }
            for descriptor in registry.all() {
                assert_eq!(
                    descriptor.chat_event(),
                    expected.get(descriptor.id()).copied(),
                    "{}",
                    descriptor.id()
                );
            }
        }
    }

    mod event_role {
        use super::*;

        use crate::vocabulary::trigger_ids;
        use forge_registry::EventRole;

        #[test]
        fn is_declared_only_by_chat_line_or_ban_triggers() {
            let expected = std::collections::HashMap::from([
                (trigger_ids::CHAT_MESSAGE_SENT, EventRole::ChatMessage),
                (trigger_ids::CHAT_COMMAND, EventRole::ChatMessage),
                (trigger_ids::MODERATION_BANNED, EventRole::RestrictionChange),
            ]);
            let registry = kick_registry();

            for id in expected.keys() {
                assert!(registry.get(id).is_some(), "missing kind id: {id}");
            }
            for descriptor in registry.all() {
                assert_eq!(
                    descriptor.event_role(),
                    expected.get(descriptor.id()).copied(),
                    "{}",
                    descriptor.id()
                );
            }
        }
    }
}
