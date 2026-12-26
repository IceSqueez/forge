use std::sync::Arc;

use forge_platform_core::{ChatSendFailure, PlatformError, SentChat};
use futures::future::BoxFuture;

use crate::api::chat_messages::{ChatAuthor, KickSendChat};

type TokenSource = Arc<dyn Fn() -> BoxFuture<'static, Result<String, PlatformError>> + Send + Sync>;
type BroadcasterIdSource =
    Arc<dyn Fn() -> BoxFuture<'static, Result<u64, PlatformError>> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatSendStage {
    Token,
    Broadcaster,
    HandOff,
}

#[derive(Debug)]
pub(crate) struct UndeliveredChat {
    pub(crate) stage: ChatSendStage,
    pub(crate) failure: ChatSendFailure,
}

impl UndeliveredChat {
    fn before_hand_off(stage: ChatSendStage, cause: PlatformError) -> Self {
        Self {
            stage,
            failure: ChatSendFailure::before_hand_off(cause),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatLine<'a> {
    Message { as_bot: bool },
    Reply { parent_message_id: &'a str },
}

pub(crate) struct KickChatSender {
    client: Arc<KickSendChat>,
    token_source: TokenSource,
    broadcaster_id_source: BroadcasterIdSource,
}

impl KickChatSender {
    pub(crate) fn new(
        client: Arc<KickSendChat>,
        token_source: TokenSource,
        broadcaster_id_source: BroadcasterIdSource,
    ) -> Self {
        Self {
            client,
            token_source,
            broadcaster_id_source,
        }
    }

    pub(crate) async fn send(
        &self,
        content: &str,
        line: ChatLine<'_>,
    ) -> Result<SentChat, UndeliveredChat> {
        let token = (self.token_source)()
            .await
            .map_err(|cause| UndeliveredChat::before_hand_off(ChatSendStage::Token, cause))?;
        let (author, reply_to_message_id) = match line {
            ChatLine::Message { as_bot: true } => (ChatAuthor::Bot, None),
            ChatLine::Message { as_bot: false } => (self.broadcaster().await?, None),
            ChatLine::Reply { parent_message_id } => {
                (self.broadcaster().await?, Some(parent_message_id))
            }
        };
        self.client
            .send(content, &token, author, reply_to_message_id)
            .await
            .map_err(|failure| UndeliveredChat {
                stage: ChatSendStage::HandOff,
                failure,
            })
    }

    async fn broadcaster(&self) -> Result<ChatAuthor, UndeliveredChat> {
        (self.broadcaster_id_source)()
            .await
            .map(|user_id| ChatAuthor::Broadcaster { user_id })
            .map_err(|cause| UndeliveredChat::before_hand_off(ChatSendStage::Broadcaster, cause))
    }
}
