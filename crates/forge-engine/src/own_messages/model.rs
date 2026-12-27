use std::collections::HashMap;
use std::time::Instant;

use forge_events::ChatReceiveHealth;
use forge_platform_core::ChatEchoBounds;
use forge_types::{EventId, PlatformId};

use super::facts::{DispatchFact, LineVerdict, ObservedLine, OutcomeFact};
use super::platform_echoes::PlatformEchoes;

pub(crate) type EchoBoundsOf = fn(PlatformId) -> ChatEchoBounds;

pub(crate) struct OwnMessageModel {
    bounds_of: EchoBoundsOf,
    platforms: HashMap<PlatformId, PlatformEchoes>,
}

impl OwnMessageModel {
    pub(crate) fn new(bounds_of: EchoBoundsOf) -> Self {
        Self {
            bounds_of,
            platforms: HashMap::new(),
        }
    }

    pub(crate) fn dispatched(&mut self, platform: PlatformId, dispatch: DispatchFact, at: Instant) {
        self.platform(platform).dispatched(dispatch, at);
    }

    pub(crate) fn settled(
        &mut self,
        platform: PlatformId,
        send: EventId,
        outcome: OutcomeFact,
        at: Instant,
    ) {
        self.platform(platform).settled(send, outcome, at);
    }

    pub(crate) fn receive_health(
        &mut self,
        platform: PlatformId,
        health: ChatReceiveHealth,
        at: Instant,
    ) {
        self.platform(platform).receive_health(health, at);
    }

    pub(crate) fn judge(
        &mut self,
        platform: PlatformId,
        line: &ObservedLine<'_>,
        at: Instant,
    ) -> LineVerdict {
        self.platform(platform).judge(line, at)
    }

    fn platform(&mut self, platform: PlatformId) -> &mut PlatformEchoes {
        let bounds_of = self.bounds_of;
        self.platforms
            .entry(platform)
            .or_insert_with(|| PlatformEchoes::cold(bounds_of(platform)))
    }
}
