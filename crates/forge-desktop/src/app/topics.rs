use gpui::Entity;

use crate::audience::chat_feed::ChatFeed;
use crate::audience::event_log::EventLog;
use crate::audience::event_loss::EventLoss;
use crate::audience::home_stats::HomeStats;
use crate::audio::speak_state::SpeakState;
use crate::automation::globals::Globals;
use crate::automation::queue_health::QueueHealth;
use crate::data_flows::problem_report::ProblemReport;
use crate::data_flows::update_flow::UpdateFlow;
use crate::integration_presence::bot_presence::BotPresence;
use crate::integration_presence::integration_lifecycle::IntegrationLifecycle;
use crate::integrations::platforms::PlatformConnectivity;
use crate::integrations::twitch_bot_presence::TwitchBotPresence;
use crate::ui_base::awake_state::AwakeState;

pub(crate) struct Topics {
    pub(crate) chat_feed: Entity<ChatFeed>,
    pub(crate) home_stats: Entity<HomeStats>,
    pub(crate) event_log: Entity<EventLog>,
    pub(crate) globals: Entity<Globals>,
    pub(crate) platforms: Entity<PlatformConnectivity>,
    pub(crate) speak: Entity<SpeakState>,
    pub(crate) queue_health: Entity<QueueHealth>,
    pub(crate) event_loss: Entity<EventLoss>,
    pub(crate) awake: Entity<AwakeState>,
    pub(crate) integration_lifecycle: Entity<IntegrationLifecycle>,
    pub(crate) update_flow: Entity<UpdateFlow>,
    pub(crate) problem_report: Entity<ProblemReport>,
    pub(crate) twitch_bot: Entity<TwitchBotPresence>,
    pub(crate) bot_presence: Entity<BotPresence>,
}

impl Topics {
    #[expect(
        clippy::too_many_arguments,
        reason = "constructor receives each shared handle it wires"
    )]
    pub(crate) fn new(
        chat_feed: Entity<ChatFeed>,
        home_stats: Entity<HomeStats>,
        event_log: Entity<EventLog>,
        globals: Entity<Globals>,
        platforms: Entity<PlatformConnectivity>,
        speak: Entity<SpeakState>,
        queue_health: Entity<QueueHealth>,
        event_loss: Entity<EventLoss>,
        awake: Entity<AwakeState>,
        integration_lifecycle: Entity<IntegrationLifecycle>,
        update_flow: Entity<UpdateFlow>,
        problem_report: Entity<ProblemReport>,
        twitch_bot: Entity<TwitchBotPresence>,
        bot_presence: Entity<BotPresence>,
    ) -> Self {
        Self {
            chat_feed,
            home_stats,
            event_log,
            globals,
            platforms,
            speak,
            queue_health,
            event_loss,
            awake,
            integration_lifecycle,
            update_flow,
            problem_report,
            twitch_bot,
            bot_presence,
        }
    }
}
