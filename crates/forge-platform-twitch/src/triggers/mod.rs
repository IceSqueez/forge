mod ad_break_started;
mod automatic_reward_redeemed;
mod automod_message_held;
mod automod_message_updated;
mod automod_settings_updated;
mod automod_terms_updated;
mod channel_ban;
mod channel_follow;
mod channel_points_redemption;
mod channel_raid_received;
mod channel_timeout;
mod channel_unban;
mod channel_updated;
mod charity_donation;
mod charity_progress;
mod charity_started;
mod charity_stopped;
mod chat_arg_stack;
mod chat_cheer_message;
mod chat_cleared;
mod chat_command;
mod chat_message;
mod chat_message_deleted;
mod chat_settings_updated;
mod families;
mod goal_ended;
mod goal_progress;
mod goal_started;
mod guest_star_guest_updated;
mod guest_star_session_began;
mod guest_star_session_ended;
mod guest_star_settings_updated;
mod hype_train_ended;
mod hype_train_progress;
mod hype_train_started;
mod moderator_added;
mod moderator_removed;
mod payload_read;
mod poll_ended;
mod poll_progress;
mod poll_started;
mod prediction_ended;
mod prediction_locked;
mod prediction_progress;
mod prediction_started;
mod raid_sent;
mod redemption_updated;
mod reward_added;
mod reward_removed;
mod reward_updated;
mod shared_chat_message;
mod shared_chat_session_began;
mod shared_chat_session_ended;
mod shared_chat_session_updated;
mod shield_mode_ended;
mod shield_mode_started;
mod shoutout_received;
mod shoutout_sent;
mod spec;
mod stream_offline;
mod stream_online;
mod support_cheer;
mod support_gift_sub;
mod support_resubscriber;
mod support_subscriber;
mod suspicious_user_message;
#[cfg(test)]
mod test_fixtures;
mod unban_request_created;
mod unban_request_resolved;
mod user_update;
mod vip_added;
mod vip_removed;
mod warning_acknowledged;
mod warning_sent;
mod whisper_received;

use forge_registry::{RegistryError, TriggerRegistry};

const HYPE_TRAIN_LEVEL_MAX: i64 = 20;
const MAX_SYNTHESIZED_COUNT: i64 = 1_000_000;

use spec::TwitchTriggerSpec;

const TRIGGERS: &[TwitchTriggerSpec] = &[
    channel_ban::SPEC,
    channel_timeout::SPEC,
    channel_unban::SPEC,
    chat_command::SPEC,
    chat_message::SPEC,
    chat_cheer_message::SPEC,
    shared_chat_message::SPEC,
    chat_message_deleted::SPEC,
    chat_cleared::SPEC,
    support_subscriber::SPEC,
    support_resubscriber::SPEC,
    support_gift_sub::SPEC,
    support_cheer::SPEC,
    channel_raid_received::SPEC,
    raid_sent::SPEC,
    channel_follow::SPEC,
    channel_points_redemption::SPEC,
    stream_online::SPEC,
    stream_offline::SPEC,
    hype_train_started::SPEC,
    hype_train_progress::SPEC,
    hype_train_ended::SPEC,
    charity_donation::SPEC,
    charity_started::SPEC,
    charity_progress::SPEC,
    charity_stopped::SPEC,
    moderator_added::SPEC,
    moderator_removed::SPEC,
    unban_request_created::SPEC,
    unban_request_resolved::SPEC,
    user_update::SPEC,
    vip_added::SPEC,
    vip_removed::SPEC,
    shield_mode_started::SPEC,
    shield_mode_ended::SPEC,
    shoutout_sent::SPEC,
    shoutout_received::SPEC,
    suspicious_user_message::SPEC,
    warning_acknowledged::SPEC,
    warning_sent::SPEC,
    poll_started::SPEC,
    poll_progress::SPEC,
    poll_ended::SPEC,
    prediction_started::SPEC,
    prediction_progress::SPEC,
    prediction_locked::SPEC,
    prediction_ended::SPEC,
    goal_started::SPEC,
    goal_progress::SPEC,
    goal_ended::SPEC,
    reward_added::SPEC,
    reward_updated::SPEC,
    reward_removed::SPEC,
    redemption_updated::SPEC,
    automod_message_held::SPEC,
    automod_settings_updated::SPEC,
    automod_terms_updated::SPEC,
    automod_message_updated::SPEC,
    chat_settings_updated::SPEC,
    guest_star_session_began::SPEC,
    guest_star_session_ended::SPEC,
    guest_star_settings_updated::SPEC,
    guest_star_guest_updated::SPEC,
    shared_chat_session_began::SPEC,
    shared_chat_session_updated::SPEC,
    shared_chat_session_ended::SPEC,
    channel_updated::SPEC,
    ad_break_started::SPEC,
    automatic_reward_redeemed::SPEC,
    whisper_received::SPEC,
];

