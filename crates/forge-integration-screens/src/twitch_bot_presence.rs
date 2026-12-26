use std::sync::Arc;

use forge_events::{Event, EventSource, TypedEvent};
use forge_platform_twitch::vocabulary::BotStatusChanged;
use forge_platform_twitch::{BotModerator, BotStatus, TwitchBotAccount};
use gpui::{App, AsyncApp, Entity};

use forge_integration_presence::BotPresence;

pub struct TwitchBotPresence {
    status: BotStatus,
    moderator: BotModerator,
    heard_live_status: bool,
}

impl Default for TwitchBotPresence {
    fn default() -> Self {
        Self {
            status: BotStatus::NotConnected,
            moderator: BotModerator::Unknown,
            heard_live_status: false,
        }
    }
}

impl TwitchBotPresence {
    pub(crate) fn status(&self) -> &BotStatus {
        &self.status
    }

    pub(crate) fn moderator(&self) -> BotModerator {
        self.moderator
    }

    fn connected_login(&self) -> Option<&str> {
        match &self.status {
            BotStatus::Connected { login } => Some(login),
            BotStatus::NotConnected | BotStatus::ReauthRequired { .. } => None,
        }
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.connected_login().is_some()
    }

    pub(crate) fn apply(&mut self, status: BotStatus, moderator: BotModerator) -> bool {
        if self.status == status && self.moderator == moderator {
            return false;
        }
        self.status = status;
        self.moderator = moderator;
        true
    }

    pub(crate) fn apply_status_changed(&mut self, changed: &BotStatusChanged) -> bool {
        let Some(status) = changed.bot_status() else {
            return false;
        };
        self.heard_live_status = true;
        self.apply(status, changed.moderator)
    }

    pub fn apply_event(&mut self, event: &Event) -> bool {
        if event.source != EventSource::Twitch {
            return false;
        }
        BotStatusChanged::from_event(event)
            .is_some_and(|changed| self.apply_status_changed(&changed))
    }

    fn apply_seed(&mut self, status: BotStatus, moderator: BotModerator) -> bool {
        !self.heard_live_status && self.apply(status, moderator)
    }
}

pub fn mirror_into_bot_presence(
    twitch: &Entity<TwitchBotPresence>,
    presence: Entity<BotPresence>,
    cx: &mut App,
) {
    cx.observe(twitch, move |twitch, cx| {
        let connected = twitch.read(cx).is_connected();
        presence.update(cx, |presence, cx| {
            if presence.set_connected(connected) {
                cx.notify();
            }
        });
    })
    .detach();
}

pub fn start_twitch_bot_seed(
    cx: &mut AsyncApp,
    presence: Entity<TwitchBotPresence>,
    bot: Arc<TwitchBotAccount>,
    rt_handle: &tokio::runtime::Handle,
) {
    let reply =
        forge_ui_base::on_runtime(
            rt_handle,
            async move { (bot.status(), bot.moderator_status()) },
        );
    cx.spawn(async move |cx| {
        if let Ok((status, moderator)) = reply.await {
            presence.update(cx, |presence, cx| {
                if presence.apply_seed(status, moderator) {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
