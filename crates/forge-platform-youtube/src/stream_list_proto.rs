#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatMessageListRequest {
    #[prost(string, optional, tag = "1")]
    pub(crate) live_chat_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "99")]
    pub(crate) page_token: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "100")]
    pub(crate) part: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[derive(Clone, PartialEq, ::prost::Message)]
pub(crate) struct LiveChatMessageListResponse {
    #[prost(string, optional, tag = "200")]
    pub(crate) kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "201")]
    pub(crate) etag: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub(crate) offline_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "1004")]
    pub(crate) page_info: ::core::option::Option<PageInfo>,
    #[prost(string, optional, tag = "100602")]
    pub(crate) next_page_token: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "1007")]
    pub(crate) items: ::prost::alloc::vec::Vec<LiveChatMessage>,
}
#[derive(Clone, PartialEq, ::prost::Message)]
pub(crate) struct LiveChatMessage {
    #[prost(string, optional, tag = "200")]
    pub(crate) kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "201")]
    pub(crate) etag: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "101")]
    pub(crate) id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "2")]
    pub(crate) snippet: ::core::option::Option<LiveChatMessageSnippet>,
    #[prost(message, optional, tag = "3")]
    pub(crate) author_details: ::core::option::Option<LiveChatMessageAuthorDetails>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatMessageAuthorDetails {
    #[prost(string, optional, tag = "10101")]
    pub(crate) channel_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "102")]
    pub(crate) channel_url: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "103")]
    pub(crate) display_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "104")]
    pub(crate) profile_image_url: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "4")]
    pub(crate) is_verified: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "5")]
    pub(crate) is_chat_owner: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "6")]
    pub(crate) is_chat_sponsor: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "7")]
    pub(crate) is_chat_moderator: ::core::option::Option<bool>,
}
#[derive(Clone, PartialEq, ::prost::Message)]
pub(crate) struct LiveChatMessageSnippet {
    #[prost(
        enumeration = "live_chat_message_snippet::type_wrapper::Type",
        optional,
        tag = "1"
    )]
    pub(crate) r#type: ::core::option::Option<i32>,
    #[prost(string, optional, tag = "201")]
    pub(crate) live_chat_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "301")]
    pub(crate) author_channel_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub(crate) published_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "17")]
    pub(crate) has_display_content: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "16")]
    pub(crate) display_message: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(
        oneof = "live_chat_message_snippet::DisplayedContent",
        tags = "19, 22, 27, 28, 29, 30, 31, 32, 33, 34"
    )]
    pub(crate) displayed_content:
        ::core::option::Option<live_chat_message_snippet::DisplayedContent>,
}
pub(crate) mod live_chat_message_snippet {
    pub(crate) mod type_wrapper {
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration,
        )]
        #[repr(i32)]
        pub(crate) enum Type {
            InvalidType = 0,
            TextMessageEvent = 1,
            Tombstone = 2,
            FanFundingEvent = 3,
            ChatEndedEvent = 4,
            SponsorOnlyModeStartedEvent = 5,
            SponsorOnlyModeEndedEvent = 6,
            NewSponsorEvent = 7,
            MemberMilestoneChatEvent = 17,
            MembershipGiftingEvent = 18,
            GiftMembershipReceivedEvent = 19,
            UserBannedEvent = 10,
            SuperChatEvent = 15,
            SuperStickerEvent = 16,
            PollEvent = 20,
            GiftEvent = 21,
        }
    }
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub(crate) enum DisplayedContent {
        #[prost(message, tag = "19")]
        TextMessageDetails(super::LiveChatTextMessageDetails),
        #[prost(message, tag = "22")]
        UserBannedDetails(super::LiveChatUserBannedMessageDetails),
        #[prost(message, tag = "27")]
        SuperChatDetails(super::LiveChatSuperChatDetails),
        #[prost(message, tag = "28")]
        SuperStickerDetails(super::LiveChatSuperStickerDetails),
        #[prost(message, tag = "29")]
        NewSponsorDetails(super::LiveChatNewSponsorDetails),
        #[prost(message, tag = "30")]
        MemberMilestoneChatDetails(super::LiveChatMemberMilestoneChatDetails),
        #[prost(message, tag = "31")]
        MembershipGiftingDetails(super::LiveChatMembershipGiftingDetails),
        #[prost(message, tag = "32")]
        GiftMembershipReceivedDetails(super::LiveChatGiftMembershipReceivedDetails),
        #[prost(message, tag = "33")]
        PollDetails(super::LiveChatPollDetails),
        #[prost(message, tag = "34")]
        GiftDetails(super::LiveChatGiftDetails),
    }
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatTextMessageDetails {
    #[prost(string, optional, tag = "1")]
    pub(crate) message_text: ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatUserBannedMessageDetails {
    #[prost(message, optional, tag = "1")]
    pub(crate) banned_user_details: ::core::option::Option<ChannelProfileDetails>,
    #[prost(
        enumeration = "live_chat_user_banned_message_details::ban_type_wrapper::BanType",
        optional,
        tag = "2"
    )]
    pub(crate) ban_type: ::core::option::Option<i32>,
    #[prost(uint64, optional, tag = "4")]
    pub(crate) ban_duration_seconds: ::core::option::Option<u64>,
}
pub(crate) mod live_chat_user_banned_message_details {
    pub(crate) mod ban_type_wrapper {
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration,
        )]
        #[repr(i32)]
        pub(crate) enum BanType {
            Permanent = 1,
            Temporary = 2,
        }
    }
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatSuperChatDetails {
    #[prost(uint64, optional, tag = "1")]
    pub(crate) amount_micros: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "2")]
    pub(crate) currency: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub(crate) amount_display_string: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub(crate) user_comment: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "5")]
    pub(crate) tier: ::core::option::Option<u32>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatSuperStickerDetails {
    #[prost(uint64, optional, tag = "1")]
    pub(crate) amount_micros: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "2")]
    pub(crate) currency: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub(crate) amount_display_string: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "4")]
    pub(crate) tier: ::core::option::Option<u32>,
    #[prost(message, optional, tag = "5")]
    pub(crate) super_sticker_metadata: ::core::option::Option<SuperStickerMetadata>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatNewSponsorDetails {
    #[prost(string, optional, tag = "1")]
    pub(crate) member_level_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "2")]
    pub(crate) is_upgrade: ::core::option::Option<bool>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatMemberMilestoneChatDetails {
    #[prost(string, optional, tag = "1")]
    pub(crate) member_level_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "2")]
    pub(crate) member_month: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub(crate) user_comment: ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatMembershipGiftingDetails {
    #[prost(int32, optional, tag = "1")]
    pub(crate) gift_memberships_count: ::core::option::Option<i32>,
    #[prost(string, optional, tag = "2")]
    pub(crate) gift_memberships_level_name: ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatGiftMembershipReceivedDetails {
    #[prost(string, optional, tag = "1")]
    pub(crate) member_level_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub(crate) gifter_channel_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub(crate) associated_membership_gifting_message_id:
        ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatPollDetails {}
#[derive(Clone, Copy, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct LiveChatGiftDetails {}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct SuperStickerMetadata {
    #[prost(string, optional, tag = "1")]
    pub(crate) sticker_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub(crate) alt_text: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub(crate) alt_text_language: ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct ChannelProfileDetails {
    #[prost(string, optional, tag = "101")]
    pub(crate) channel_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub(crate) channel_url: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub(crate) display_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub(crate) profile_image_url: ::core::option::Option<::prost::alloc::string::String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, ::prost::Message)]
pub(crate) struct PageInfo {
    #[prost(int32, optional, tag = "1")]
    pub(crate) total_results: ::core::option::Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub(crate) results_per_page: ::core::option::Option<i32>,
}
