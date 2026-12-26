use forge_events::Event;
use forge_platform_core::{BanDuration, RestrictionChange, RestrictionTerm, UnbanAbility};
use forge_registry::EventRole;
use forge_types::{DataOrigin, PlatformId};

use super::book::Restriction;
use crate::event_categories::EventCategories;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RestrictionSignal {
    Set {
        platform: PlatformId,
        viewer_id: String,
        restriction: Restriction,
    },
    Reread {
        platform: PlatformId,
        viewer_id: String,
    },
}

pub(crate) fn restriction_signals(
    events: &[Event],
    catalog: &EventCategories,
) -> Vec<RestrictionSignal> {
    events
        .iter()
        .filter_map(|event| restriction_signal(event, catalog))
        .collect()
}

pub(crate) fn restriction_platform(event: &Event, catalog: &EventCategories) -> Option<PlatformId> {
    if catalog.role_of(event) != Some(EventRole::RestrictionChange) {
        return None;
    }
    match event.data_origin {
        DataOrigin::Platform(platform) => Some(platform),
        DataOrigin::Local | DataOrigin::Unattributed => None,
    }
}

fn restriction_signal(event: &Event, catalog: &EventCategories) -> Option<RestrictionSignal> {
    let platform = restriction_platform(event, catalog)?;
    let RestrictionChange { viewer_id, term } = RestrictionChange::read(&event.payload)?;
    let restricted = |duration| Restriction::Restricted {
        duration,
        unban: UnbanAbility::Allowed,
    };
    let restriction = match term {
        RestrictionTerm::Lifted => Restriction::Clear,
        RestrictionTerm::Until { ends_at } => restricted(BanDuration::Until(ends_at)),
        RestrictionTerm::Permanent => restricted(BanDuration::Permanent),
        RestrictionTerm::Unknown => {
            return Some(RestrictionSignal::Reread {
                platform,
                viewer_id,
            });
        }
    };
    Some(RestrictionSignal::Set {
        platform,
        viewer_id,
        restriction,
    })
}
