use forge_types::RecoverMutex;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_net::TaskOwner;
use forge_overlay::silent_reveal_content;
use forge_registry::CancelSignal;
use forge_storage::OverlayId;
use tokio::sync::{oneshot, watch};
use tokio::task::{JoinError, JoinHandle};
use tokio::time::Instant;

use forge_types::MessageRef;

use crate::overlays::overlay_service::{OverlayDelivery, OverlayFrameSink, content_json};
use crate::overlays::show_media_holds::ShowMediaLease;
use crate::speech::speak_dispatcher::{ShowSpeaker, ShowSpeech, SpeechStartSignal};

pub const SHOW_QUEUE_CAPACITY: usize = 1000;

pub const SHOW_CEILING: Duration = Duration::from_secs(120);

pub const SHOW_SPEECH_START_WAIT: Duration = Duration::from_secs(10);

const SHOW_SPEECH_CANCEL_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowEnd {
    Shown(OverlayDelivery),
    Cleared,
    Withdrawn,
}

#[derive(Debug)]
pub struct ShowTicket(oneshot::Receiver<ShowEnd>);

impl ShowTicket {
    pub async fn finished(self) -> ShowEnd {
        self.0.await.unwrap_or(ShowEnd::Withdrawn)
    }
}

pub(crate) struct Show {
    pub(crate) content: serde_json::Value,
    pub(crate) duration_ms: Option<u64>,
    pub(crate) window: Duration,
    pub(crate) exit_tail: Duration,
    pub(crate) speech: Option<ShowSpeech>,
    pub(crate) media: Option<ShowMediaLease>,
}

pub(crate) struct QueueFull;

type Depths = HashMap<OverlayId, usize>;

pub struct ShowDepthWatch {
    depths: watch::Receiver<Depths>,
    id: OverlayId,
    last: usize,
}

impl ShowDepthWatch {
    pub fn depth(&self) -> usize {
        self.last
    }

    pub async fn changed(&mut self) -> Option<usize> {
        loop {
            self.depths.changed().await.ok()?;
            let depth = depth_in(&self.depths.borrow_and_update(), &self.id);
            if depth != self.last {
                self.last = depth;
                return Some(depth);
            }
        }
    }
}

fn depth_in(depths: &Depths, id: &OverlayId) -> usize {
    depths.get(id).copied().unwrap_or(0)
}

async fn release_cancelled_speech(id: &OverlayId, mut spoken: JoinHandle<Result<(), MessageRef>>) {
    match tokio::time::timeout(SHOW_SPEECH_CANCEL_GRACE, &mut spoken).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::warn!(overlay = %id, %error, "show speech task ended abnormally");
        }
        Err(_) => {
            spoken.abort();
            tracing::warn!(overlay = %id, "show speech ignored its cancel and was aborted");
        }
    }
}

enum SpeechOpening {
    Started,
    Ended(Result<Result<(), MessageRef>, JoinError>),
    TooLate,
}

struct Pending {
    show: Show,
    done: oneshot::Sender<ShowEnd>,
}

#[derive(Default)]
struct Lane {
    pending: VecDeque<Pending>,
    running: bool,
}

pub(crate) struct ShowSequencer {
    frames: Arc<dyn OverlayFrameSink>,
    speaker: Option<Arc<dyn ShowSpeaker>>,
    lanes: Mutex<HashMap<OverlayId, Lane>>,
    depths: watch::Sender<Depths>,
    tasks: TaskOwner,
}

impl ShowSequencer {
    pub(crate) fn new(
        frames: Arc<dyn OverlayFrameSink>,
        speaker: Option<Arc<dyn ShowSpeaker>>,
        tasks: TaskOwner,
    ) -> Self {
        Self {
            frames,
            speaker,
            lanes: Mutex::default(),
            depths: watch::Sender::new(Depths::new()),
            tasks,
        }
    }

    pub(crate) fn watch_depth(&self, id: &OverlayId) -> ShowDepthWatch {
        let depths = self.depths.subscribe();
        let last = depth_in(&depths.borrow(), id);
        ShowDepthWatch {
            depths,
            id: id.clone(),
            last,
        }
    }

    fn publish_depth(&self, id: &OverlayId, depth: usize) {
        self.depths.send_if_modified(|depths| {
            let previous = if depth == 0 {
                depths.remove(id)
            } else {
                depths.insert(id.clone(), depth)
            };
            previous.unwrap_or(0) != depth
        });
    }

