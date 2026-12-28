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
    use forge_registry::TriggerKindDescriptor;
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

    #[test]
    fn filters_twitch_events_on_own_kind() {
        let expected: &[(&dyn TriggerKindDescriptor, &str)] = &[
            (&ad_break_started::SPEC, "twitch.channel.ad_break.begin"),
            (
                &automatic_reward_redeemed::SPEC,
                "twitch.channel.channel_points_automatic_reward_redemption.add",
            ),
            (&automod_message_held::SPEC, "twitch.automod.message.hold"),
            (
                &automod_message_updated::SPEC,
                "twitch.automod.message.update",
            ),
            (
                &automod_settings_updated::SPEC,
                "twitch.automod.settings.update",
            ),
            (&automod_terms_updated::SPEC, "twitch.automod.terms.update"),
            (&channel_ban::SPEC, "twitch.channel.ban"),
            (&channel_follow::SPEC, "twitch.channel.follow"),
            (
                &channel_points_redemption::SPEC,
                "twitch.channel.channel_points_custom_reward_redemption.add",
            ),
            (&channel_timeout::SPEC, "twitch.channel.ban"),
            (&channel_unban::SPEC, "twitch.channel.unban"),
            (&channel_updated::SPEC, "twitch.channel.update"),
            (
                &charity_progress::SPEC,
                "twitch.channel.charity_campaign.progress",
            ),
            (
                &charity_stopped::SPEC,
                "twitch.channel.charity_campaign.stop",
            ),
            (&chat_cleared::SPEC, "twitch.channel.chat.clear"),
            (
                &chat_settings_updated::SPEC,
                "twitch.channel.chat_settings.update",
            ),
            (&goal_ended::SPEC, "twitch.channel.goal.end"),
            (&goal_started::SPEC, "twitch.channel.goal.begin"),
            (
                &guest_star_guest_updated::SPEC,
                "twitch.channel.guest_star_guest.update",
            ),
            (
                &guest_star_session_began::SPEC,
                "twitch.channel.guest_star_session.begin",
            ),
            (
                &guest_star_session_ended::SPEC,
                "twitch.channel.guest_star_session.end",
            ),
            (
                &guest_star_settings_updated::SPEC,
                "twitch.channel.guest_star_settings.update",
            ),
            (&hype_train_ended::SPEC, "twitch.channel.hype_train.end"),
            (
                &hype_train_progress::SPEC,
                "twitch.channel.hype_train.progress",
            ),
            (&hype_train_started::SPEC, "twitch.channel.hype_train.begin"),
            (&moderator_added::SPEC, "twitch.channel.moderator.add"),
            (&moderator_removed::SPEC, "twitch.channel.moderator.remove"),
            (&poll_ended::SPEC, "twitch.channel.poll.end"),
            (&poll_progress::SPEC, "twitch.channel.poll.progress"),
            (&poll_started::SPEC, "twitch.channel.poll.begin"),
            (&prediction_ended::SPEC, "twitch.channel.prediction.end"),
            (&prediction_locked::SPEC, "twitch.channel.prediction.lock"),
            (
                &prediction_progress::SPEC,
                "twitch.channel.prediction.progress",
            ),
            (&prediction_started::SPEC, "twitch.channel.prediction.begin"),
            (&raid_sent::SPEC, "twitch.channel.raid"),
            (
                &redemption_updated::SPEC,
                "twitch.channel.channel_points_custom_reward_redemption.update",
            ),
            (
                &reward_added::SPEC,
                "twitch.channel.channel_points_custom_reward.add",
            ),
            (
                &reward_removed::SPEC,
                "twitch.channel.channel_points_custom_reward.remove",
            ),
            (
                &reward_updated::SPEC,
                "twitch.channel.channel_points_custom_reward.update",
            ),
            (&shield_mode_ended::SPEC, "twitch.channel.shield_mode.end"),
            (
                &shield_mode_started::SPEC,
                "twitch.channel.shield_mode.begin",
            ),
            (&shoutout_received::SPEC, "twitch.channel.shoutout.receive"),
            (&shoutout_sent::SPEC, "twitch.channel.shoutout.create"),
            (&stream_offline::SPEC, "twitch.stream.offline"),
            (&stream_online::SPEC, "twitch.stream.online"),
            (
                &suspicious_user_message::SPEC,
                "twitch.channel.suspicious_user.message",
            ),
            (
                &unban_request_created::SPEC,
                "twitch.channel.unban_request.create",
            ),
            (
                &unban_request_resolved::SPEC,
                "twitch.channel.unban_request.resolve",
            ),
            (&user_update::SPEC, "twitch.user.update"),
            (&vip_added::SPEC, "twitch.channel.vip.add"),
            (&vip_removed::SPEC, "twitch.channel.vip.remove"),
            (
                &warning_acknowledged::SPEC,
                "twitch.channel.warning.acknowledge",
            ),
            (&warning_sent::SPEC, "twitch.channel.warning.send"),
        ];
        let mismatched: Vec<_> = expected
            .iter()
            .filter(|(descriptor, kind)| {
                let filter = descriptor.event_filter();
                (filter.source, filter.kind_prefix.as_deref())
                    != (Some(EventSource::Twitch), Some(*kind))
            })
            .map(|(descriptor, _)| descriptor.id())
            .collect();
        assert_eq!(mismatched, Vec::<&str>::new());
    }

    #[test]
    fn registers_every_kind_id() {
        let expected = std::collections::BTreeSet::from([
            "twitch.automod.message_held",
            "twitch.automod.message_updated",
            "twitch.automod.settings_updated",
            "twitch.automod.terms_updated",
            "twitch.channel.ban",
            "twitch.channel.chat_settings_updated",
            "twitch.channel.follow",
            "twitch.channel.moderator_added",
            "twitch.channel.moderator_removed",
            "twitch.channel.raid_received",
            "twitch.channel.raid_sent",
            "twitch.channel.shield_mode_ended",
            "twitch.channel.shield_mode_started",
            "twitch.channel.shoutout_received",
            "twitch.channel.shoutout_sent",
            "twitch.channel.suspicious_user_message",
            "twitch.channel.timeout",
            "twitch.channel.unban",
            "twitch.channel.unban_request_created",
            "twitch.channel.unban_request_resolved",
            "twitch.channel.update",
            "twitch.channel.vip_added",
            "twitch.channel.vip_removed",
            "twitch.channel.warning_acknowledged",
            "twitch.channel.warning_sent",
            "twitch.channel_points.automatic_reward_redeemed",
            "twitch.channel_points.redemption",
            "twitch.channel_points.redemption_updated",
            "twitch.channel_points.reward_added",
            "twitch.channel_points.reward_removed",
            "twitch.channel_points.reward_updated",
            "twitch.chat.cheer_message",
            "twitch.chat.cleared",
            "twitch.chat.command",
            "twitch.chat.message",
            "twitch.chat.message_deleted",
            "twitch.chat.whisper",
            "twitch.goal.ended",
            "twitch.goal.progress",
            "twitch.goal.started",
            "twitch.guest_star.guest_updated",
            "twitch.guest_star.session_began",
            "twitch.guest_star.session_ended",
            "twitch.guest_star.settings_updated",
            "twitch.poll.ended",
            "twitch.poll.progress",
            "twitch.poll.started",
            "twitch.prediction.ended",
            "twitch.prediction.locked",
            "twitch.prediction.progress",
            "twitch.prediction.started",
            "twitch.shared_chat.message_received",
            "twitch.shared_chat.session_began",
            "twitch.shared_chat.session_ended",
            "twitch.shared_chat.session_updated",
            "twitch.stream.ad_break_started",
            "twitch.stream.offline",
            "twitch.stream.online",
            "twitch.support.charity_donation",
            "twitch.support.charity_progress",
            "twitch.support.charity_started",
            "twitch.support.charity_stopped",
            "twitch.support.cheer",
            "twitch.support.gift_sub",
            "twitch.support.hype_train_ended",
            "twitch.support.hype_train_progress",
            "twitch.support.hype_train_started",
            "twitch.support.resubscriber",
            "twitch.support.subscriber",
            "twitch.user.update",
        ]);
        let registry = twitch_registry();

        let registered: std::collections::BTreeSet<_> =
            registry.all().map(|descriptor| descriptor.id()).collect();
        assert_eq!(registered, expected);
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
