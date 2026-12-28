use forge_registry::{RegistryError, TriggerRegistry};

use channel_member::SupportNewMemberDescriptor;
use channel_member_milestone::SupportMemberMilestoneDescriptor;
use channel_user_banned::ChannelUserBannedDescriptor;
use chat_command::ChatCommandDescriptor;
use chat_message::ChatMessageDescriptor;
use chat_super_chat::SupportSuperChatDescriptor;
use chat_super_sticker::SupportSuperStickerDescriptor;
use member_gift::ChannelMemberGiftDescriptor;
use member_gift_received::ChannelMemberGiftReceivedDescriptor;
use message_deleted::ChatMessageDeletedDescriptor;
use stream_offline::ChannelBroadcastEndedDescriptor;
use stream_online::ChannelBroadcastStartedDescriptor;
use title_changed::ChannelBroadcastTitleChangedDescriptor;

pub(crate) mod channel_member;
pub(crate) mod channel_member_milestone;
pub(crate) mod channel_user_banned;
pub(crate) mod chat_command;
pub(crate) mod chat_message;
pub(crate) mod chat_super_chat;
pub(crate) mod chat_super_sticker;
pub(crate) mod member_gift;
pub(crate) mod member_gift_received;
pub(crate) mod message_deleted;
mod payload_read;
pub(crate) mod stream_offline;
pub(crate) mod stream_online;
pub(crate) mod title_changed;

pub fn register_youtube_triggers(registry: &mut TriggerRegistry) -> Result<(), RegistryError> {
    let mut registry = registry.owned_by(crate::YOUTUBE_INTEGRATION.id);
    registry.register(Box::new(ChatMessageDescriptor))?;
    registry.register(Box::new(ChatCommandDescriptor))?;
    registry.register(Box::new(SupportSuperChatDescriptor))?;
    registry.register(Box::new(SupportSuperStickerDescriptor))?;
    registry.register(Box::new(SupportNewMemberDescriptor))?;
    registry.register(Box::new(SupportMemberMilestoneDescriptor))?;
    registry.register(Box::new(ChannelUserBannedDescriptor))?;
    registry.register(Box::new(ChatMessageDeletedDescriptor))?;
    registry.register(Box::new(ChannelMemberGiftDescriptor))?;
    registry.register(Box::new(ChannelMemberGiftReceivedDescriptor))?;
    registry.register(Box::new(ChannelBroadcastStartedDescriptor))?;
    registry.register(Box::new(ChannelBroadcastEndedDescriptor))?;
    registry.register(Box::new(ChannelBroadcastTitleChangedDescriptor))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource};
    use forge_registry::{
        ActorRole, ActorSlot, CanonicalVariable, TriggerKindDescriptor, TriggerRegistry,
    };

    use crate::register_youtube_triggers;

    fn youtube_registry() -> TriggerRegistry {
        let mut registry = TriggerRegistry::new();
        register_youtube_triggers(&mut registry).unwrap();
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

    fn empty_event(descriptor: &dyn TriggerKindDescriptor) -> Event {
        Event::new(EventSource::YouTube, descriptor.id(), serde_json::json!({}))
    }

    mod registry {
        use super::*;

        #[test]
        fn registers_every_stored_kind_id() {
            let mut ids: Vec<String> = youtube_registry()
                .all()
                .map(|descriptor| descriptor.id().to_string())
                .collect();
            ids.sort();

            assert_eq!(
                ids,
                [
                    "youtube.channel.member",
                    "youtube.channel.member_gift",
                    "youtube.channel.member_gift_received",
                    "youtube.channel.member_milestone",
                    "youtube.channel.user_banned",
                    "youtube.chat.command",
                    "youtube.chat.message",
                    "youtube.chat.message_deleted",
                    "youtube.chat.super_chat",
                    "youtube.chat.super_sticker",
                    "youtube.stream.offline",
                    "youtube.stream.online",
                    "youtube.stream.title_changed",
                ]
            );
        }
    }

    mod actor_variables {
        use super::*;

        #[test]
        fn omit_login_slot_on_every_trigger() {
            for descriptor in youtube_registry().all() {
                let declared = declared_names(descriptor);
                let stack = descriptor.build_arg_stack(&empty_event(descriptor));
                for role in ActorRole::ALL {
                    let login = CanonicalVariable::actor(role, ActorSlot::Login).name();
                    assert!(
                        !declared.contains(&login.to_owned()),
                        "'{}' declares '{login}'",
                        descriptor.id()
                    );
                    assert_eq!(
                        stack.get(login),
                        None,
                        "'{}' sets '{login}'",
                        descriptor.id()
                    );
                }
            }
        }
    }

    mod broadcast_triggers {
        use super::*;

        #[test]
        fn declare_no_actor_variables() {
            let registry = youtube_registry();
            for id in [
                "youtube.stream.online",
                "youtube.stream.offline",
                "youtube.stream.title_changed",
            ] {
                let descriptor = registry.get(id).unwrap();
                let declared = declared_names(descriptor);
                let stack = descriptor.build_arg_stack(&empty_event(descriptor));
                for role in ActorRole::ALL {
                    for slot in ActorSlot::ALL {
                        let name = CanonicalVariable::actor(role, slot).name();
                        assert!(
                            !declared.contains(&name.to_owned()),
                            "'{id}' declares '{name}'"
                        );
                        assert_eq!(stack.get(name), None, "'{id}' sets '{name}'");
                    }
                }
            }
        }
    }

    mod chat_event_kind {
        use super::*;

        #[test]
        fn is_set_only_on_stream_event_triggers() {
            use crate::vocabulary::trigger_ids;
            use forge_registry::ChatEventKind;

            let expected = std::collections::HashMap::from([
                (trigger_ids::CHAT_SUPER_CHAT, ChatEventKind::SuperChat),
                (trigger_ids::CHAT_SUPER_STICKER, ChatEventKind::SuperSticker),
                (trigger_ids::CHANNEL_MEMBER, ChatEventKind::Membership),
                (
                    trigger_ids::CHANNEL_MEMBER_MILESTONE,
                    ChatEventKind::Membership,
                ),
                (
                    trigger_ids::CHANNEL_MEMBER_GIFT,
                    ChatEventKind::MembershipGift,
                ),
                (
                    trigger_ids::CHANNEL_MEMBER_GIFT_RECEIVED,
                    ChatEventKind::MembershipGift,
                ),
            ]);
            let registry = youtube_registry();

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

        #[test]
        fn is_declared_only_by_chat_message_command_and_ban_triggers() {
            use crate::vocabulary::trigger_ids;
            use forge_registry::EventRole;

            let expected = std::collections::HashMap::from([
                (trigger_ids::CHAT_MESSAGE, EventRole::ChatMessage),
                (trigger_ids::CHAT_COMMAND, EventRole::ChatMessage),
                (
                    trigger_ids::CHANNEL_USER_BANNED,
                    EventRole::RestrictionChange,
                ),
            ]);
            let registry = youtube_registry();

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
