use forge_types::{ClipCapability, RecoverMutex, Secret};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Bytes;
use forge_storage::OverlayId;
use tokio::sync::{Notify, oneshot};
use tokio::time::Instant;

use crate::ServerError;
use crate::access::minted_secret::mint_secret;
use crate::files::clip_paths::{clip_path, report_path};

const CAPABILITY_BYTE_LEN: usize = 32;
const WAVE_MEDIA_TYPE: &str = "audio/wav";

pub(crate) const MAX_CLIP_BYTES: usize = 24 * 1024 * 1024;
pub(crate) const MAX_TOTAL_CLIP_BYTES: usize = 4 * MAX_CLIP_BYTES;

const FETCH_WINDOW: Duration = Duration::from_secs(30);
const VERDICT_SLACK: Duration = Duration::from_secs(15);
const MAX_VERDICT_WINDOW: Duration = Duration::from_secs(300);
const MAX_CLIP_LIFETIME: Duration = FETCH_WINDOW.saturating_add(MAX_VERDICT_WINDOW);
const MIN_FETCH_BUDGET: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipMediaType {
    Wave,
}

impl ClipMediaType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Wave => WAVE_MEDIA_TYPE,
        }
    }
}

impl fmt::Display for ClipMediaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub struct ClipOffer {
    pub bytes: Vec<u8>,
    pub media_type: ClipMediaType,
    pub duration_ms: u64,
}

#[derive(Debug)]
pub struct ClipTicket {
    capability: ClipCapability,
    clip_path: Secret,
    report_path: Secret,
}

impl ClipTicket {
    pub fn capability(&self) -> &ClipCapability {
        &self.capability
    }

    pub fn clip_path(&self) -> &str {
        self.clip_path.expose()
    }

