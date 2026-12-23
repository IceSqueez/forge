mod api;
mod auth;
mod ban_ledger;
mod ban_list;
mod builtin;
pub(crate) mod control;
mod current_values;
#[cfg(test)]
#[path = "../../forge-platform-core/test_support/emitted_codes.rs"]
mod emitted_codes;
pub mod endpoint_surfaces;
mod gateway;
mod integration;
mod platform;
mod pusher;
mod quick_actions;
mod sub_actions;
#[cfg(test)]
mod test_support;
mod triggers;
mod viewer_step;
pub mod vocabulary;

pub use api::categories::KickCategories;
pub use api::channel::KickChannel;
pub use api::chat_messages::KickSendChat;
pub use api::moderation::{BanNote, BanSubject, KickModeration};
pub use api::poller::spawn_kick_poller;
pub use api::rewards::KickRewards;
pub use api::users::KickViewerAvatars;
pub use auth::credentials::{KICK_CREDENTIAL_ID, KickCredentials};
pub use auth::credentials_manager::KickCredentialsManager;
pub use auth::oauth_client::{
    KICK_OAUTH_BUDGET_CAPACITY, KICK_OAUTH_BUDGET_WINDOW, KickOAuthClient, kick_oauth_gateway,
};
pub use auth::{
    KICK_CLIENT_ID_ENV, KICK_CLIENT_SECRET_ENV, KickAuthBundle, KickAuthFlow, KickSignIn,
    client_credentials,
};
pub use builtin::{KickIntegrationBundle, register_kick_triggers};
pub use current_values::KickCurrentValues;
pub use gateway::{
    KICK_API_BUDGET_CAPACITY, KICK_API_BUDGET_WINDOW, KICK_CHANNEL_INFO_BUDGET_CAPACITY,
    KICK_CHANNEL_INFO_BUDGET_WINDOW, KICK_REALTIME_BUDGET_CAPACITY, KICK_REALTIME_BUDGET_WINDOW,
    kick_api_gateway, kick_channel_info_gateway, kick_realtime_gateway,
};
pub use integration::{KICK_CHAT_LIMITS, KICK_INTEGRATION};
pub use platform::KickPlatform;
pub use pusher::chat::{KickChat, KickChatHandle};
pub use pusher::chatroom_lookup::ChannelInfoFetcher;
pub use pusher::realtime_settings::PusherSettingsSource;
pub use pusher::{chat, error, protocol};
pub use sub_actions::{KickSubActionDeps, register_kick_sub_actions};
pub use viewer_step::{KICK_TIMEOUT_RANGE, viewer_step};

pub use api::categories::CategoryMatch;
pub use api::channel::ChannelSnapshot;
pub use api::poller::KickPollerHandle;
pub use api::poller::KickViewerSource;
pub use api::poller::PollerAuth;
pub use api::rewards::CreateRewardParams;
pub use api::rewards::RedemptionRecord;
pub use api::rewards::UpdateRewardParams;
pub use auth::KICK_AUTHORIZE_ENDPOINT;
pub use auth::LoopbackCode;
pub use pusher::chatroom_lookup::KickChannelInfo;
pub use vocabulary::messages::KICK_COMMUNITY_NOTE;
