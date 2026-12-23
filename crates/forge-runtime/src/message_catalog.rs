use forge_types::MessageCatalog;

use crate::donations::donation_messages::DONATION_MESSAGES;
use crate::overlays::overlay_messages::OVERLAY_DELIVERY_MESSAGES;
use crate::speech::speech_messages::SPEECH_MESSAGES;
use crate::sub_action_runners::step_messages::STEP_MESSAGES;

pub const CORE_MESSAGE_CATALOGS: &[MessageCatalog] = &[
    forge_engine::ENGINE_MESSAGES,
    SPEECH_MESSAGES,
    OVERLAY_DELIVERY_MESSAGES,
    STEP_MESSAGES,
    DONATION_MESSAGES,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_core_producer_catalog_is_on_the_roster() {
        for producer in [
            forge_engine::ENGINE_MESSAGES,
            SPEECH_MESSAGES,
            OVERLAY_DELIVERY_MESSAGES,
            STEP_MESSAGES,
            DONATION_MESSAGES,
        ] {
            assert!(
                CORE_MESSAGE_CATALOGS
                    .iter()
                    .any(|listed| listed.codes == producer.codes),
                "{:?} missing from the roster",
                producer.codes.first()
            );
        }
    }
}