    pub fn report_path(&self) -> &str {
        self.report_path.expose()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipOutcome {
    Played,
    Refused { reason: String },
    NeverFetched,
    NoVerdict,
    Revoked,
    ServerStopped,
}

pub(crate) enum PageVerdict {
    Played,
    Refused { reason: String },
}

pub struct ClipOutcomeHandle(oneshot::Receiver<ClipOutcome>);

impl ClipOutcomeHandle {
    pub async fn recv(self) -> ClipOutcome {
        self.0.await.unwrap_or(ClipOutcome::ServerStopped)
    }
}

#[derive(Clone)]
pub(crate) struct ClipPayload {
    pub(crate) bytes: Bytes,
    pub(crate) media_type: ClipMediaType,
}

struct ClipEntry {
    owner: OverlayId,
    duration_ms: u64,
    deadline: Instant,
    expires_by: Instant,
    held_remaining: Option<Duration>,
    payload: Option<ClipPayload>,
    fetch_budget: usize,
    fetches: usize,
    refusals: usize,
    first_refusal: Option<String>,
    outcome: oneshot::Sender<ClipOutcome>,
}

#[derive(Default)]
struct StoreInner {
    entries: HashMap<String, ClipEntry>,
    pending_bytes: usize,
    sweeping: bool,
}

pub(crate) struct AudioClipStore {
    inner: Mutex<StoreInner>,
    deadline_moved: Notify,
}

impl AudioClipStore {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(StoreInner::default()),
            deadline_moved: Notify::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, StoreInner> {
        self.inner.lock_recover()
    }

    pub(crate) fn offer(
        self: &Arc<Self>,
        owner: &OverlayId,
        offer: ClipOffer,
    ) -> Result<(ClipTicket, ClipOutcomeHandle), ServerError> {
        let size = offer.bytes.len();
        if size > MAX_CLIP_BYTES {
            tracing::warn!(
                owner = owner.as_str(),
                bytes = size,
                ceiling = MAX_CLIP_BYTES,
                "audio clip refused: larger than the per-clip ceiling"
            );
            return Err(ServerError::ClipTooLarge {
                bytes: size,
                ceiling: MAX_CLIP_BYTES,
            });
        }

        let now = Instant::now();
        let capability = mint_capability();
        let (outcome_tx, outcome_rx) = oneshot::channel();

        let arm_sweeper = {
            let mut inner = self.lock();
            sweep_locked(&mut inner, now);

            if inner.pending_bytes + size > MAX_TOTAL_CLIP_BYTES {
                tracing::warn!(
                    owner = owner.as_str(),
                    bytes = size,
                    held = inner.pending_bytes,
                    budget = MAX_TOTAL_CLIP_BYTES,
                    "audio clip refused: the clip budget is full"
                );
                return Err(ServerError::ClipBudgetExhausted {
                    bytes: size,
                    budget: MAX_TOTAL_CLIP_BYTES,
                });
            }

            inner.pending_bytes += size;
            inner.entries.insert(
                capability.clone(),
                ClipEntry {
                    owner: owner.clone(),
                    duration_ms: offer.duration_ms,
                    deadline: now + FETCH_WINDOW,
                    expires_by: now + MAX_CLIP_LIFETIME,
                    held_remaining: None,
                    payload: Some(ClipPayload {
                        bytes: Bytes::from(offer.bytes),
                        media_type: offer.media_type,
                    }),
                    fetch_budget: MIN_FETCH_BUDGET,
                    fetches: 0,
                    refusals: 0,
                    first_refusal: None,
                    outcome: outcome_tx,
                },
            );

            let arm = !inner.sweeping;
            inner.sweeping = true;
            arm
        };

        if arm_sweeper {
            self.spawn_sweeper();
        } else {
            self.deadline_moved.notify_one();
        }

        Ok((
            ClipTicket {
                clip_path: Secret::new(clip_path(&capability)),
                report_path: Secret::new(report_path(&capability)),
                capability: ClipCapability::new(capability),
            },
            ClipOutcomeHandle(outcome_rx),
        ))
    }

    pub(crate) fn take_clip(&self, capability: &str) -> Option<ClipPayload> {
        let now = Instant::now();
        let mut inner = self.lock();
        sweep_locked(&mut inner, now);

        let entry = inner.entries.get_mut(capability)?;
        if entry.fetches >= entry.fetch_budget {
            return None;
        }
        let payload = entry.payload.clone()?;
        let answer_by = (now + verdict_window(entry.duration_ms)).min(entry.expires_by);
        let first_fetch = entry.fetches == 0;
        entry.fetches += 1;
        match entry.held_remaining.as_mut() {
            Some(remaining) => *remaining = verdict_window(entry.duration_ms),
            None if first_fetch => entry.deadline = answer_by,
            None => entry.deadline = entry.deadline.max(answer_by),
        }
        drop_spent_payload(&mut inner, capability);
        drop(inner);
        self.deadline_moved.notify_one();
        Some(payload)
    }

    pub(crate) fn admit_players(&self, capability: &str, players: usize) -> bool {
        let mut inner = self.lock();
        let Some(entry) = inner.entries.get_mut(capability) else {
            return false;
        };
        entry.fetch_budget = players.max(entry.fetches).max(MIN_FETCH_BUDGET);
        drop_spent_payload(&mut inner, capability);
        settle_if_every_page_refused(&mut inner, capability);
        true
    }

    pub(crate) fn record_verdict(&self, capability: &str, verdict: PageVerdict) -> bool {
        let mut inner = self.lock();
        sweep_locked(&mut inner, Instant::now());
        let PageVerdict::Refused { reason } = verdict else {
            let fetched = inner
                .entries
                .get(capability)
                .is_some_and(|entry| entry.fetches > 0);
            if !fetched {
                tracing::debug!("audio clip verdict ignored: the clip was never fetched");
                return false;
            }
            return finish_locked(&mut inner, capability, ClipOutcome::Played);
        };
        let Some(entry) = inner.entries.get_mut(capability) else {
            return false;
        };
        entry.refusals += 1;
        entry.first_refusal.get_or_insert(reason);
        settle_if_every_page_refused(&mut inner, capability);
        true
    }

    pub(crate) fn hold(&self, capability: &str) -> bool {
        let now = Instant::now();
        let mut inner = self.lock();
        let Some(entry) = inner.entries.get_mut(capability) else {
            return false;
        };
        if entry.held_remaining.is_none() {
            entry.held_remaining = Some(entry.deadline.saturating_duration_since(now));
            entry.deadline = entry.expires_by;
        }
        drop(inner);
        self.deadline_moved.notify_one();
        true
    }

    pub(crate) fn release_hold(&self, capability: &str) -> bool {
        let now = Instant::now();
        let mut inner = self.lock();
        let Some(entry) = inner.entries.get_mut(capability) else {
            return false;
        };
        if let Some(remaining) = entry.held_remaining.take() {
            entry.deadline = (now + remaining).min(entry.expires_by);
        }
        drop(inner);
        self.deadline_moved.notify_one();
        true
    }

    pub(crate) fn revoke(&self, capability: &str) -> bool {
        let mut inner = self.lock();
        finish_locked(&mut inner, capability, ClipOutcome::Revoked)
    }

    pub(crate) fn discard_all(&self) -> usize {
        let mut inner = self.lock();
        let capabilities: Vec<String> = inner.entries.keys().cloned().collect();
        let discarded = capabilities.len();
        for capability in capabilities {
            finish_locked(&mut inner, &capability, ClipOutcome::ServerStopped);
        }
        if discarded > 0 {
            tracing::debug!(discarded, "audio clips dropped with the listener");
        }
        discarded
    }

    fn spawn_sweeper(self: &Arc<Self>) {
        let store = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let next = {
                    let mut inner = store.lock();
                    sweep_locked(&mut inner, Instant::now());
                    let next = next_deadline_locked(&inner);
                    if next.is_none() {
                        inner.sweeping = false;
                    }
                    next
                };
                let Some(deadline) = next else {
                    break;
                };
                tokio::select! {
                    () = tokio::time::sleep_until(deadline) => {}
                    () = store.deadline_moved.notified() => {}
                }
            }
        });
    }
}

