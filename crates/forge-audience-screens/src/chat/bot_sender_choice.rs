use std::sync::Arc;

use forge_platform_core::{IntegrationAccountRoles, RevisionWait, SenderPreference};
use forge_types::PlatformId;
use gpui::{Context, Task};

use super::bot_sender::{BotSender, bot_sender_connected};
use super::send_plan::PlatformSender;

pub struct BotSenderChoice {
    platform: PlatformId,
    sender: BotSender,
    _roles_bridge: Option<Task<()>>,
}

impl BotSenderChoice {
    pub fn new(
        platform: PlatformId,
        roles: Option<Arc<dyn IntegrationAccountRoles>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut sender = BotSender::default();
        let roles_bridge = roles.map(|roles| {
            let declarations = roles.roles();
            let mut watch = roles.watch();
            sender.set_connected(bot_sender_connected(&declarations, &watch.current()));
            cx.spawn(async move |this, cx| {
                while watch.changed().await == RevisionWait::Changed {
                    let connected = bot_sender_connected(&declarations, &watch.current());
                    if this
                        .update(cx, |this, cx| this.apply_connected(connected, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
        Self {
            platform,
            sender,
            _roles_bridge: roles_bridge,
        }
    }

    pub(crate) fn current(&self) -> Option<PlatformSender> {
        self.sender.is_connected().then(|| PlatformSender {
            platform: self.platform,
            preference: if self.sender.sends_as_bot() {
                SenderPreference::BotOnly
            } else {
                SenderPreference::Streamer
            },
        })
    }

    pub(crate) fn choose(&mut self, as_bot: bool, cx: &mut Context<Self>) {
        if self.sender.choose(as_bot) {
            cx.notify();
        }
    }

    fn apply_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if self.sender.set_connected(connected) {
            cx.notify();
        }
    }
}
