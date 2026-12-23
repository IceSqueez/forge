use forge_types::{ChatViewer, PlatformId, RecoverMutex};
use std::collections::HashSet;
use std::sync::Mutex;

use forge_events::Event;
use forge_storage::{StorageError, ViewerRepo};

use forge_bus::EventStamp;

pub struct FirstChatLedger {
    seen: Mutex<HashSet<(PlatformId, String)>>,
}

impl FirstChatLedger {
    pub async fn load(repo: &dyn ViewerRepo) -> Result<Self, StorageError> {
        let seen = repo
            .list()
            .await?
            .into_iter()
            .map(|viewer| (viewer.platform, viewer.viewer_id))
            .collect();
        Ok(Self {
            seen: Mutex::new(seen),
        })
    }
}

impl EventStamp for FirstChatLedger {
    fn stamp(&self, event: &mut Event) {
        if event.replay {
            return;
        }
        let Some(platform) = event.source.to_platform_id() else {
            return;
        };
        let Some(mut viewer) = ChatViewer::read(&event.payload) else {
            return;
        };
        let first = self
            .seen
            .lock_recover()
            .insert((platform, viewer.id.clone()));
        if viewer.first_message != first {
            viewer.first_message = first;
            viewer.attach(&mut event.payload);
        }
    }
}