    pub(crate) fn enqueue(
        self: &Arc<Self>,
        id: &OverlayId,
        show: Show,
    ) -> Result<ShowTicket, QueueFull> {
        let (done, ticket) = oneshot::channel();
        let start_presenter = {
            let mut lanes = self.lanes.lock_recover();
            let lane = lanes.entry(id.clone()).or_default();
            if lane.pending.len() >= SHOW_QUEUE_CAPACITY {
                return Err(QueueFull);
            }
            lane.pending.push_back(Pending { show, done });
            self.publish_depth(id, lane.pending.len());
            !std::mem::replace(&mut lane.running, true)
        };
        if start_presenter {
            self.tasks
                .spawn_until_stopped(Arc::clone(self).present_all(id.clone()));
        }
        Ok(ShowTicket(ticket))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn depth(&self, id: &OverlayId) -> usize {
        self.lanes
            .lock_recover()
            .get(id)
            .map_or(0, |lane| lane.pending.len())
    }

    pub(crate) fn drop_pending(&self, id: &OverlayId, end: ShowEnd) -> usize {
        let dropped: Vec<Pending> = {
            let mut lanes = self.lanes.lock_recover();
            let drained: Vec<Pending> = lanes
                .get_mut(id)
                .map(|lane| lane.pending.drain(..).collect())
                .unwrap_or_default();
            self.publish_depth(id, 0);
            drained
        };
        let count = dropped.len();
        for pending in dropped {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the requester may stop waiting for the reply"
            )]
            let _ = pending.done.send(end);
        }
        count
    }

    async fn present_all(self: Arc<Self>, id: OverlayId) {
        while let Some(mut next) = self.next(&id) {
            let delivery = self.present(&id, &next.show).await;
            let ceiling = Instant::now() + SHOW_CEILING;
            let exit_tail = next.show.exit_tail;
            let media = next.show.media.take();
            self.hold(&id, next.show, ceiling).await;
            tokio::time::sleep_until((Instant::now() + exit_tail).min(ceiling)).await;
            drop(media);
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the requester may stop waiting for the reply"
            )]
            let _ = next.done.send(ShowEnd::Shown(delivery));
        }
    }

    async fn hold(&self, id: &OverlayId, show: Show, ceiling: Instant) {
        let window = show.window.min(SHOW_CEILING);
        let (Some(speaker), Some(speech)) = (self.speaker.clone(), show.speech) else {
            tokio::time::sleep_until((Instant::now() + window).min(ceiling)).await;
            return;
        };
        let token = speech.show.clone();
        let cancel = CancelSignal::new();
        let started = SpeechStartSignal::new();
        let mut spoken = tokio::spawn({
            let cancel = cancel.clone();
            let started = started.clone();
            async move { speaker.speak_for_show(speech, cancel, started).await }
        });
        let opening = tokio::select! {
            biased;
            () = started.started() => SpeechOpening::Started,
            outcome = &mut spoken => SpeechOpening::Ended(outcome),
            () = tokio::time::sleep(SHOW_SPEECH_START_WAIT) => SpeechOpening::TooLate,
        };
        match opening {
            SpeechOpening::Started => {
                hold_with_speech(id, window, ceiling, cancel, spoken).await;
            }
            SpeechOpening::Ended(outcome) => {
                if let Some(reason) = unspoken_reason(outcome) {
                    tracing::info!(
                        overlay = %id,
                        reason = %reason,
                        "show speech never played; the show was shown without it"
                    );
                }
                self.show_silently(id, &token, window, ceiling).await;
            }
            SpeechOpening::TooLate => {
                cancel.cancel();
                release_cancelled_speech(id, spoken).await;
                tracing::info!(
                    overlay = %id,
                    wait_secs = SHOW_SPEECH_START_WAIT.as_secs(),
                    "show speech did not begin in time, so it was withdrawn and the show was shown without it"
                );
                self.show_silently(id, &token, window, ceiling).await;
            }
        }
    }

    async fn show_silently(&self, id: &OverlayId, show: &str, window: Duration, ceiling: Instant) {
        self.frames
            .deliver_content(id, content_json(&silent_reveal_content(show)), None)
            .await;
        tokio::time::sleep_until((Instant::now() + window).min(ceiling)).await;
    }

    async fn present(&self, id: &OverlayId, show: &Show) -> OverlayDelivery {
        self.frames
            .deliver_content(id, show.content.clone(), show.duration_ms)
            .await
            .outcome()
    }

    fn next(&self, id: &OverlayId) -> Option<Pending> {
        let mut lanes = self.lanes.lock_recover();
        let lane = lanes.get_mut(id)?;
        let next = lane.pending.pop_front();
        let depth = lane.pending.len();
        if next.is_none() {
            lanes.remove(id);
        }
        self.publish_depth(id, depth);
        next
    }
}

async fn hold_with_speech(
    id: &OverlayId,
    window: Duration,
    ceiling: Instant,
    cancel: CancelSignal,
    mut spoken: JoinHandle<Result<(), MessageRef>>,
) {
    let held = async {
        tokio::time::sleep(window).await;
        (&mut spoken).await
    };
    match tokio::time::timeout_at(ceiling, held).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(e))) => tracing::info!(
            overlay = %id,
            reason = %e.code(),
            "show speech did not play in full; the show kept its display window"
        ),
        Ok(Err(e)) => {
            tracing::warn!(overlay = %id, error = %e, "show speech task ended abnormally")
        }
        Err(_) => {
            cancel.cancel();
            release_cancelled_speech(id, spoken).await;
            tracing::info!(
                overlay = %id,
                ceiling_secs = SHOW_CEILING.as_secs(),
                "show speech ran past the show ceiling and was ended with the show"
            );
        }
    }
}

fn unspoken_reason(outcome: Result<Result<(), MessageRef>, JoinError>) -> Option<String> {
    match outcome {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(e.code().to_string()),
        Err(e) => Some(e.to_string()),
    }
}
