use forge_types::MessageCatalog;

use crate::donations::donation_messages::DONATION_MESSAGES;
use forge_overlay_delivery::OVERLAY_DELIVERY_MESSAGES;
use forge_speech_dispatch::SPEECH_MESSAGES;
use forge_steps::STEP_MESSAGES;

pub const CORE_MESSAGE_CATALOGS: &[MessageCatalog] = &[
    forge_engine::ENGINE_MESSAGES,
    SPEECH_MESSAGES,
    OVERLAY_DELIVERY_MESSAGES,
    STEP_MESSAGES,
    DONATION_MESSAGES,
];

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::engine(forge_engine::ENGINE_MESSAGES)]
    #[case::speech(SPEECH_MESSAGES)]
    #[case::overlay_delivery(OVERLAY_DELIVERY_MESSAGES)]
    #[case::step(STEP_MESSAGES)]
    #[case::donation(DONATION_MESSAGES)]
    fn roster_lists_producer(#[case] producer: MessageCatalog) {
        assert!(
            CORE_MESSAGE_CATALOGS
                .iter()
                .any(|listed| listed.codes == producer.codes)
        );
    }
}
