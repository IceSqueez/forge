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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{api_at, broadcaster_id_source, token_source};
    use forge_events::FailedDelivery;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn failing_token() -> TokenSource {
        Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::Network {
                    reason: "token refresh failed".to_owned(),
                })
            })
        })
    }

    fn failing_broadcaster_id() -> BroadcasterIdSource {
        Arc::new(|| {
            Box::pin(async {
                Err(PlatformError::Network {
                    reason: "channel lookup failed".to_owned(),
                })
            })
        })
    }

    async fn chat_server(answer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat"))
            .respond_with(answer)
            .mount(&server)
            .await;
        server
    }

    fn sent_answer() -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK)
            .set_body_json(serde_json::json!({ "data": { "is_sent": true } }))
    }

    fn sender(
        server: &MockServer,
        tokens: TokenSource,
        broadcaster_ids: BroadcasterIdSource,
    ) -> KickChatSender {
        KickChatSender::new(
            Arc::new(KickSendChat::new(api_at(&server.uri()))),
            tokens,
            broadcaster_ids,
        )
    }

    async fn request_count(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    const PLAIN: ChatLine<'static> = ChatLine::Message { as_bot: false };
    const BOT: ChatLine<'static> = ChatLine::Message { as_bot: true };
    const REPLY: ChatLine<'static> = ChatLine::Reply {
        parent_message_id: "parent-7",
    };

    mod send {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::message(PLAIN)]
        #[case::bot(BOT)]
        #[case::reply(REPLY)]
        #[tokio::test]
        async fn stops_without_request_at_token_stage(#[case] line: ChatLine<'static>) {
            let server = chat_server(sent_answer()).await;

            let undelivered = sender(&server, failing_token(), failing_broadcaster_id())
                .send("hi", line)
                .await
                .expect_err("no token means no send");

            assert_eq!(
                (
                    undelivered.stage,
                    undelivered.failure.delivery(),
                    request_count(&server).await
                ),
                (ChatSendStage::Token, FailedDelivery::NotDelivered, 0)
            );
        }

        #[rstest]
        #[case::message(PLAIN)]
        #[case::reply(REPLY)]
        #[tokio::test]
        async fn stops_without_request_at_broadcaster_stage(#[case] line: ChatLine<'static>) {
            let server = chat_server(sent_answer()).await;

            let undelivered = sender(&server, token_source(), failing_broadcaster_id())
                .send("hi", line)
                .await
                .expect_err("no broadcaster id means no send");

            assert_eq!(
                (
                    undelivered.stage,
                    undelivered.failure.delivery(),
                    request_count(&server).await
                ),
                (ChatSendStage::Broadcaster, FailedDelivery::NotDelivered, 0)
            );
        }

        #[tokio::test]
        async fn bot_line_skips_broadcaster_lookup() {
            let server = chat_server(sent_answer()).await;

            let outcome = sender(&server, token_source(), failing_broadcaster_id())
                .send("hi", BOT)
                .await;

            assert!(outcome.is_ok(), "{:?}", outcome.err());
        }

        #[rstest]
        #[case::message(PLAIN, "user", serde_json::json!(42), serde_json::Value::Null)]
        #[case::bot(BOT, "bot", serde_json::Value::Null, serde_json::Value::Null)]
        #[case::reply(REPLY, "user", serde_json::json!(42), serde_json::json!("parent-7"))]
        #[tokio::test]
        async fn hands_off_line_as_its_author(
            #[case] line: ChatLine<'static>,
            #[case] expected_type: &str,
            #[case] expected_broadcaster: serde_json::Value,
            #[case] expected_parent: serde_json::Value,
        ) {
            let server = chat_server(sent_answer()).await;

            sender(&server, token_source(), broadcaster_id_source(42))
                .send("hi", line)
                .await
                .unwrap();

            let requests = server.received_requests().await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
            assert_eq!(
                (
                    &body["type"],
                    &body["broadcaster_user_id"],
                    &body["reply_to_message_id"]
                ),
                (
                    &serde_json::json!(expected_type),
                    &expected_broadcaster,
                    &expected_parent
                )
            );
        }

        #[tokio::test]
        async fn attributes_kick_refusal_to_hand_off() {
            let server = chat_server(
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({ "data": { "is_sent": false } })),
            )
            .await;

            let undelivered = sender(&server, token_source(), broadcaster_id_source(42))
                .send("hi", PLAIN)
                .await
                .expect_err("is_sent false must not deliver");

            assert_eq!(
                (undelivered.stage, undelivered.failure.delivery()),
                (ChatSendStage::HandOff, FailedDelivery::NotDelivered)
            );
        }
    }
}
