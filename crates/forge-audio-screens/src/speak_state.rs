use std::collections::HashMap;
use std::sync::Arc;

use forge_speak_queue::{QueuedOrderEntry, RequestId, SpeakEvent};
use forge_types::UserText;

#[derive(Clone)]
pub(crate) struct NowSpeaking {
    request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) engine_id: String,
    pub(crate) voice_id: String,
    pub(crate) text: String,
    pub(crate) elapsed_secs: u32,
    pub(crate) total_secs: u32,
}

#[derive(Clone)]
pub(crate) struct QueueItem {
    pub(crate) request_id: RequestId,
    pub(crate) viewer_name: String,
    pub(crate) engine_voice: String,
    pub(crate) text: String,
    pub(crate) duration_secs: u32,
    pub(crate) is_high_priority: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SessionStats {
    pub(crate) spoken: u32,
    pub(crate) skipped: u32,
    pub(crate) filtered: u32,
}

fn replace_flag(flag: &mut bool, value: bool) -> bool {
    let changed = *flag != value;
    *flag = value;
    changed
}

#[derive(Default)]
pub struct SpeakState {
    manual_paused: bool,
    gate_held: bool,
    now_speaking: Option<Arc<NowSpeaking>>,
    queue: Arc<Vec<QueueItem>>,
    stats: SessionStats,
    last_drop: Option<UserText>,
    voice_catalog_revision: u64,
    replay_ready: bool,
}

impl SpeakState {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn voice_catalog_revision(&self) -> u64 {
        self.voice_catalog_revision
    }

    pub(crate) fn replay_ready(&self) -> bool {
        self.replay_ready
    }

    pub(crate) fn last_drop(&self) -> Option<&UserText> {
        self.last_drop.as_ref()
    }

    pub fn apply_event(&mut self, event: SpeakEvent) -> bool {
        match event {
            SpeakEvent::Enqueued {
                request_id,
                viewer_name,
                text,
                is_high_priority,
                voice_preview,
                estimated_secs,
                ..
            } => {
                let item = QueueItem {
                    request_id,
                    viewer_name,
                    engine_voice: voice_preview,
                    text,
                    duration_secs: estimated_secs,
                    is_high_priority,
                };
                self.upsert_queued(item);
                true
            }
            SpeakEvent::Started {
                request_id,
                voice_id,
                engine_id,
                viewer_name,
                text,
                duration_secs,
            } => {
                self.last_drop = None;
                self.now_speaking = Some(Arc::new(NowSpeaking {
                    request_id,
                    viewer_name,
                    engine_id: engine_id.map(|id| id.0).unwrap_or_default(),
                    voice_id: voice_id.map(|id| id.0).unwrap_or_default(),
                    text,
                    elapsed_secs: 0,
                    total_secs: duration_secs,
                }));
                true
            }
            SpeakEvent::Progress {
                request_id,
                elapsed_secs,
            } => match self.now_speaking.as_mut() {
                Some(ns) if ns.request_id == request_id => {
                    Arc::make_mut(ns).elapsed_secs = elapsed_secs;
                    true
                }
                _ => false,
            },
            SpeakEvent::Finished { .. } => {
                self.now_speaking = None;
                self.stats.spoken = self.stats.spoken.saturating_add(1);
                true
            }
            SpeakEvent::Failed { message, .. } => {
                self.now_speaking = None;
                self.last_drop = Some(message.into());
                true
            }
            SpeakEvent::Skipped { message, .. } => {
                self.now_speaking = None;
                self.stats.skipped = self.stats.skipped.saturating_add(1);
                self.last_drop = Some(message.into());
                true
            }
            SpeakEvent::Removed { .. } => false,
            SpeakEvent::Rejected { .. } => {
                self.stats.filtered = self.stats.filtered.saturating_add(1);
                true
            }
            SpeakEvent::QueueChanged { order, .. } => self.reseat_queue(&order),
            SpeakEvent::Paused => replace_flag(&mut self.manual_paused, true),
            SpeakEvent::Resumed => replace_flag(&mut self.manual_paused, false),
            SpeakEvent::VoiceGateHeld => replace_flag(&mut self.gate_held, true),
            SpeakEvent::VoiceGateReleased => replace_flag(&mut self.gate_held, false),
            SpeakEvent::Cleared => {
                self.now_speaking = None;
                true
            }
            SpeakEvent::VoiceCatalogChanged => {
                self.voice_catalog_revision = self.voice_catalog_revision.wrapping_add(1);
                true
            }
            SpeakEvent::ReplayReady => replace_flag(&mut self.replay_ready, true),
        }
    }

    fn upsert_queued(&mut self, item: QueueItem) {
        let queue = Arc::make_mut(&mut self.queue);
        match queue
            .iter_mut()
            .find(|queued| queued.request_id == item.request_id)
        {
            Some(queued) => *queued = item,
            None => queue.push(item),
        }
    }

    fn reseat_queue(&mut self, order: &[QueuedOrderEntry]) -> bool {
        let by_id: HashMap<&RequestId, &QueueItem> = self
            .queue
            .iter()
            .map(|item| (&item.request_id, item))
            .collect();
        let reseated: Vec<QueueItem> = order
            .iter()
            .filter_map(|entry| {
                by_id.get(&entry.request_id).map(|&item| QueueItem {
                    is_high_priority: entry.is_high_priority,
                    ..item.clone()
                })
            })
            .collect();

        let changed = reseated.len() != self.queue.len()
            || reseated.iter().zip(self.queue.iter()).any(|(new, old)| {
                new.request_id != old.request_id || new.is_high_priority != old.is_high_priority
            });
        if changed {
            self.queue = Arc::new(reseated);
        }
        changed
    }

    pub(crate) fn set_manual_paused(&mut self, paused: bool) {
        self.manual_paused = paused;
    }

    pub(crate) fn clear_all(&mut self) {
        self.now_speaking = None;
        self.queue = Arc::default();
    }

    pub(crate) fn manual_paused(&self) -> bool {
        self.manual_paused
    }

    pub(crate) fn gate_held(&self) -> bool {
        self.gate_held
    }

    pub(crate) fn now_speaking_snapshot(&self) -> Option<Arc<NowSpeaking>> {
        self.now_speaking.clone()
    }

    pub(crate) fn queue_snapshot(&self) -> Arc<Vec<QueueItem>> {
        Arc::clone(&self.queue)
    }

    pub(crate) fn stats_snapshot(&self) -> SessionStats {
        self.stats
    }
}