pub fn register_twitch_triggers(reg: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::TWITCH_INTEGRATION.id);
    for spec in TRIGGERS {
        reg.register(Box::new(*spec))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use forge_events::EventSource;
    use forge_registry::{
        ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, TriggerKindDescriptor,
    };
    use forge_types::{Variant, VariantKind};
    use rstest::rstest;

    fn twitch_registry() -> TriggerRegistry {
        let mut registry = TriggerRegistry::new();
        register_twitch_triggers(&mut registry).unwrap();
        registry
    }

    #[rstest]
    #[case::started(&hype_train_started::SPEC)]
    #[case::progress(&hype_train_progress::SPEC)]
    #[case::ended(&hype_train_ended::SPEC)]
    fn hype_level_hint_stays_within_level_form_range(
        #[case] descriptor: &dyn TriggerKindDescriptor,
    ) {
        let form_max = match hype_train_progress::SPEC.config_fields().as_slice() {
            [forge_registry::FormField::Integer { max, .. }] => *max,
            other => panic!("expected one integer field, got {} fields", other.len()),
        };
        let schema = descriptor.output_schema().unwrap();
        let level = schema.variables.iter().find(|v| v.name == "hype.level");
        assert_eq!(
            level.and_then(|v| v.synthesis.clone()),
            Some(forge_types::SynthesisHint::BoundedInt {
                min: 1,
                max: form_max
            })
        );
    }

    mod legacy_names {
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
        fn share_kind_with_their_canonical_twin() {
            for descriptor in twitch_registry().all() {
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
        fn defer_to_canonical_their_name_describes() {
            for descriptor in twitch_registry().all() {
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

    #[rstest]
    #[case::ad_break_started(&ad_break_started::SPEC, "twitch.channel.ad_break.begin")]
    #[case::automatic_reward_redeemed(&automatic_reward_redeemed::SPEC, "twitch.channel.channel_points_automatic_reward_redemption.add")]
    #[case::automod_message_held(&automod_message_held::SPEC, "twitch.automod.message.hold")]
    #[case::automod_message_updated(&automod_message_updated::SPEC, "twitch.automod.message.update")]
    #[case::automod_settings_updated(&automod_settings_updated::SPEC, "twitch.automod.settings.update")]
    #[case::automod_terms_updated(&automod_terms_updated::SPEC, "twitch.automod.terms.update")]
    #[case::channel_ban(&channel_ban::SPEC, "twitch.channel.ban")]
    #[case::channel_follow(&channel_follow::SPEC, "twitch.channel.follow")]
    #[case::channel_points_redemption(&channel_points_redemption::SPEC, "twitch.channel.channel_points_custom_reward_redemption.add")]
    #[case::channel_timeout(&channel_timeout::SPEC, "twitch.channel.ban")]
    #[case::channel_unban(&channel_unban::SPEC, "twitch.channel.unban")]
    #[case::channel_updated(&channel_updated::SPEC, "twitch.channel.update")]
    #[case::charity_progress(&charity_progress::SPEC, "twitch.channel.charity_campaign.progress")]
    #[case::charity_stopped(&charity_stopped::SPEC, "twitch.channel.charity_campaign.stop")]
    #[case::chat_cleared(&chat_cleared::SPEC, "twitch.channel.chat.clear")]
    #[case::chat_settings_updated(&chat_settings_updated::SPEC, "twitch.channel.chat_settings.update")]
    #[case::goal_ended(&goal_ended::SPEC, "twitch.channel.goal.end")]
    #[case::goal_started(&goal_started::SPEC, "twitch.channel.goal.begin")]
    #[case::guest_star_guest_updated(&guest_star_guest_updated::SPEC, "twitch.channel.guest_star_guest.update")]
    #[case::guest_star_session_began(&guest_star_session_began::SPEC, "twitch.channel.guest_star_session.begin")]
    #[case::guest_star_session_ended(&guest_star_session_ended::SPEC, "twitch.channel.guest_star_session.end")]
    #[case::guest_star_settings_updated(&guest_star_settings_updated::SPEC, "twitch.channel.guest_star_settings.update")]
    #[case::hype_train_ended(&hype_train_ended::SPEC, "twitch.channel.hype_train.end")]
    #[case::hype_train_progress(&hype_train_progress::SPEC, "twitch.channel.hype_train.progress")]
    #[case::hype_train_started(&hype_train_started::SPEC, "twitch.channel.hype_train.begin")]
    #[case::moderator_added(&moderator_added::SPEC, "twitch.channel.moderator.add")]
    #[case::moderator_removed(&moderator_removed::SPEC, "twitch.channel.moderator.remove")]
    #[case::poll_ended(&poll_ended::SPEC, "twitch.channel.poll.end")]
    #[case::poll_progress(&poll_progress::SPEC, "twitch.channel.poll.progress")]
    #[case::poll_started(&poll_started::SPEC, "twitch.channel.poll.begin")]
    #[case::prediction_ended(&prediction_ended::SPEC, "twitch.channel.prediction.end")]
    #[case::prediction_locked(&prediction_locked::SPEC, "twitch.channel.prediction.lock")]
    #[case::prediction_progress(&prediction_progress::SPEC, "twitch.channel.prediction.progress")]
    #[case::prediction_started(&prediction_started::SPEC, "twitch.channel.prediction.begin")]
    #[case::raid_sent(&raid_sent::SPEC, "twitch.channel.raid")]
    #[case::redemption_updated(&redemption_updated::SPEC, "twitch.channel.channel_points_custom_reward_redemption.update")]
    #[case::reward_added(&reward_added::SPEC, "twitch.channel.channel_points_custom_reward.add")]
    #[case::reward_removed(&reward_removed::SPEC, "twitch.channel.channel_points_custom_reward.remove")]
    #[case::reward_updated(&reward_updated::SPEC, "twitch.channel.channel_points_custom_reward.update")]
    #[case::shield_mode_ended(&shield_mode_ended::SPEC, "twitch.channel.shield_mode.end")]
    #[case::shield_mode_started(&shield_mode_started::SPEC, "twitch.channel.shield_mode.begin")]
    #[case::shoutout_received(&shoutout_received::SPEC, "twitch.channel.shoutout.receive")]
    #[case::shoutout_sent(&shoutout_sent::SPEC, "twitch.channel.shoutout.create")]
    #[case::stream_offline(&stream_offline::SPEC, "twitch.stream.offline")]
    #[case::stream_online(&stream_online::SPEC, "twitch.stream.online")]
    #[case::suspicious_user_message(&suspicious_user_message::SPEC, "twitch.channel.suspicious_user.message")]
    #[case::unban_request_created(&unban_request_created::SPEC, "twitch.channel.unban_request.create")]
    #[case::unban_request_resolved(&unban_request_resolved::SPEC, "twitch.channel.unban_request.resolve")]
    #[case::user_update(&user_update::SPEC, "twitch.user.update")]
    #[case::vip_added(&vip_added::SPEC, "twitch.channel.vip.add")]
    #[case::vip_removed(&vip_removed::SPEC, "twitch.channel.vip.remove")]
    #[case::warning_acknowledged(&warning_acknowledged::SPEC, "twitch.channel.warning.acknowledge")]
    #[case::warning_sent(&warning_sent::SPEC, "twitch.channel.warning.send")]
    fn filters_twitch_events_on_own_kind(
        #[case] descriptor: &dyn TriggerKindDescriptor,
        #[case] kind: &str,
    ) {
        let filter = descriptor.event_filter();
        assert_eq!(
            (filter.source, filter.kind_prefix.as_deref()),
            (Some(EventSource::Twitch), Some(kind))
        );
    }

    #[rstest]
    #[case::channel_ban("twitch.channel.ban")]
    #[case::channel_timeout("twitch.channel.timeout")]
    #[case::channel_unban("twitch.channel.unban")]
    #[case::chat_command("twitch.chat.command")]
    #[case::chat_message("twitch.chat.message")]
    #[case::chat_cheer_message("twitch.chat.cheer_message")]
    #[case::chat_message_deleted("twitch.chat.message_deleted")]
    #[case::chat_cleared("twitch.chat.cleared")]
    #[case::shared_chat_message_received("twitch.shared_chat.message_received")]
    #[case::support_subscriber("twitch.support.subscriber")]
    #[case::support_resubscriber("twitch.support.resubscriber")]
    #[case::support_gift_sub("twitch.support.gift_sub")]
    #[case::support_cheer("twitch.support.cheer")]
    #[case::channel_raid_received("twitch.channel.raid_received")]
    #[case::channel_raid_sent("twitch.channel.raid_sent")]
    #[case::channel_follow("twitch.channel.follow")]
    #[case::channel_points_redemption("twitch.channel_points.redemption")]
    #[case::stream_online("twitch.stream.online")]
    #[case::stream_offline("twitch.stream.offline")]
    #[case::support_hype_train_started("twitch.support.hype_train_started")]
    #[case::support_hype_train_progress("twitch.support.hype_train_progress")]
    #[case::support_hype_train_ended("twitch.support.hype_train_ended")]
    #[case::support_charity_donation("twitch.support.charity_donation")]
    #[case::support_charity_started("twitch.support.charity_started")]
    #[case::support_charity_progress("twitch.support.charity_progress")]
    #[case::support_charity_stopped("twitch.support.charity_stopped")]
    #[case::channel_moderator_added("twitch.channel.moderator_added")]
    #[case::channel_moderator_removed("twitch.channel.moderator_removed")]
    #[case::channel_unban_request_created("twitch.channel.unban_request_created")]
    #[case::channel_unban_request_resolved("twitch.channel.unban_request_resolved")]
    #[case::channel_shield_mode_started("twitch.channel.shield_mode_started")]
    #[case::channel_shield_mode_ended("twitch.channel.shield_mode_ended")]
    #[case::channel_shoutout_sent("twitch.channel.shoutout_sent")]
    #[case::channel_shoutout_received("twitch.channel.shoutout_received")]
    #[case::channel_suspicious_user_message("twitch.channel.suspicious_user_message")]
    #[case::channel_warning_acknowledged("twitch.channel.warning_acknowledged")]
    #[case::channel_warning_sent("twitch.channel.warning_sent")]
    #[case::poll_started("twitch.poll.started")]
    #[case::poll_progress("twitch.poll.progress")]
    #[case::poll_ended("twitch.poll.ended")]
    #[case::prediction_started("twitch.prediction.started")]
    #[case::prediction_progress("twitch.prediction.progress")]
    #[case::prediction_locked("twitch.prediction.locked")]
    #[case::prediction_ended("twitch.prediction.ended")]
    #[case::goal_started("twitch.goal.started")]
    #[case::goal_progress("twitch.goal.progress")]
    #[case::goal_ended("twitch.goal.ended")]
    #[case::channel_points_reward_added("twitch.channel_points.reward_added")]
    #[case::channel_points_reward_updated("twitch.channel_points.reward_updated")]
    #[case::channel_points_reward_removed("twitch.channel_points.reward_removed")]
    #[case::channel_points_redemption_updated("twitch.channel_points.redemption_updated")]
    #[case::automod_message_held("twitch.automod.message_held")]
    #[case::automod_settings_updated("twitch.automod.settings_updated")]
    #[case::automod_terms_updated("twitch.automod.terms_updated")]
    #[case::automod_message_updated("twitch.automod.message_updated")]
    #[case::channel_chat_settings_updated("twitch.channel.chat_settings_updated")]
    #[case::guest_star_session_began("twitch.guest_star.session_began")]
    #[case::guest_star_session_ended("twitch.guest_star.session_ended")]
    #[case::guest_star_settings_updated("twitch.guest_star.settings_updated")]
    #[case::guest_star_guest_updated("twitch.guest_star.guest_updated")]
    #[case::shared_chat_session_began("twitch.shared_chat.session_began")]
    #[case::shared_chat_session_updated("twitch.shared_chat.session_updated")]
    #[case::shared_chat_session_ended("twitch.shared_chat.session_ended")]
    #[case::channel_update("twitch.channel.update")]
    #[case::stream_ad_break_started("twitch.stream.ad_break_started")]
    #[case::channel_points_automatic_reward_redeemed(
        "twitch.channel_points.automatic_reward_redeemed"
    )]
    #[case::chat_whisper("twitch.chat.whisper")]
    #[case::user_update("twitch.user.update")]
    fn registers_kind_id(#[case] id: &str) {
        assert!(twitch_registry().get(id).is_some());
    }

    #[test]
    fn marks_runs_with_chat_event_only_on_stream_event_triggers() {
        use crate::vocabulary::trigger_ids;
        use forge_registry::ChatEventKind;

        let expected = std::collections::HashMap::from([
            (trigger_ids::CHANNEL_FOLLOW, ChatEventKind::Follow),
            (trigger_ids::SUPPORT_SUBSCRIBER, ChatEventKind::Subscription),
            (
                trigger_ids::SUPPORT_RESUBSCRIBER,
                ChatEventKind::Resubscription,
            ),
            (
                trigger_ids::SUPPORT_GIFT_SUB,
                ChatEventKind::GiftSubscription,
            ),
            (trigger_ids::SUPPORT_CHEER, ChatEventKind::Cheer),
            (trigger_ids::CHAT_CHEER_MESSAGE, ChatEventKind::Cheer),
            (trigger_ids::CHANNEL_RAID_RECEIVED, ChatEventKind::Raid),
            (
                trigger_ids::SUPPORT_CHARITY_DONATION,
                ChatEventKind::Donation,
            ),
        ]);
        let registry = twitch_registry();

        let marked: std::collections::HashMap<_, _> = registry
            .all()
            .filter_map(|descriptor| Some((descriptor.id(), descriptor.chat_event()?)))
            .collect();
        assert_eq!(marked, expected);
    }

    #[test]
    fn declares_event_role_only_on_chat_line_or_restriction_triggers() {
        use crate::vocabulary::trigger_ids;
        use forge_registry::EventRole;

        let expected = std::collections::HashMap::from([
            (trigger_ids::CHAT_MESSAGE, EventRole::ChatMessage),
            (trigger_ids::CHAT_COMMAND, EventRole::ChatMessage),
            (trigger_ids::CHAT_CHEER_MESSAGE, EventRole::ChatMessage),
            (
                trigger_ids::SHARED_CHAT_MESSAGE_RECEIVED,
                EventRole::ChatMessage,
            ),
            (trigger_ids::CHANNEL_BAN, EventRole::RestrictionChange),
            (trigger_ids::CHANNEL_TIMEOUT, EventRole::RestrictionChange),
            (trigger_ids::CHANNEL_UNBAN, EventRole::RestrictionChange),
        ]);
        let registry = twitch_registry();

        let declared: std::collections::HashMap<_, _> = registry
            .all()
            .filter_map(|descriptor| Some((descriptor.id(), descriptor.event_role()?)))
            .collect();
        assert_eq!(declared, expected);
    }

    mod empty_payload {
        use super::*;

        fn value_on_empty_payload(name: &str, kind: VariantKind) -> Option<Variant> {
            match kind {
                VariantKind::Datetime => None,
                VariantKind::String if name.ends_with("_platform") => {
                    Some(Variant::String("twitch".to_owned()))
                }
                VariantKind::String if name == "user_badge_images" => {
                    Some(Variant::String("[]".to_owned()))
                }
                VariantKind::String => Some(Variant::String(String::new())),
                // Why: a gift event whose wire omits the total still counts as one gift.
                VariantKind::Int if name == "gift_count" => Some(Variant::Int(1)),
                VariantKind::Int => Some(Variant::Int(0)),
                VariantKind::Float => Some(Variant::Float(0.0)),
                VariantKind::Bool => Some(Variant::Bool(false)),
                VariantKind::Array => Some(Variant::Array(Vec::new())),
                VariantKind::Object => Some(Variant::Object(Default::default())),
            }
        }

        fn empty_stack(descriptor: &dyn TriggerKindDescriptor) -> forge_types::ArgStack {
            let kind = descriptor.event_filter().kind_prefix.unwrap_or_default();
            descriptor.build_arg_stack(&forge_events::Event::new(
                EventSource::Twitch,
                kind,
                serde_json::json!({}),
            ))
        }

        #[test]
        fn publishes_blank_value_for_every_declared_variable() {
            for descriptor in twitch_registry().all() {
                let stack = empty_stack(descriptor);
                for variable in forge_registry::declared_variables(descriptor).unwrap_or_default() {
                    let name = variable.declared.name;
                    assert_eq!(
                        stack.get(&name).cloned(),
                        value_on_empty_payload(&name, variable.declared.kind),
                        "{} {name}",
                        descriptor.id()
                    );
                }
            }
        }

        #[test]
        fn publishes_only_declared_variables() {
            for descriptor in twitch_registry().all() {
                let declared: Vec<String> = forge_registry::declared_variables(descriptor)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|variable| variable.declared.name)
                    .collect();
                let undeclared: Vec<String> = empty_stack(descriptor)
                    .snapshot()
                    .into_keys()
                    .filter(|name| !declared.contains(name))
                    .collect();
                assert_eq!(undeclared, Vec::<String>::new(), "{}", descriptor.id());
            }
        }
    }
}
