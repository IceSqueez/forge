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
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn roster_lists_every_producer() {
        let producers = [
            forge_engine::ENGINE_MESSAGES,
            SPEECH_MESSAGES,
            OVERLAY_DELIVERY_MESSAGES,
            STEP_MESSAGES,
            DONATION_MESSAGES,
        ];

        let listed: BTreeSet<&str> = CORE_MESSAGE_CATALOGS
            .iter()
            .map(|catalog| catalog.namespace)
            .collect();

        assert_eq!(
            listed,
            producers.iter().map(|catalog| catalog.namespace).collect()
        );
    }
}
