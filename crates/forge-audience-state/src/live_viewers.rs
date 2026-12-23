use forge_types::{PlatformId, RecoverMutex};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use forge_net::TaskOwner;
use forge_platform_core::{LiveViewerSource, ViewerReport};
use futures_core::Stream;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::WatchStream;

const COMMAND_CHANNEL_CAP: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveViewerCount {
    Reporting(u64),
    Empty,
}

pub(crate) type LivePlatforms = BTreeSet<PlatformId>;

enum AggregatorCommand {
    Attach {
        generation: u64,
        platform: PlatformId,
    },
    Report {
        generation: u64,
        platform: PlatformId,
        report: ViewerReport,
    },
    Detach {
        generation: u64,
        platform: PlatformId,
    },
}

#[derive(Clone)]
pub struct LiveViewerAggregatorHandle {
    commands: mpsc::Sender<AggregatorCommand>,
    output: watch::Receiver<LiveViewerCount>,
    live_platforms: watch::Receiver<LivePlatforms>,
    next_generation: Arc<AtomicU64>,
    forwarders: Arc<Mutex<BTreeMap<PlatformId, AbortHandle>>>,
    runtime: Handle,
    tasks: TaskOwner,
}

impl LiveViewerAggregatorHandle {
    pub fn register(&self, platform: PlatformId, source: Box<dyn LiveViewerSource>) {
        let mut forwarders = self.lock_forwarders();
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let commands = self.commands.clone();
        let forwarder = self
            .tasks
            .spawn_until_stopped_on(&self.runtime, async move {
                if commands
                    .send(AggregatorCommand::Attach {
                        generation,
                        platform,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
                let mut stream = source.viewer_reports();
                while let Some(report) = stream.next().await {
                    if commands
                        .send(AggregatorCommand::Report {
                            generation,
                            platform,
                            report,
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "a stopped aggregator has nothing left to detach"
                )]
                let _ = commands
                    .send(AggregatorCommand::Detach {
                        generation,
                        platform,
                    })
                    .await;
            });
        if let Some(previous) = forwarders.insert(platform, forwarder) {
            previous.abort();
        }
    }

    pub fn unregister(&self, platform: PlatformId) {
        if let Some(previous) = self.lock_forwarders().remove(&platform) {
            previous.abort();
        }
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let commands = self.commands.clone();
        self.tasks
            .spawn_until_stopped_on(&self.runtime, async move {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "a stopped aggregator has nothing left to detach"
                )]
                let _ = commands
                    .send(AggregatorCommand::Detach {
                        generation,
                        platform,
                    })
                    .await;
            });
    }

    pub fn subscribe(&self) -> impl Stream<Item = LiveViewerCount> + Send + 'static {
        WatchStream::new(self.output.clone())
    }

    pub(crate) fn live_platforms(&self) -> watch::Receiver<LivePlatforms> {
        self.live_platforms.clone()
    }

    fn lock_forwarders(&self) -> std::sync::MutexGuard<'_, BTreeMap<PlatformId, AbortHandle>> {
        self.forwarders.lock_recover()
    }
}

pub fn spawn_live_viewer_aggregator(tasks: &TaskOwner) -> LiveViewerAggregatorHandle {
    let (command_tx, command_rx) = mpsc::channel(COMMAND_CHANNEL_CAP);
    let (output_tx, output_rx) = watch::channel(LiveViewerCount::Empty);
    let (platforms_tx, platforms_rx) = watch::channel(LivePlatforms::new());
    tasks.spawn_until_stopped(aggregate(command_rx, output_tx, platforms_tx));
    LiveViewerAggregatorHandle {
        commands: command_tx,
        output: output_rx,
        live_platforms: platforms_rx,
        next_generation: Arc::new(AtomicU64::new(0)),
        forwarders: Arc::new(Mutex::new(BTreeMap::new())),
        runtime: Handle::current(),
        tasks: tasks.clone(),
    }
}

#[derive(Default)]
struct PlatformSlots {
    generations: BTreeMap<PlatformId, u64>,
    counts: BTreeMap<PlatformId, u64>,
}

impl PlatformSlots {
    fn claim(&mut self, platform: PlatformId, generation: u64) -> bool {
        match self.generations.get(&platform) {
            Some(current) if generation < *current => false,
            _ => {
                self.generations.insert(platform, generation);
                true
            }
        }
    }

    fn apply(&mut self, command: AggregatorCommand) {
        match command {
            AggregatorCommand::Report {
                generation,
                platform,
                report: ViewerReport::Live { count },
            } => {
                if self.claim(platform, generation) {
                    self.counts.insert(platform, count);
                }
            }
            AggregatorCommand::Attach {
                generation,
                platform,
            }
            | AggregatorCommand::Detach {
                generation,
                platform,
            }
            | AggregatorCommand::Report {
                generation,
                platform,
                report: ViewerReport::Absent,
            } => {
                if self.claim(platform, generation) {
                    self.counts.remove(&platform);
                }
            }
        }
    }

    fn total(&self) -> LiveViewerCount {
        if self.counts.is_empty() {
            LiveViewerCount::Empty
        } else {
            LiveViewerCount::Reporting(self.counts.values().copied().fold(0, u64::saturating_add))
        }
    }

    fn live_platforms(&self) -> LivePlatforms {
        self.counts.keys().copied().collect()
    }
}

async fn aggregate(
    mut commands: mpsc::Receiver<AggregatorCommand>,
    output: watch::Sender<LiveViewerCount>,
    live_platforms: watch::Sender<LivePlatforms>,
) {
    let mut slots = PlatformSlots::default();
    while let Some(command) = commands.recv().await {
        slots.apply(command);
        let next = slots.total();
        output.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
        let next_platforms = slots.live_platforms();
        live_platforms.send_if_modified(|current| {
            if *current == next_platforms {
                false
            } else {
                *current = next_platforms;
                true
            }
        });
    }
}
