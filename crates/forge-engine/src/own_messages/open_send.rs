use std::time::{Duration, Instant};

use forge_events::SenderRole;
use forge_platform_core::BotSendEcho;
use forge_types::{AuthorAccount, EventId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Coverage {
    streamer: bool,
    bot: bool,
}

impl Coverage {
    pub(super) const EVERY_OWN_ACCOUNT: Self = Self {
        streamer: true,
        bot: true,
    };

    pub(super) fn acting_as(role: Option<SenderRole>, bot_send_echo: BotSendEcho) -> Self {
        match role {
            None => Self::EVERY_OWN_ACCOUNT,
            Some(SenderRole::Streamer) => Self {
                streamer: true,
                bot: false,
            },
            Some(SenderRole::Bot) => Self {
                streamer: bot_send_echo == BotSendEcho::BotOrStreamerAccount,
                bot: true,
            },
        }
    }

    pub(super) fn covers(self, account: AuthorAccount) -> bool {
        match account {
            AuthorAccount::Streamer => self.streamer,
            AuthorAccount::ConnectedBot | AuthorAccount::PossiblyBot => self.bot,
            AuthorAccount::Other => false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum SendStage {
    Dispatched { at: Instant },
    AwaitingEcho { settled_at_healthy: Duration },
}

#[derive(Debug, Clone)]
pub(super) struct OpenSend {
    pub(super) key: EventId,
    pub(super) coverage: Coverage,
    pub(super) text: String,
    pub(super) message_id: Option<String>,
    pub(super) stage: SendStage,
}

impl OpenSend {
    pub(super) fn carries_message_id(&self, message_id: &str) -> bool {
        !message_id.is_empty() && self.message_id.as_deref() == Some(message_id)
    }

    pub(super) fn carries_text(&self, text: &str) -> bool {
        !text.is_empty() && self.text == text
    }

    pub(super) fn settle(&mut self, settled_at_healthy: Duration) {
        if self.is_dispatched() {
            self.stage = SendStage::AwaitingEcho { settled_at_healthy };
        }
    }

    pub(super) fn is_dispatched(&self) -> bool {
        matches!(self.stage, SendStage::Dispatched { .. })
    }
}
