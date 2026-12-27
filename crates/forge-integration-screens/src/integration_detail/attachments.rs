use super::IntegrationDetail;
use crate::twitch_bot_presence::TwitchBotPresence;
use crate::twitch_bot_section::{StreamerSignInRequested, TwitchBotSection};
use forge_platform_twitch::TwitchBotAccount;
use gpui::{Context, Entity, prelude::*};
use std::sync::Arc;

impl IntegrationDetail {
    pub fn attach_twitch_bot(
        &mut self,
        bot: Arc<TwitchBotAccount>,
        presence: Entity<TwitchBotPresence>,
        cx: &mut Context<Self>,
    ) {
        if self
            .services
            .pre_connection
            .device_code_sign_in(self.ports.status.id())
            .is_none()
        {
            return;
        }
        let rt_handle = self.services.rt_handle.clone();
        let streamer_login = self.ports.status.hero_name();
        let section =
            cx.new(|cx| TwitchBotSection::new(bot, presence, rt_handle, streamer_login, cx));
        self.sign_in._twitch_bot_subs = vec![
            cx.subscribe(
                &section,
                |this, _section, _: &StreamerSignInRequested, cx| this.reauthorize(cx),
            ),
            cx.observe(&section, |_, _, cx| cx.notify()),
        ];
        self.sign_in.twitch_bot = Some(section);
        cx.notify();
    }
}
