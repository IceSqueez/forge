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

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource, TypedEvent};
    use forge_platform_twitch::vocabulary::{BotStatusChanged, BotStatusTag};
    use forge_platform_twitch::{BotModerator, BotStatus};

    use super::TwitchBotPresence;
    use forge_integration_presence::BotPresence;

    fn status_changed(
        status: BotStatusTag,
        login: Option<&str>,
        moderator: BotModerator,
    ) -> BotStatusChanged {
        BotStatusChanged {
            status,
            login: login.map(str::to_owned),
            moderator,
        }
    }

    fn connected(login: &str) -> BotStatus {
        BotStatus::Connected {
            login: login.to_owned(),
        }
    }

    fn connected_presence() -> TwitchBotPresence {
        let mut presence = TwitchBotPresence::default();
        presence.apply(connected("forgebot"), BotModerator::Moderator);
        presence
    }

    #[test]
    fn a_live_status_change_replaces_status_and_moderator() {
        for (changed, status, moderator) in [
            (
                status_changed(
                    BotStatusTag::Connected,
                    Some("forgebot"),
                    BotModerator::NotModerator,
                ),
                connected("forgebot"),
                BotModerator::NotModerator,
            ),
            (
                status_changed(
                    BotStatusTag::ReauthRequired,
                    Some("forgebot"),
                    BotModerator::Moderator,
                ),
                BotStatus::ReauthRequired {
                    login: "forgebot".to_owned(),
                },
                BotModerator::Moderator,
            ),
            (
                status_changed(BotStatusTag::NotConnected, None, BotModerator::Unknown),
                BotStatus::NotConnected,
                BotModerator::Unknown,
            ),
        ] {
            let mut presence = TwitchBotPresence::default();
            presence.apply(connected("someone_else"), BotModerator::Moderator);

            presence.apply_status_changed(&changed);

            assert_eq!(
                (presence.status(), presence.moderator()),
                (&status, moderator)
            );
        }
    }

    #[test]
    fn a_bot_status_event_applies_only_when_twitch_published_it() {
        let changed = status_changed(
            BotStatusTag::Connected,
            Some("forgebot"),
            BotModerator::Moderator,
        );
        let applied = |source| {
            let mut presence = TwitchBotPresence::default();
            presence.apply_event(&changed.clone().into_event(source, None));
            presence.is_connected()
        };

        assert_eq!(
            (applied(EventSource::Twitch), applied(EventSource::Kick)),
            (true, false)
        );
    }

    #[test]
    fn a_bot_status_event_with_an_unknown_status_word_is_ignored() {
        let mut payload = serde_json::to_value(status_changed(
            BotStatusTag::Connected,
            Some("forgebot"),
            BotModerator::Moderator,
        ))
        .unwrap();
        payload["status"] = serde_json::json!("exploded");
        let event = Event::new(EventSource::Twitch, BotStatusChanged::KIND, payload);
        let mut presence = TwitchBotPresence::default();

        presence.apply_event(&event);

        assert!(!presence.is_connected());
    }

    #[test]
    fn a_status_change_without_the_login_it_needs_changes_nothing_and_does_not_block_the_seed() {
        for tag in [BotStatusTag::Connected, BotStatusTag::ReauthRequired] {
            let mut presence = TwitchBotPresence::default();

            let changed =
                presence.apply_status_changed(&status_changed(tag, None, BotModerator::Moderator));
            presence.apply_seed(connected("forgebot"), BotModerator::Moderator);

            assert!(!changed && presence.is_connected(), "{tag:?}");
        }
    }

    #[test]
    fn seed_applies_while_no_live_status_was_heard() {
        let mut presence = TwitchBotPresence::default();

        let changed = presence.apply_seed(connected("forgebot"), BotModerator::NotModerator);

        assert!(changed);
        assert_eq!(presence.connected_login(), Some("forgebot"));
    }

    #[test]
    fn late_seed_never_overwrites_a_live_status_even_one_equal_to_the_initial_state() {
        let mut presence = TwitchBotPresence::default();
        presence.apply_status_changed(&status_changed(
            BotStatusTag::NotConnected,
            None,
            BotModerator::Unknown,
        ));

        let changed = presence.apply_seed(connected("forgebot"), BotModerator::Moderator);

        assert!(!changed);
        assert_eq!(presence.status(), &BotStatus::NotConnected);
    }

    #[test]
    fn apply_reports_a_change_only_when_status_or_moderator_differs() {
        for (status, moderator, expected) in [
            (connected("forgebot"), BotModerator::Moderator, false),
            (connected("forgebot"), BotModerator::NotModerator, true),
            (connected("otherbot"), BotModerator::Moderator, true),
            (BotStatus::NotConnected, BotModerator::Moderator, true),
        ] {
            let mut presence = connected_presence();

            assert_eq!(
                presence.apply(status.clone(), moderator),
                expected,
                "{status:?} {moderator:?}"
            );
        }
    }

    fn translate(twitch: &TwitchBotPresence, presence: &mut BotPresence) {
        presence.set_connected(twitch.is_connected());
    }

    fn connected_bot_presence() -> BotPresence {
        let mut presence = BotPresence::default();
        translate(&connected_presence(), &mut presence);
        presence
    }

    #[test]
    fn composer_cannot_pick_the_bot_while_no_bot_is_connected() {
        for status in [
            BotStatus::NotConnected,
            BotStatus::ReauthRequired {
                login: "forgebot".to_owned(),
            },
        ] {
            let mut twitch = TwitchBotPresence::default();
            twitch.apply(status.clone(), BotModerator::Unknown);
            let mut presence = BotPresence::default();
            translate(&twitch, &mut presence);

            let changed = presence.set_composer_sends_as_bot(true);

            assert!(!changed && !presence.composer_sends_as_bot(), "{status:?}");
        }
    }

    #[test]
    fn composer_choice_toggles_between_bot_and_me_while_connected() {
        let mut presence = connected_bot_presence();

        let to_bot = presence.set_composer_sends_as_bot(true);
        let again = presence.set_composer_sends_as_bot(true);
        let to_me = presence.set_composer_sends_as_bot(false);

        assert_eq!((to_bot, again, to_me), (true, false, true));
        assert!(!presence.composer_sends_as_bot());
    }

    #[test]
    fn leaving_connected_resets_the_composer_to_me_for_the_next_connection() {
        for leave in [
            BotStatus::NotConnected,
            BotStatus::ReauthRequired {
                login: "forgebot".to_owned(),
            },
        ] {
            let mut twitch = connected_presence();
            let mut presence = BotPresence::default();
            translate(&twitch, &mut presence);
            presence.set_composer_sends_as_bot(true);

            twitch.apply(leave.clone(), BotModerator::Unknown);
            translate(&twitch, &mut presence);
            twitch.apply(connected("forgebot"), BotModerator::Moderator);
            translate(&twitch, &mut presence);

            assert!(!presence.composer_sends_as_bot(), "{leave:?}");
        }
    }

    #[test]
    fn a_moderator_only_change_keeps_the_composer_on_the_bot() {
        let mut twitch = connected_presence();
        let mut presence = BotPresence::default();
        translate(&twitch, &mut presence);
        presence.set_composer_sends_as_bot(true);

        twitch.apply(connected("forgebot"), BotModerator::NotModerator);
        translate(&twitch, &mut presence);

        assert!(presence.composer_sends_as_bot());
    }
}
