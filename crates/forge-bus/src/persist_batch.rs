use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use forge_events::Event;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::bus_tunables::BusTunables;
use crate::delivery::CriticalSubscription;

pub const BATCH_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
pub struct BatchPolicy {
    max_rows: usize,
    linger: Duration,
}

impl BatchPolicy {
    pub(crate) fn from_config(config: &BusTunables) -> Self {
        Self {
            max_rows: config.persist_batch_max_rows.max(1),
            linger: Duration::from_millis(config.persist_batch_linger_ms),
        }
    }
}

pub trait BatchIntake: Send {
    type Item: Send;

    fn recv(&mut self) -> impl Future<Output = Option<Self::Item>> + Send;

    fn try_recv(&mut self) -> Option<Self::Item>;
}

pub trait BatchSink: Send {
    type Item: Send;

    fn flush(&mut self, batch: &mut Vec<Self::Item>) -> impl Future<Output = ()> + Send;

    fn abandon(&mut self, rows: u64) -> u64 {
        rows
    }
}

pub struct BarrierAck(pub(crate) oneshot::Sender<()>);

pub enum TicketInterruption {
    Stop,
    Barrier(BarrierAck),
}

pub struct FlushTicket {
    stop: watch::Receiver<bool>,
    abandon: watch::Receiver<bool>,
    abandoned_rows: Arc<AtomicU64>,
    barriers: mpsc::UnboundedReceiver<BarrierAck>,
    done: oneshot::Sender<()>,
}

impl FlushTicket {
    pub(crate) fn new(stop: watch::Receiver<bool>, done: oneshot::Sender<()>) -> Self {
        Self {
            stop,
            abandon: watch::channel(false).1,
            abandoned_rows: Arc::new(AtomicU64::new(0)),
            barriers: mpsc::unbounded_channel().1,
            done,
        }
    }

    pub(crate) fn answering(self, barriers: mpsc::UnboundedReceiver<BarrierAck>) -> Self {
        Self { barriers, ..self }
    }

    pub(crate) fn abandonable(
        self,
        abandon: watch::Receiver<bool>,
        abandoned_rows: Arc<AtomicU64>,
    ) -> Self {
        Self {
            abandon,
            abandoned_rows,
            ..self
        }
    }

    pub async fn stopping(&mut self) {
        stop_requested(&mut self.stop).await;
    }

    pub async fn interruption(&mut self) -> TicketInterruption {
        tokio::select! {
            biased;
            () = stop_requested(&mut self.stop) => TicketInterruption::Stop,
            ack = next_barrier(&mut self.barriers) => TicketInterruption::Barrier(ack),
        }
    }

    pub async fn abandoning(&mut self) {
        if self
            .abandon
            .wait_for(|abandoning| *abandoning)
            .await
            .is_err()
        {
            std::future::pending::<()>().await;
        }
    }

    pub fn finish(self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the caller may stop waiting for the flush"
        )]
        let _ = self.done.send(());
    }
}

async fn stop_requested(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stopping| *stopping).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn next_barrier(barriers: &mut mpsc::UnboundedReceiver<BarrierAck>) -> BarrierAck {
    match barriers.recv().await {
        Some(ack) => ack,
        None => std::future::pending().await,
    }
}

pub fn acknowledge(ack: BarrierAck) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the barrier caller may stop waiting"
    )]
    let _ = ack.0.send(());
}

impl BatchIntake for CriticalSubscription {
    type Item = Arc<Event>;

    async fn recv(&mut self) -> Option<Arc<Event>> {
        CriticalSubscription::recv(self).await
    }

    fn try_recv(&mut self) -> Option<Arc<Event>> {
        CriticalSubscription::try_recv(self)
    }
}

impl<T: Send> BatchIntake for mpsc::Receiver<T> {
    type Item = T;

    async fn recv(&mut self) -> Option<T> {
        mpsc::Receiver::recv(self).await
    }

    fn try_recv(&mut self) -> Option<T> {
        mpsc::Receiver::try_recv(self).ok()
    }
}

pub struct MappedEvents<F> {
    subscription: CriticalSubscription,
    map: F,
}

impl<F> MappedEvents<F> {
    pub fn new(subscription: CriticalSubscription, map: F) -> Self {
        Self { subscription, map }
    }
}

