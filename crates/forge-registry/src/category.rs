#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriggerCategory {
    Chat,
    Subscriptions,
    Bits,
    Raids,
    Moderation,
    ChannelPoints,
    Polls,
    Predictions,
    Hype,
    Charity,
    Donations,
    Goals,
    Clips,
    Streams,
    Users,
    Integration,
    Core,
    Server,
    Timer,
    Ungrouped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepExposure {
    Contained,
    Sensitive,
}

impl StepExposure {
    pub fn of_category(category: SubActionCategory) -> Self {
        match category {
            SubActionCategory::Globals
            | SubActionCategory::Logic
            | SubActionCategory::Delay
            | SubActionCategory::Audio
            | SubActionCategory::Tts
            | SubActionCategory::Overlay => Self::Contained,
            SubActionCategory::Chat
            | SubActionCategory::Moderation
            | SubActionCategory::ChannelPoints
            | SubActionCategory::PollsPredictions
            | SubActionCategory::Scripts
            | SubActionCategory::Files
            | SubActionCategory::Integration
            | SubActionCategory::Http
            | SubActionCategory::Server
            | SubActionCategory::Util => Self::Sensitive,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubActionCategory {
    Chat,
    Moderation,
    ChannelPoints,
    PollsPredictions,
    Globals,
    Logic,
    Delay,
    Scripts,
    Files,
    Integration,
    Audio,
    Tts,
    Http,
    Server,
    Overlay,
    Util,
}
