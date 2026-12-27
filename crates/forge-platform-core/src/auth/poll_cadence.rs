use std::time::Duration;

use tokio::sync::watch;

#[derive(Debug)]
pub struct PollCadenceSource(watch::Sender<Duration>);

impl PollCadenceSource {
    pub fn new(interval: Duration) -> Self {
        Self(watch::Sender::new(interval))
    }

    pub fn current(&self) -> Duration {
        *self.0.borrow()
    }

    pub fn set(&self, interval: Duration) {
        self.0.send_replace(interval);
    }

    pub fn follow(&self) -> PollCadence {
        PollCadence(self.0.subscribe())
    }
}

#[derive(Debug, Clone)]
pub struct PollCadence(watch::Receiver<Duration>);

impl PollCadence {
    pub fn fixed(interval: Duration) -> Self {
        Self(watch::channel(interval).1)
    }

    pub fn current(&self) -> Duration {
        *self.0.borrow()
    }

    pub async fn changed(&mut self) -> Option<Duration> {
        self.0.changed().await.ok()?;
        Some(*self.0.borrow_and_update())
    }
}
