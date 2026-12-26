use super::{ReplyTarget, UserMenuTarget};
use forge_components::TextInput;
use forge_engine::ActionEngineHandle;
use forge_speak_queue::SpeakQueueHandle;
use forge_storage::{ChatHistoryRepo, VoiceAliasRepo};
use forge_types::Shared;
use gpui::{Entity, FocusHandle, Subscription};
use std::sync::Arc;

pub struct ChatServices {
    pub rt_handle: tokio::runtime::Handle,
    pub action_engine: ActionEngineHandle,
    pub chat_history_repo: Arc<dyn ChatHistoryRepo>,
    pub voice_alias_repo: Arc<dyn VoiceAliasRepo>,
    pub speak: Option<SpeakQueueHandle>,
    pub bot_accounts: Shared<Vec<String>>,
}

pub(super) struct ReplyMenuState {
    pub(super) reply_target: Option<ReplyTarget>,
    pub(super) reply_input: Entity<TextInput>,
    pub(super) user_menu: Option<UserMenuTarget>,
    pub(super) menu_focus: FocusHandle,
    pub(super) menu_focus_restore: Option<FocusHandle>,
}

pub(super) struct ChatSubscriptions {
    pub(super) _timeline_sub: Subscription,
    pub(super) _drawer_sub: Subscription,
    pub(super) _moderation_sub: Subscription,
    pub(super) _reply_sub: Subscription,
    pub(super) _lifecycle_obs: Option<Subscription>,
}
