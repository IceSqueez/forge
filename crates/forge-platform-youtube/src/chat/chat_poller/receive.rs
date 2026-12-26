use super::*;

pub(crate) struct ChatSession<'a> {
    pub(crate) live_chat_id: &'a str,
    pub(crate) broadcast_id: &'a str,
    pub(crate) checked_chat: &'a tokio::sync::watch::Receiver<CheckedChat>,
    pub(crate) dedup: &'a mut DedupSet,
    pub(crate) health: &'a mut PollHealthTracker,
    pub(crate) is_live: &'a mut bool,
    pub(crate) cancel: &'a CancellationToken,
}

impl ChatSession<'_> {
    pub(crate) fn broadcast_moved_on(&self) -> bool {
        !self.holds_open(&self.checked_chat.borrow())
    }

    pub(crate) async fn until_broadcast_moved_on(&self) {
        let mut checked_chat = self.checked_chat.clone();
        if checked_chat
            .wait_for(|checked| !self.holds_open(checked))
            .await
            .is_err()
        {
            std::future::pending::<()>().await;
        }
    }

    fn holds_open(&self, checked: &CheckedChat) -> bool {
        matches!(
            checked,
            CheckedChat::Open { live_chat_id } if live_chat_id == self.live_chat_id
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReceiveExit {
    Stop,
    BroadcastEnded,
    Resolve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageEffect {
    Continue { delivered_fresh: bool },
    ChatEnded,
    BusClosed,
}

impl YouTubeChatPoller {
    pub(crate) fn timings(&self) -> ChatPollTimings {
        self.timings
    }

    pub(crate) async fn handle_page(
        &self,
        response: &ChatMessagesResponse,
        session: &mut ChatSession<'_>,
    ) -> PageEffect {
        let mut chat_ended = false;
        let mut delivered_fresh = false;
        self.report_receive_health(ChatReceiveHealth::Healthy);
        for item in &response.items {
            if item_type(item) == CHAT_ENDED_EVENT_TYPE {
                chat_ended = true;
                if let Some(event) =
                    self.chat_ended_event(item, session.broadcast_id, session.dedup)
                {
                    *session.is_live = false;
                    if self.bus_sender.send(event).is_err() {
                        return PageEffect::BusClosed;
                    }
                }
                continue;
            }
            self.avatars.record(item);
            if let Some(event) = self.build_event(item, session.dedup) {
                delivered_fresh = true;
                if item_type(item) == USER_BANNED_EVENT_TYPE {
                    self.record_observed_ban(item).await;
                }
                if self.bus_sender.send(event).is_err() {
                    return PageEffect::BusClosed;
                }
            }
        }
        if chat_ended {
            PageEffect::ChatEnded
        } else {
            PageEffect::Continue { delivered_fresh }
        }
    }
}