fn finish_locked(inner: &mut StoreInner, capability: &str, outcome: ClipOutcome) -> bool {
    let Some(entry) = inner.entries.remove(capability) else {
        return false;
    };
    release_bytes(inner, &entry);
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the requester may stop waiting for the reply"
    )]
    let _ = entry.outcome.send(outcome);
    true
}

fn drop_spent_payload(inner: &mut StoreInner, capability: &str) {
    let Some(entry) = inner.entries.get_mut(capability) else {
        return;
    };
    if entry.fetches < entry.fetch_budget {
        return;
    }
    if let Some(payload) = entry.payload.take() {
        inner.pending_bytes = inner.pending_bytes.saturating_sub(payload.bytes.len());
    }
}

fn settle_if_every_page_refused(inner: &mut StoreInner, capability: &str) {
    let Some(entry) = inner.entries.get_mut(capability) else {
        return;
    };
    if entry.refusals == 0 || entry.refusals < entry.fetch_budget {
        return;
    }
    let reason = entry.first_refusal.take().unwrap_or_default();
    finish_locked(inner, capability, ClipOutcome::Refused { reason });
}

fn sweep_locked(inner: &mut StoreInner, now: Instant) {
    let expired: Vec<String> = inner
        .entries
        .iter()
        .filter(|(_, entry)| entry.deadline <= now)
        .map(|(capability, _)| capability.clone())
        .collect();

    for capability in expired {
        let Some(entry) = inner.entries.remove(&capability) else {
            continue;
        };
        release_bytes(inner, &entry);
        let outcome = if entry.fetches == 0 {
            ClipOutcome::NeverFetched
        } else {
            ClipOutcome::NoVerdict
        };
        tracing::debug!(
            owner = entry.owner.as_str(),
            fetches = entry.fetches,
            "audio clip window closed"
        );
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the requester may stop waiting for the reply"
        )]
        let _ = entry.outcome.send(outcome);
    }
}

fn next_deadline_locked(inner: &StoreInner) -> Option<Instant> {
    inner.entries.values().map(|entry| entry.deadline).min()
}

fn release_bytes(inner: &mut StoreInner, entry: &ClipEntry) {
    if let Some(payload) = entry.payload.as_ref() {
        inner.pending_bytes = inner.pending_bytes.saturating_sub(payload.bytes.len());
    }
}

fn verdict_window(duration_ms: u64) -> Duration {
    Duration::from_millis(duration_ms)
        .saturating_add(VERDICT_SLACK)
        .min(MAX_VERDICT_WINDOW)
}

