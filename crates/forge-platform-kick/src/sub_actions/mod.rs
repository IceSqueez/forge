mod accept_redemption;
mod ban_reason;
mod ban_user;
mod create_reward;
mod delete_message;
mod delete_reward;
mod field_kinds;
mod fields;
mod lookup_category;
mod lookup_stream_stats;
mod lookup_user;
mod reject_redemption;
mod send_message;
mod step_failure;
mod timeout_user;
mod unban_user;
mod update_info;
mod update_reward;

use std::sync::Arc;

use forge_platform_core::PlatformError;
use forge_registry::{RegistryError, SubActionRegistry};
use futures::future::BoxFuture;

pub(crate) use accept_redemption::AcceptRedemptionRunner;
pub(crate) use ban_user::BanUserRunner;
pub(crate) use create_reward::CreateRewardRunner;
pub(crate) use delete_message::DeleteMessageRunner;
pub(crate) use delete_reward::DeleteRewardRunner;
pub(crate) use lookup_category::LookupCategoryRunner;
pub(crate) use lookup_stream_stats::LookupStreamStatsRunner;
pub(crate) use lookup_user::LookupUserRunner;
pub(crate) use reject_redemption::RejectRedemptionRunner;
pub(crate) use send_message::SendMessageRunner;
pub(crate) use timeout_user::TimeoutUserRunner;
pub(crate) use unban_user::UnbanUserRunner;
pub(crate) use update_info::UpdateInfoRunner;
pub(crate) use update_reward::UpdateRewardRunner;

use crate::api::categories::KickCategories;
use crate::api::channel::KickChannel;
use crate::api::chat_messages::KickSendChat;
use crate::api::moderation::KickModeration;
use crate::api::rewards::KickRewards;

pub struct KickSubActionDeps {
    pub client: Arc<KickSendChat>,
    pub token_source:
        Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>,
    pub broadcaster_id_source:
        Arc<dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync>,
    pub moderation: Arc<KickModeration>,
    pub channel: Arc<KickChannel>,
    pub rewards: Arc<KickRewards>,
    pub categories: Arc<KickCategories>,
}

