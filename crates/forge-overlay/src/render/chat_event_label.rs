use forge_registry::ChatEventKind;
use forge_types::{MessageCode, NamesLanguage};

use crate::messages::{self, OVERLAY_MESSAGES};

pub(crate) fn chat_event_label(event: ChatEventKind, language: NamesLanguage) -> Option<String> {
    OVERLAY_MESSAGES.plain_text(&chat_event_code(event), language)
}

fn chat_event_code(event: ChatEventKind) -> MessageCode {
    match event {
        ChatEventKind::Follow => messages::CHAT_EVENT_FOLLOW,
        ChatEventKind::Subscription => messages::CHAT_EVENT_SUBSCRIPTION,
        ChatEventKind::Resubscription => messages::CHAT_EVENT_RESUBSCRIPTION,
        ChatEventKind::GiftSubscription => messages::CHAT_EVENT_GIFT_SUBSCRIPTION,
        ChatEventKind::Cheer => messages::CHAT_EVENT_CHEER,
        ChatEventKind::Raid => messages::CHAT_EVENT_RAID,
        ChatEventKind::Donation => messages::CHAT_EVENT_DONATION,
        ChatEventKind::SuperChat => messages::CHAT_EVENT_SUPER_CHAT,
        ChatEventKind::SuperSticker => messages::CHAT_EVENT_SUPER_STICKER,
        ChatEventKind::Membership => messages::CHAT_EVENT_MEMBERSHIP,
        ChatEventKind::MembershipGift => messages::CHAT_EVENT_MEMBERSHIP_GIFT,
    }
}