impl<T, F> BatchIntake for MappedEvents<F>
where
    T: Send,
    F: FnMut(&Event) -> Option<T> + Send,
{
    type Item = T;

    async fn recv(&mut self) -> Option<T> {
        loop {
            let event = self.subscription.recv().await?;
            if let Some(item) = (self.map)(&event) {
                return Some(item);
            }
        }
    }

    fn try_recv(&mut self) -> Option<T> {
        loop {
            let event = self.subscription.try_recv()?;
            if let Some(item) = (self.map)(&event) {
                return Some(item);
            }
        }
    }
}

enum Wakeup<T> {
    Stop,
    Barrier(BarrierAck),
    Item(Option<T>),
}

pub async fn run_batched<I, S>(mut intake: I, mut sink: S, policy: BatchPolicy, ticket: FlushTicket)
where
    I: BatchIntake,
    S: BatchSink<Item = I::Item>,
{
    let FlushTicket {
        mut stop,
        mut abandon,
        abandoned_rows,
        mut barriers,
        done,
    } = ticket;
    let mut batch = Vec::with_capacity(policy.max_rows);
    let mut committed = true;
    while committed {
        let next = tokio::select! {
            biased;
            _ = stop.wait_for(|stopping| *stopping) => Wakeup::Stop,
            ack = next_barrier(&mut barriers) => Wakeup::Barrier(ack),
            item = intake.recv() => Wakeup::Item(item),
        };
        let first = match next {
            Wakeup::Stop | Wakeup::Item(None) => break,
            Wakeup::Barrier(ack) => {
                committed = drain_queued(
                    &mut intake,
                    &mut sink,
                    &mut batch,
                    policy.max_rows,
                    &mut abandon,
                )
                .await;
                acknowledge(ack);
                continue;
            }
            Wakeup::Item(Some(first)) => first,
        };
        batch.push(first);
        top_up(&mut intake, &mut batch, policy.max_rows);
        if batch.len() < policy.max_rows && !policy.linger.is_zero() {
            linger(&mut intake, &mut batch, policy, &mut stop).await;
        }
        committed = flush_unless_abandoned(&mut sink, &mut batch, &mut abandon).await;
    }
    if committed {
        committed = drain_queued(
            &mut intake,
            &mut sink,
            &mut batch,
            policy.max_rows,
            &mut abandon,
        )
        .await;
    }
    if !committed {
        let mut rows = u64::try_from(batch.len()).unwrap_or(u64::MAX);
        batch.clear();
        while intake.try_recv().is_some() {
            rows += 1;
        }
        abandoned_rows.fetch_add(sink.abandon(rows), Ordering::Relaxed);
    }
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the caller may stop waiting for the flush"
    )]
    let _ = done.send(());
}

async fn drain_queued<I, S>(
    intake: &mut I,
    sink: &mut S,
    batch: &mut Vec<I::Item>,
    max_rows: usize,
    abandon: &mut watch::Receiver<bool>,
) -> bool
where
    I: BatchIntake,
    S: BatchSink<Item = I::Item>,
{
    loop {
        top_up(intake, batch, max_rows);
        if batch.is_empty() {
            return true;
        }
        if !flush_unless_abandoned(sink, batch, abandon).await {
            return false;
        }
    }
}

async fn flush_unless_abandoned<S: BatchSink>(
    sink: &mut S,
    batch: &mut Vec<S::Item>,
    abandon: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        biased;
        Ok(_) = abandon.wait_for(|abandoning| *abandoning) => false,
        () = sink.flush(batch) => true,
    }
}

fn top_up<I: BatchIntake>(intake: &mut I, batch: &mut Vec<I::Item>, max_rows: usize) {
    while batch.len() < max_rows {
        match intake.try_recv() {
            Some(item) => batch.push(item),
            None => return,
        }
    }
}

async fn linger<I: BatchIntake>(
    intake: &mut I,
    batch: &mut Vec<I::Item>,
    policy: BatchPolicy,
    stop: &mut watch::Receiver<bool>,
) {
    let deadline = Instant::now() + policy.linger;
    while batch.len() < policy.max_rows {
        tokio::select! {
            biased;
            _ = stop.wait_for(|stopping| *stopping) => return,
            () = tokio::time::sleep_until(deadline) => return,
            item = intake.recv() => match item {
                Some(item) => {
                    batch.push(item);
                    top_up(intake, batch, policy.max_rows);
                }
                None => return,
            },
        }
    }
}