fn mint_capability() -> String {
    mint_secret::<CAPABILITY_BYTE_LEN>()
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use std::collections::HashSet;

    use rstest::rstest;
    use tracing::Level;

    use super::*;
    use crate::test_support::fixtures::log_capture;

    const OWNER: &str = "audio-player";
    const CLIP_BYTES: &[u8] = b"RIFF\0\0\0\0WAVEfmt ";
    const CLIP_DURATION_MS: u64 = 1_200;
    const SAMPLE_CLIP_BYTES: usize = 4_096;
    const ONE_BYTE: usize = 1;
    const MINT_SAMPLES: usize = 64;
    const HANG_GUARD: Duration = Duration::from_secs(120);
    const OUTCOME_HANG_GUARD: Duration = MAX_CLIP_LIFETIME.saturating_add(HANG_GUARD);
    const UNKNOWN_CAPABILITY: &str = "SMNhcGFiaWxpdHlUaGF0V2FzTmV2ZXJNaW50ZWRBdEFsbA";
    const MALFORMED_CAPABILITY: &str = "~~not-base64~~";
    const LATE_REASON: &str = "a verdict that arrives after the clip is gone";
    const WELL_PAST_EVERY_WINDOW: Duration = MAX_VERDICT_WINDOW
        .saturating_add(FETCH_WINDOW)
        .saturating_add(VERDICT_SLACK);

    fn owner() -> OverlayId {
        OverlayId::new(OWNER)
    }

    fn offer_of(bytes: Vec<u8>, duration_ms: u64) -> ClipOffer {
        ClipOffer {
            bytes,
            media_type: ClipMediaType::Wave,
            duration_ms,
        }
    }

    fn clip_offer() -> ClipOffer {
        offer_of(CLIP_BYTES.to_vec(), CLIP_DURATION_MS)
    }

    fn sized_offer(bytes: usize) -> ClipOffer {
        offer_of(vec![0; bytes], CLIP_DURATION_MS)
    }

    fn held_bytes(store: &AudioClipStore) -> usize {
        store.lock().pending_bytes
    }

    fn sweeper_armed(store: &AudioClipStore) -> bool {
        store.lock().sweeping
    }

    fn close_every_window(store: &AudioClipStore) {
        let mut inner = store.lock();
        sweep_locked(&mut inner, Instant::now() + WELL_PAST_EVERY_WINDOW);
    }

    fn secrets_of(ticket: &ClipTicket) -> Vec<String> {
        vec![
            ticket.capability().expose().to_owned(),
            ticket.clip_path().to_owned(),
            ticket.report_path().to_owned(),
        ]
    }

    const FIRST_REFUSAL: &str = "the second scene's page is muted";
    const SECOND_REFUSAL: &str = "the third scene's page is muted";
    const ONE_SECOND: Duration = Duration::from_secs(1);

    async fn settled(outcome: ClipOutcomeHandle) -> ClipOutcome {
        tokio::time::timeout(OUTCOME_HANG_GUARD, outcome.recv())
            .await
            .expect("the clip outcome never settled")
    }

    fn refused(reason: &str) -> ClipOutcome {
        ClipOutcome::Refused {
            reason: reason.to_owned(),
        }
    }

    fn refused_verdict(reason: &str) -> PageVerdict {
        PageVerdict::Refused {
            reason: reason.to_owned(),
        }
    }

    fn still_waiting(store: &AudioClipStore, capability: &str) -> bool {
        store.lock().entries.contains_key(capability)
    }

    fn sweep_at(store: &AudioClipStore, at: Instant) {
        let mut inner = store.lock();
        sweep_locked(&mut inner, at);
    }

    mod capability {
        use super::*;

        #[tokio::test]
        async fn carries_full_entropy_draw() {
            let store = AudioClipStore::new();

            for _ in 0..MINT_SAMPLES {
                let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");
                let drawn = URL_SAFE_NO_PAD
                    .decode(ticket.capability().expose())
                    .expect("a capability must be url-safe base64");
                assert_eq!(drawn.len(), CAPABILITY_BYTE_LEN);
            }
        }

        #[tokio::test]
        async fn never_repeats_across_offers() {
            let store = AudioClipStore::new();
            let mut minted = HashSet::new();

            for _ in 0..MINT_SAMPLES {
                let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");
                assert!(minted.insert(ticket.capability().expose().to_owned()));
            }
        }

        #[derive(Clone, Copy)]
        enum Printed {
            Ticket,
            Capability,
        }

        #[rstest]
        #[case::ticket(Printed::Ticket)]
        #[case::capability(Printed::Capability)]
        #[tokio::test]
        async fn debug_omits_secrets(#[case] printed: Printed) {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");

            let rendered = match printed {
                Printed::Ticket => format!("{ticket:?}"),
                Printed::Capability => format!("{:?}", ticket.capability()),
            };

            for secret in secrets_of(&ticket) {
                assert!(!rendered.contains(&secret), "{rendered} hands out {secret}");
            }
        }
    }

    mod fetch {
        use super::*;

        #[tokio::test]
        async fn first_fetch_hands_over_clip() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");

            let payload = store
                .take_clip(ticket.capability().expose())
                .expect("the first fetch must hand over the clip");

            assert_eq!(
                (payload.bytes.as_ref(), payload.media_type),
                (CLIP_BYTES, ClipMediaType::Wave)
            );
        }

        #[derive(Clone, Copy)]
        enum Candidate {
            AlreadyFetched,
            Fixed(&'static str),
        }

        #[rstest]
        #[case::already_fetched(Candidate::AlreadyFetched)]
        #[case::never_minted(Candidate::Fixed(UNKNOWN_CAPABILITY))]
        #[case::malformed(Candidate::Fixed(MALFORMED_CAPABILITY))]
        #[case::empty(Candidate::Fixed(""))]
        #[tokio::test]
        async fn refuses_capability(#[case] candidate: Candidate) {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.take_clip(capability).expect("first fetch");
            let candidate = match candidate {
                Candidate::AlreadyFetched => capability,
                Candidate::Fixed(raw) => raw,
            };

            assert!(store.take_clip(candidate).is_none());
        }

        #[tokio::test]
        async fn survives_overflowing_duration_hint() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store
                .offer(&owner(), offer_of(CLIP_BYTES.to_vec(), u64::MAX))
                .expect("offer");

            assert!(store.take_clip(ticket.capability().expose()).is_some());
        }
    }

    mod budget {
        use super::*;

        #[tokio::test]
        async fn fetch_frees_held_bytes() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            assert_eq!(held_bytes(&store), SAMPLE_CLIP_BYTES);

            store
                .take_clip(ticket.capability().expose())
                .expect("fetch");

            assert_eq!(held_bytes(&store), 0);
        }

        #[tokio::test]
        async fn admits_clip_at_per_clip_ceiling() {
            let store = AudioClipStore::new();

            store
                .offer(&owner(), sized_offer(MAX_CLIP_BYTES))
                .expect("a clip at the ceiling fits");

            assert_eq!(held_bytes(&store), MAX_CLIP_BYTES);
        }

        #[tokio::test]
        async fn refuses_clip_one_byte_over_ceiling() {
            let store = AudioClipStore::new();
            let size = MAX_CLIP_BYTES + ONE_BYTE;

            let refused = store.offer(&owner(), sized_offer(size));

            assert!(matches!(
                refused,
                Err(ServerError::ClipTooLarge { bytes, ceiling })
                    if bytes == size && ceiling == MAX_CLIP_BYTES
            ));
        }

        #[tokio::test]
        async fn refused_clip_reserves_nothing() {
            let store = AudioClipStore::new();

            assert!(
                store
                    .offer(&owner(), sized_offer(MAX_CLIP_BYTES + ONE_BYTE))
                    .is_err()
            );

            assert_eq!(held_bytes(&store), 0);
        }

        #[tokio::test]
        async fn full_budget_refuses_without_eviction() {
            let store = AudioClipStore::new();
            let mut admitted = 0;
            while held_bytes(&store) + MAX_CLIP_BYTES <= MAX_TOTAL_CLIP_BYTES {
                store
                    .offer(&owner(), sized_offer(MAX_CLIP_BYTES))
                    .expect("a clip the budget still has room for");
                admitted += 1;
            }
            assert_eq!(
                held_bytes(&store),
                MAX_TOTAL_CLIP_BYTES,
                "the budget must fill exactly"
            );

            let Err(error) = store.offer(&owner(), sized_offer(ONE_BYTE)) else {
                panic!("a full budget must refuse");
            };

            assert!(
                matches!(
                    error,
                    ServerError::ClipBudgetExhausted { bytes, budget }
                        if bytes == ONE_BYTE && budget == MAX_TOTAL_CLIP_BYTES
                ),
                "refused as {error}"
            );
            assert_eq!(store.lock().entries.len(), admitted);
        }
    }

    mod window {
        use super::*;

        #[rstest]
        #[case::never_fetched(false, ClipOutcome::NeverFetched)]
        #[case::no_verdict(true, ClipOutcome::NoVerdict)]
        #[tokio::test]
        async fn closed_window_tells_why_clip_settled(
            #[case] fetched: bool,
            #[case] expected: ClipOutcome,
        ) {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            if fetched {
                store
                    .take_clip(ticket.capability().expose())
                    .expect("fetch");
            }

            close_every_window(&store);

            assert_eq!(settled(outcome).await, expected);
        }

        fn at_ceiling_ms() -> u64 {
            u64::try_from((MAX_VERDICT_WINDOW - VERDICT_SLACK).as_millis())
                .expect("the ceiling fits a duration hint")
        }

        #[rstest]
        #[case::no_hint(0, VERDICT_SLACK)]
        #[case::short_clip(
            CLIP_DURATION_MS,
            Duration::from_millis(CLIP_DURATION_MS) + VERDICT_SLACK
        )]
        #[case::under_ceiling(at_ceiling_ms() - 1, MAX_VERDICT_WINDOW - Duration::from_millis(1))]
        #[case::at_ceiling(at_ceiling_ms(), MAX_VERDICT_WINDOW)]
        #[case::overflow(u64::MAX, MAX_VERDICT_WINDOW)]
        fn verdict_window_is_duration_plus_slack_up_to_ceiling(
            #[case] duration_ms: u64,
            #[case] expected: Duration,
        ) {
            assert_eq!(verdict_window(duration_ms), expected);
        }

        #[tokio::test]
        async fn hold_outlasts_verdict_window() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.take_clip(capability).expect("fetch");

            assert!(store.hold(capability));
            sweep_at(
                &store,
                Instant::now() + verdict_window(CLIP_DURATION_MS) + ONE_SECOND,
            );
            assert!(store.release_hold(capability));
            store.record_verdict(capability, refused_verdict(FIRST_REFUSAL));

            assert_eq!(settled(outcome).await, refused(FIRST_REFUSAL));
        }
    }

    mod verdict {
        use super::*;

        #[tokio::test]
        async fn first_verdict_wins() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.take_clip(capability).expect("fetch");

            assert!(store.record_verdict(capability, PageVerdict::Played));
            assert!(!store.record_verdict(capability, refused_verdict(LATE_REASON)));

            assert_eq!(settled(outcome).await, ClipOutcome::Played);
        }

        #[tokio::test]
        async fn ignores_played_before_fetch() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            let capability = ticket.capability().expose();

            assert!(!store.record_verdict(capability, PageVerdict::Played));
            assert!(store.take_clip(capability).is_some());
        }

        #[tokio::test]
        async fn refusal_before_fetch_settles_refused() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");

            assert!(
                store.record_verdict(ticket.capability().expose(), refused_verdict(FIRST_REFUSAL))
            );

            assert_eq!(settled(outcome).await, refused(FIRST_REFUSAL));
        }
    }

    mod revoke {
        use super::*;

        #[tokio::test]
        async fn settles_clip_as_revoked() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");

            assert!(store.revoke(ticket.capability().expose()));

            assert_eq!(settled(outcome).await, ClipOutcome::Revoked);
        }

        #[tokio::test]
        async fn leaves_nothing_to_fetch() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            let capability = ticket.capability().expose();

            store.revoke(capability);

            assert_eq!(
                (store.take_clip(capability).is_none(), held_bytes(&store)),
                (true, 0)
            );
        }

        #[tokio::test]
        async fn second_revoke_misses() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.revoke(capability);

            assert!(!store.revoke(capability));
        }
    }

    mod discard_all {
        use super::*;

        #[tokio::test]
        async fn settles_every_clip_as_server_stopped() {
            let store = AudioClipStore::new();
            let (fetched, fetched_outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            let (_untouched, untouched_outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            store
                .take_clip(fetched.capability().expose())
                .expect("fetch");

            assert_eq!(store.discard_all(), 2);

            assert_eq!(
                (
                    settled(fetched_outcome).await,
                    settled(untouched_outcome).await
                ),
                (ClipOutcome::ServerStopped, ClipOutcome::ServerStopped)
            );
        }

        #[tokio::test]
        async fn leaves_nothing_to_fetch() {
            let store = AudioClipStore::new();
            let (untouched, _outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");

            store.discard_all();

            assert_eq!(
                (
                    store.take_clip(untouched.capability().expose()).is_none(),
                    held_bytes(&store),
                    store.discard_all()
                ),
                (true, 0, 0)
            );
        }
    }

    mod outcome {
        use super::*;

        #[test]
        fn resolves_when_runtime_holding_store_is_dropped() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            let outcome = runtime.block_on(async {
                let store = AudioClipStore::new();
                let (_ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
                outcome
            });

            drop(runtime);

            let waiter = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            assert_eq!(waiter.block_on(outcome.recv()), ClipOutcome::ServerStopped);
        }
    }

    mod sweeper {
        use super::*;

        async fn retire_after_emptying(store: &Arc<AudioClipStore>) {
            let (first, _first_outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let (second, _second_outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            store.revoke(first.capability().expose());
            store.revoke(second.capability().expose());
            store.deadline_moved.notify_one();
            tokio::time::timeout(HANG_GUARD, async {
                while sweeper_armed(store) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("a sweeper must retire rather than poll an empty store");
        }

        #[tokio::test]
        async fn idle_store_runs_none() {
            assert!(!sweeper_armed(&AudioClipStore::new()));
        }

        #[tokio::test]
        async fn arms_on_first_clip() {
            let store = AudioClipStore::new();

            let (_first, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");

            assert!(sweeper_armed(&store));
        }

        #[tokio::test]
        async fn retires_when_store_empties() {
            let store = AudioClipStore::new();

            retire_after_emptying(&store).await;

            assert!(!sweeper_armed(&store));
        }

        #[tokio::test]
        async fn rearms_after_retiring() {
            let store = AudioClipStore::new();
            retire_after_emptying(&store).await;

            let (_third, _third_outcome) = store.offer(&owner(), clip_offer()).expect("offer");

            assert!(sweeper_armed(&store));
        }

        #[derive(Clone, Copy)]
        enum Before {
            Nothing,
            Fetch,
            FetchAndHold,
        }

        #[rstest]
        #[case::never_fetched(Before::Nothing, FETCH_WINDOW, ClipOutcome::NeverFetched)]
        #[case::fetched(
            Before::Fetch,
            verdict_window(CLIP_DURATION_MS),
            ClipOutcome::NoVerdict
        )]
        #[case::held(Before::FetchAndHold, MAX_CLIP_LIFETIME, ClipOutcome::NoVerdict)]
        #[tokio::test(start_paused = true)]
        async fn closes_window_on_tokio_clock_exactly(
            #[case] before: Before,
            #[case] closes_after: Duration,
            #[case] expected: ClipOutcome,
        ) {
            let store = AudioClipStore::new();
            let opened = tokio::time::Instant::now();
            let (ticket, outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            let capability = ticket.capability().expose();
            if matches!(before, Before::Fetch | Before::FetchAndHold) {
                store.take_clip(capability).expect("fetch");
            }
            if matches!(before, Before::FetchAndHold) {
                assert!(store.hold(capability));
            }

            let settled_as = settled(outcome).await;

            assert_eq!((settled_as, opened.elapsed()), (expected, closes_after));
        }

        #[tokio::test(start_paused = true)]
        async fn closed_window_frees_clip() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");

            settled(outcome).await;

            assert_eq!(
                (
                    still_waiting(&store, ticket.capability().expose()),
                    held_bytes(&store)
                ),
                (false, 0)
            );
        }
    }

    mod players {
        use super::*;

        #[rstest]
        #[case::zero(0, 1)]
        #[case::one(1, 1)]
        #[case::two(2, 2)]
        #[case::three(3, 3)]
        #[tokio::test]
        async fn each_admitted_page_gets_one_fetch(#[case] admitted: usize, #[case] served: usize) {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            assert!(store.admit_players(capability, admitted));

            let fetched = (0..=served)
                .take_while(|_| store.take_clip(capability).is_some())
                .count();

            assert_eq!(fetched, served);
        }

        #[tokio::test]
        async fn holds_bytes_until_last_admitted_page_fetched() {
            let store = AudioClipStore::new();
            let (ticket, _outcome) = store
                .offer(&owner(), sized_offer(SAMPLE_CLIP_BYTES))
                .expect("offer");
            let capability = ticket.capability().expose();
            store.admit_players(capability, 2);

            store.take_clip(capability).expect("first page fetch");
            let held_after_first = held_bytes(&store);
            store.take_clip(capability).expect("second page fetch");

            assert_eq!(
                (held_after_first, held_bytes(&store)),
                (SAMPLE_CLIP_BYTES, 0)
            );
        }

        #[rstest]
        #[case::refusal_does_not_undo_play(
            2,
            vec![refused_verdict(FIRST_REFUSAL), PageVerdict::Played],
            ClipOutcome::Played
        )]
        #[case::all_refused_keeps_first_reason(
            2,
            vec![refused_verdict(FIRST_REFUSAL), refused_verdict(SECOND_REFUSAL)],
            refused(FIRST_REFUSAL)
        )]
        #[case::refused_and_quiet_is_no_verdict(2, vec![refused_verdict(FIRST_REFUSAL)], ClipOutcome::NoVerdict)]
        #[case::only_page_refused(1, vec![refused_verdict(FIRST_REFUSAL)], refused(FIRST_REFUSAL))]
        #[tokio::test]
        async fn verdicts_of_several_pages_settle_clip(
            #[case] admitted: usize,
            #[case] verdicts: Vec<PageVerdict>,
            #[case] expected: ClipOutcome,
        ) {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.admit_players(capability, admitted);
            for _ in 0..admitted {
                store.take_clip(capability).expect("fetch");
            }
            for verdict in verdicts {
                assert!(store.record_verdict(capability, verdict));
            }

            close_every_window(&store);

            assert_eq!(settled(outcome).await, expected);
        }

        #[tokio::test]
        async fn readmit_below_served_keeps_served_pages_admitted() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.admit_players(capability, 3);
            store.take_clip(capability).expect("first fetch");
            store.take_clip(capability).expect("second fetch");

            store.admit_players(capability, 1);
            store.record_verdict(capability, refused_verdict(FIRST_REFUSAL));
            let waiting_after_one_refusal = still_waiting(&store, capability);
            store.record_verdict(capability, refused_verdict(SECOND_REFUSAL));

            assert_eq!(
                (waiting_after_one_refusal, settled(outcome).await),
                (true, refused(FIRST_REFUSAL))
            );
        }

        #[tokio::test]
        async fn readmit_after_all_served_refused_settles_clip() {
            let store = AudioClipStore::new();
            let (ticket, outcome) = store.offer(&owner(), clip_offer()).expect("offer");
            let capability = ticket.capability().expose();
            store.admit_players(capability, 3);
            store.take_clip(capability).expect("first fetch");
            store.take_clip(capability).expect("second fetch");
            store.record_verdict(capability, refused_verdict(FIRST_REFUSAL));
            store.record_verdict(capability, refused_verdict(SECOND_REFUSAL));

            store.admit_players(capability, 2);

            assert_eq!(settled(outcome).await, refused(FIRST_REFUSAL));
        }
    }

    mod logging {
        use super::*;

        #[test]
        fn never_names_capability_or_clip_address() {
            let (secrets, lines) = log_capture::capture_blocking(Level::TRACE, async {
                let store = AudioClipStore::new();
                let mut secrets = Vec::new();

                let (played, _played_outcome) = store.offer(&owner(), clip_offer()).expect("offer");
                secrets.extend(secrets_of(&played));
                store
                    .take_clip(played.capability().expose())
                    .expect("fetch");
                store.record_verdict(played.capability().expose(), PageVerdict::Played);

                let (revoked, _revoked_outcome) =
                    store.offer(&owner(), clip_offer()).expect("offer");
                secrets.extend(secrets_of(&revoked));
                store.revoke(revoked.capability().expose());

                let (expired, _expired_outcome) =
                    store.offer(&owner(), clip_offer()).expect("offer");
                secrets.extend(secrets_of(&expired));
                close_every_window(&store);

                let (discarded, _discarded_outcome) =
                    store.offer(&owner(), clip_offer()).expect("offer");
                secrets.extend(secrets_of(&discarded));
                store.discard_all();

                assert!(
                    store
                        .offer(&owner(), sized_offer(MAX_CLIP_BYTES + ONE_BYTE))
                        .is_err(),
                    "an oversized clip must be refused"
                );

                secrets
            });

            assert!(
                lines.iter().any(log_capture::CapturedLine::from_forge),
                "the capture saw none of the store's own lines, so it proves nothing"
            );
            for secret in &secrets {
                assert!(
                    !lines.iter().any(|line| line.mentions(secret)),
                    "a store event named {secret}"
                );
            }
        }
    }
}