pub fn register_kick_sub_actions(
    reg: &mut SubActionRegistry,
    deps: KickSubActionDeps,
) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::KICK_INTEGRATION.id);
    let KickSubActionDeps {
        client,
        token_source,
        broadcaster_id_source,
        moderation,
        channel,
        rewards,
        categories,
    } = deps;
    reg.register(Box::new(SendMessageRunner::new(
        Arc::clone(&client),
        Arc::clone(&token_source),
        Arc::clone(&broadcaster_id_source),
    )))?;
    reg.register(Box::new(DeleteMessageRunner::new(
        Arc::clone(&client),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(BanUserRunner::new(
        Arc::clone(&moderation),
        Arc::clone(&token_source),
        Arc::clone(&broadcaster_id_source),
    )))?;
    reg.register(Box::new(TimeoutUserRunner::new(
        Arc::clone(&moderation),
        Arc::clone(&token_source),
        Arc::clone(&broadcaster_id_source),
    )))?;
    reg.register(Box::new(UnbanUserRunner::new(
        Arc::clone(&moderation),
        Arc::clone(&token_source),
        broadcaster_id_source,
    )))?;
    reg.register(Box::new(UpdateInfoRunner::new(
        Arc::clone(&channel),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(CreateRewardRunner::new(
        Arc::clone(&rewards),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(UpdateRewardRunner::new(
        Arc::clone(&rewards),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(DeleteRewardRunner::new(
        Arc::clone(&rewards),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(AcceptRedemptionRunner::new(
        Arc::clone(&rewards),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(RejectRedemptionRunner::new(
        rewards,
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(LookupUserRunner::new(
        Arc::clone(&channel),
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(LookupStreamStatsRunner::new(
        channel,
        Arc::clone(&token_source),
    )))?;
    reg.register(Box::new(LookupCategoryRunner::new(
        categories,
        token_source,
    )))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_registry::{ConfigProblem, ConfigReason, ValueBounds};
    use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, Variant};
    use rstest::rstest;

    use super::*;
    use crate::test_support::unreachable_api;

    fn offline_registry() -> SubActionRegistry {
        let mut registry = SubActionRegistry::new();
        register_kick_sub_actions(
            &mut registry,
            KickSubActionDeps {
                client: Arc::new(KickSendChat::new(unreachable_api())),
                token_source: crate::test_support::token_source(),
                broadcaster_id_source: Arc::new(|| Box::pin(async { Ok(1) })),
                moderation: Arc::new(KickModeration::new(
                    unreachable_api(),
                    crate::test_support::MemoryBanLedger::shared(),
                )),
                channel: Arc::new(KickChannel::new(unreachable_api())),
                rewards: Arc::new(KickRewards::new(unreachable_api())),
                categories: Arc::new(KickCategories::new(unreachable_api())),
            },
        )
        .unwrap();
        registry
    }

    const STORED_DEFAULT_CONFIGS: [(&str, &str); 14] = [
        (
            "kick.channel.update_info",
            r#"{"category_id":{"type":"string","value":""},"tags":{"type":"string","value":""},"title":{"type":"string","value":""}}"#,
        ),
        (
            "kick.chat.delete_message",
            r#"{"message_id":{"type":"string","value":"%message_id%"}}"#,
        ),
        (
            "kick.chat.send_message",
            r#"{"as_bot":{"type":"bool","value":false},"message":{"type":"string","value":""}}"#,
        ),
        (
            "kick.lookup.category",
            r#"{"query":{"type":"string","value":""}}"#,
        ),
        ("kick.lookup.stream_stats", r#"{}"#),
        (
            "kick.lookup.user",
            r#"{"slug":{"type":"string","value":""}}"#,
        ),
        (
            "kick.moderation.ban",
            r#"{"reason":{"type":"string","value":""},"user_id":{"type":"string","value":""}}"#,
        ),
        (
            "kick.moderation.timeout",
            r#"{"duration_minutes":{"type":"int","value":10},"reason":{"type":"string","value":""},"user_id":{"type":"string","value":""}}"#,
        ),
        (
            "kick.moderation.unban",
            r#"{"user_id":{"type":"string","value":""}}"#,
        ),
        (
            "kick.reward.create",
            r#"{"cost":{"type":"string","value":""},"description":{"type":"string","value":""},"title":{"type":"string","value":""}}"#,
        ),
        (
            "kick.reward.delete",
            r#"{"reward_id":{"type":"string","value":""}}"#,
        ),
        (
            "kick.reward.redemption_accept",
            r#"{"redemption_ids":{"type":"string","value":"%redemption_id%"}}"#,
        ),
        (
            "kick.reward.redemption_reject",
            r#"{"redemption_ids":{"type":"string","value":"%redemption_id%"}}"#,
        ),
        (
            "kick.reward.update",
            r#"{"cost":{"type":"string","value":""},"description":{"type":"string","value":""},"reward_id":{"type":"string","value":""},"title":{"type":"string","value":""}}"#,
        ),
    ];

    fn config_of(entries: &[(&str, &str)]) -> SubActionConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
            .collect()
    }

    fn edit_time_problem(id: &str, entries: &[(&str, &str)]) -> Option<ConfigProblem> {
        offline_registry()
            .get(id)
            .unwrap()
            .validate_config(&config_of(entries))
            .err()
            .map(RegistryError::into_config_problem)
    }

    mod registry {
        use super::*;

        #[test]
        fn registers_exactly_runners_with_pinned_default_config() {
            let registry = offline_registry();
            let registered: BTreeMap<&str, serde_json::Value> = registry
                .all()
                .map(|runner| {
                    (
                        runner.id(),
                        serde_json::to_value(runner.default_config()).unwrap(),
                    )
                })
                .collect();
            let pinned: BTreeMap<&str, serde_json::Value> = STORED_DEFAULT_CONFIGS
                .iter()
                .map(|(id, stored)| (*id, serde_json::from_str(stored).unwrap()))
                .collect();

            assert_eq!(registered, pinned);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::ban_word_user_id("kick.moderation.ban", &[("user_id", "alice")], "user_id", ConfigReason::NotANumber)]
        #[case::timeout_fraction_user_id("kick.moderation.timeout", &[("user_id", "12.5")], "user_id", ConfigReason::NotANumber)]
        #[case::unban_negative_user_id("kick.moderation.unban", &[("user_id", "-4")], "user_id", ConfigReason::NotANumber)]
        #[case::create_word_cost("kick.reward.create", &[("title", "Hydrate"), ("cost", "lots")], "cost", ConfigReason::NotANumber)]
        #[case::create_zero_cost(
            "kick.reward.create",
            &[("title", "Hydrate"), ("cost", "0")],
            "cost",
            ConfigReason::OutOfRange(ValueBounds::at_least(1))
        )]
        #[case::update_reward_word_cost("kick.reward.update", &[("reward_id", "rw-1"), ("cost", "cheap")], "cost", ConfigReason::NotANumber)]
        #[case::update_info_word_category(
            "kick.channel.update_info",
            &[("category_id", "just-chatting")],
            "category_id",
            ConfigReason::NotANumber
        )]
        fn rejects_unholdable_literal_on_its_key(
            #[case] id: &str,
            #[case] entries: &[(&str, &str)],
            #[case] key: &str,
            #[case] reason: ConfigReason,
        ) {
            assert_eq!(
                edit_time_problem(id, entries),
                Some(ConfigProblem::field(key, reason))
            );
        }

        type BlankRequired = (
            &'static str,
            &'static [(&'static str, &'static str)],
            &'static str,
        );

        #[test]
        fn rejects_whitespace_required_field_as_required() {
            let blank_required: [BlankRequired; 8] = [
                ("kick.chat.send_message", &[("message", " \t ")], "message"),
                ("kick.moderation.ban", &[("user_id", "  ")], "user_id"),
                (
                    "kick.reward.create",
                    &[("title", "  "), ("cost", "5")],
                    "title",
                ),
                ("kick.reward.delete", &[("reward_id", " ")], "reward_id"),
                (
                    "kick.reward.update",
                    &[("reward_id", " "), ("title", "New")],
                    "reward_id",
                ),
                (
                    "kick.reward.redemption_accept",
                    &[("redemption_ids", " , ")],
                    "redemption_ids",
                ),
                ("kick.lookup.user", &[("slug", "\t")], "slug"),
                ("kick.lookup.category", &[("query", "  ")], "query"),
            ];

            let problems: Vec<(&str, Option<ConfigProblem>)> = blank_required
                .iter()
                .map(|(id, entries, _)| (*id, edit_time_problem(id, entries)))
                .collect();
            let expected: Vec<(&str, Option<ConfigProblem>)> = blank_required
                .iter()
                .map(|(id, _, key)| {
                    (
                        *id,
                        Some(ConfigProblem::field(*key, ConfigReason::Required)),
                    )
                })
                .collect();

            assert_eq!(problems, expected);
        }
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn fails_with_keyed_message_for_non_numeric_user_id() {
            let registry = offline_registry();
            let stack = ArgStack::new();

            let (telemetry, produced) = registry
                .get("kick.moderation.ban")
                .unwrap()
                .execute(
                    &config_of(&[("user_id", "alice")]),
                    &crate::test_support::make_ctx(&stack),
                )
                .await;

            assert_eq!(
                (telemetry.outcome, produced.is_none()),
                (
                    SubActionOutcome::Failed(crate::test_support::step_problem(
                        "kick.moderation.ban",
                        &ConfigProblem::field("user_id", ConfigReason::NotANumber)
                    )),
                    true
                )
            );
        }
    }
}
