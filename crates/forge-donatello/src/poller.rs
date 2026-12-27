use std::cmp::Ordering;
use std::sync::Arc;

use forge_net::DedupSet;
use forge_platform_core::{PollScope, PollWorker, PollerPhase};
use forge_storage::CredentialsRepo;
use forge_types::{Donation, DonationOrigin, IntegrationId, Secret};
use time::OffsetDateTime;
use tracing::debug;

use crate::api::{DonatelloAccount, DonatelloApi, PAGE_SIZE};
use crate::credentials;
use crate::error::{DonatelloError, redacted_serde_reason};
use crate::normalize::{created_at_instant, donation_from_wire};
use crate::status::{PollFailure, StatusBoard};
use crate::wire::{CREATED_AT_FIELD, DONATION_ID_FIELD, DonateWire, DonatesPageWire};

const MAX_SCAN_PAGES: u64 = 500;

pub(crate) struct PollContext {
    pub(crate) provider: IntegrationId,
    pub(crate) api: Arc<DonatelloApi>,
    pub(crate) creds: Arc<dyn CredentialsRepo>,
    pub(crate) status: Arc<StatusBoard>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListOrder {
    NewestFirst,
    OldestFirst,
}

struct PollMemory {
    owner: Secret,
    seen: DedupSet,
    known_total: Option<u64>,
    baseline_taken: bool,
    order: Option<ListOrder>,
    pages_walked_before_failure: u64,
}

impl PollMemory {
    fn new(owner: Secret) -> Self {
        Self {
            owner,
            seen: DedupSet::unbounded(),
            known_total: None,
            baseline_taken: false,
            order: None,
            pages_walked_before_failure: 0,
        }
    }
}

type CycleError = forge_platform_core::CycleError<DonatelloError>;

pub(crate) struct Worker {
    ctx: PollContext,
    session: Option<Secret>,
    memory: Option<PollMemory>,
}

impl Worker {
    pub(crate) const fn new(ctx: PollContext) -> Self {
        Self {
            ctx,
            session: None,
            memory: None,
        }
    }
}

impl PollWorker for Worker {
    type Subject = DonatelloAccount;
    type Failure = PollFailure;
    type Error = DonatelloError;

    const LOG_NAME: &'static str = "donatello";

    fn forget_session(&mut self) {
        self.session = None;
    }

    async fn cycle(&mut self, scope: &PollScope) -> Result<(), CycleError> {
        cycle(&self.ctx, scope, &mut self.session, &mut self.memory).await
    }
}

struct Harvest {
    donations: Vec<Donation>,
    rejected: Vec<DonatelloError>,
    unseen: u64,
}

impl Harvest {
    fn empty() -> Self {
        Self {
            donations: Vec::new(),
            rejected: Vec::new(),
            unseen: 0,
        }
    }
}

async fn cycle(
    ctx: &PollContext,
    scope: &PollScope,
    session: &mut Option<Secret>,
    memory: &mut Option<PollMemory>,
) -> Result<(), CycleError> {
    let token = match session {
        Some(token) => token.clone(),
        None => {
            ctx.status.enter(PollerPhase::Starting);
            let token = credentials::load(ctx.creds.as_ref())
                .await?
                .ok_or(DonatelloError::MissingToken)?;
            let account = scope.interruptible(ctx.api.account(&token)).await?;
            ctx.status.record_subject(account);
            *session = Some(token.clone());
            token
        }
    };
    let memory = match memory {
        Some(existing) if existing.owner == token => existing,
        slot => slot.insert(PollMemory::new(token.clone())),
    };
    let newest = if memory.baseline_taken {
        scan_for_new(ctx, scope, &token, memory).await?
    } else {
        take_baseline(ctx, scope, &token, memory).await?
    };
    ctx.status.record_poll(newest);
    Ok(())
}

async fn take_baseline(
    ctx: &PollContext,
    scope: &PollScope,
    token: &Secret,
    memory: &mut PollMemory,
) -> Result<Option<OffsetDateTime>, CycleError> {
    let mut newest = None;
    let mut total = None;
    let mut page_index = 0;
    loop {
        let mut page = scope
            .interruptible(ctx.api.donates_page(token, page_index))
            .await?;
        if page_index == 0 {
            total = page.total_count();
            memory.order = list_order(&page.content);
        }
        let finished = is_final_page(&page, page_index);
        if memory.order == Some(ListOrder::OldestFirst)
            && let Some(total) = total
        {
            page.content
                .truncate(items_before_arrivals(total, page_index));
        }
        let harvest = harvest(&ctx.provider, memory, page.content, DonationOrigin::History);
        newest = newest.max(emit(ctx, scope, harvest).await?);
        if finished {
            break;
        }
        page_index += 1;
    }
    memory.known_total = total;
    memory.baseline_taken = true;
    Ok(newest)
}

async fn scan_for_new(
    ctx: &PollContext,
    scope: &PollScope,
    token: &Secret,
    memory: &mut PollMemory,
) -> Result<Option<OffsetDateTime>, CycleError> {
    let first = scope.interruptible(ctx.api.donates_page(token, 0)).await?;
    let total = first.total_count();
    memory.order = list_order(&first.content).or(memory.order);
    let expected_new = total.zip(memory.known_total).map_or(0, |(total, known)| {
        arrivals_to_look_for(total, known, memory.order)
    });
    let page_count = first.page_count().unwrap_or(1).min(MAX_SCAN_PAGES);
    let first_listed = first.content.len();
    let mut found = harvest(&ctx.provider, memory, first.content, DonationOrigin::Live);
    let mut page_was_all_arrivals =
        memory.order == Some(ListOrder::NewestFirst) && all_arrivals(found.unseen, first_listed);
    let mut failure = None;
    let mut pages_walked = 0;
    let mut pages_without_arrivals = 0;
    for page_index in walk_after_first_page(memory.order, page_count) {
        if found.unseen >= expected_new && !page_was_all_arrivals {
            break;
        }
        match scope
            .interruptible(ctx.api.donates_page(token, page_index))
            .await
        {
            Ok(page) => {
                let listed = page.content.len();
                let more = harvest(&ctx.provider, memory, page.content, DonationOrigin::Live);
                pages_walked += 1;
                page_was_all_arrivals = memory.order.is_some() && all_arrivals(more.unseen, listed);
                if more.unseen == 0 {
                    pages_without_arrivals += 1;
                }
                let reached_known_history = memory.order.is_some()
                    && pages_without_arrivals > memory.pages_walked_before_failure;
                found.unseen += more.unseen;
                found.donations.extend(more.donations);
                found.rejected.extend(more.rejected);
                if reached_known_history {
                    break;
                }
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    let unseen_found = found.unseen;
    let newest = emit(ctx, scope, found).await?;
    if let Some(error) = failure {
        memory.pages_walked_before_failure += pages_walked;
        memory.known_total = memory
            .known_total
            .map(|known| known.saturating_add(unseen_found));
        return Err(error);
    }
    memory.pages_walked_before_failure = 0;
    memory.known_total = total.or(memory.known_total);
    Ok(newest)
}

fn all_arrivals(unseen: u64, listed: usize) -> bool {
    unseen > 0 && u64::try_from(listed).is_ok_and(|listed| unseen == listed)
}

fn expected_arrivals(total: u64, known: u64) -> u64 {
    if total < known { 1 } else { total - known }
}

fn arrivals_to_look_for(total: u64, known: u64, order: Option<ListOrder>) -> u64 {
    let expected = expected_arrivals(total, known);
    match order {
        Some(ListOrder::OldestFirst) => expected.max(1),
        Some(ListOrder::NewestFirst) | None => expected,
    }
}

fn walk_after_first_page(order: Option<ListOrder>, page_count: u64) -> Vec<u64> {
    let forward = 1..page_count;
    match order {
        Some(ListOrder::NewestFirst) => forward.collect(),
        Some(ListOrder::OldestFirst) | None => forward.rev().collect(),
    }
}

fn items_before_arrivals(total_at_start: u64, page_index: u64) -> usize {
    let already_listed = page_index.saturating_mul(PAGE_SIZE);
    usize::try_from(total_at_start.saturating_sub(already_listed)).unwrap_or(usize::MAX)
}

fn list_order(items: &[serde_json::Value]) -> Option<ListOrder> {
    let mut created = items.iter().filter_map(|item| {
        let text = item.get(CREATED_AT_FIELD)?.as_str()?;
        created_at_instant(text).ok()
    });
    let first = created.next()?;
    let last = created.next_back()?;
    match first.cmp(&last) {
        Ordering::Greater => Some(ListOrder::NewestFirst),
        Ordering::Less => Some(ListOrder::OldestFirst),
        Ordering::Equal => None,
    }
}

fn is_final_page(page: &DonatesPageWire, page_index: u64) -> bool {
    let next = page_index + 1;
    page.last == Some(true)
        || page.content.is_empty()
        || page.page_count().is_some_and(|count| next >= count)
        || next >= MAX_SCAN_PAGES
}

fn harvest(
    provider: &IntegrationId,
    memory: &mut PollMemory,
    items: Vec<serde_json::Value>,
    origin: DonationOrigin,
) -> Harvest {
    let mut harvest = Harvest::empty();
    for item in items {
        let Some(donation_id) = item
            .get(DONATION_ID_FIELD)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
        else {
            debug!("donatello list item without a donation id skipped");
            continue;
        };
        if !memory.seen.try_insert(donation_id.clone()) {
            continue;
        }
        harvest.unseen += 1;
        let parsed = serde_json::from_value::<DonateWire>(item)
            .map_err(|error| DonatelloError::InvalidDonation {
                donation_id,
                reason: format!("{} in the donation record", redacted_serde_reason(&error)),
            })
            .and_then(|wire| donation_from_wire(provider, wire, origin));
        match parsed {
            Ok(donation) => harvest.donations.push(donation),
            Err(error) => harvest.rejected.push(error),
        }
    }
    harvest
}

async fn emit(
    ctx: &PollContext,
    scope: &PollScope,
    harvest: Harvest,
) -> Result<Option<OffsetDateTime>, CycleError> {
    scope
        .emit(
            &ctx.status,
            harvest.donations,
            harvest.rejected,
            "donatello donation skipped",
        )
        .await
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use crate::wire::DonatesPageWire;

    fn page(body: Value) -> DonatesPageWire {
        serde_json::from_value(body).unwrap()
    }

    mod is_final_page {
        use rstest::rstest;
        use serde_json::{Value, json};

        use super::page;
        use crate::poller::{MAX_SCAN_PAGES, is_final_page};

        #[rstest]
        #[case::last_flag(json!({ "content": [{ "pubId": "D-1" }], "last": true }), 0, true)]
        #[case::empty_content(json!({ "content": [] }), 0, true)]
        #[case::last_index_of_page_count(json!({ "content": [{ "pubId": "D-1" }], "pages": 3 }), 2, true)]
        #[case::index_before_page_count_is_not_final(json!({ "content": [{ "pubId": "D-1" }], "pages": 3 }), 1, false)]
        #[case::last_false_is_not_final(json!({ "content": [{ "pubId": "D-1" }], "pages": 3, "last": false }), 0, false)]
        #[case::no_markers_is_not_final(json!({ "content": [{ "pubId": "D-1" }] }), 7, false)]
        fn detects_end(#[case] body: Value, #[case] index: u64, #[case] last: bool) {
            assert_eq!(is_final_page(&page(body), index), last);
        }

        #[rstest]
        #[case::one_before_cap(MAX_SCAN_PAGES - 2, false)]
        #[case::at_cap(MAX_SCAN_PAGES - 1, true)]
        fn stops_at_scan_cap_without_end_markers(#[case] index: u64, #[case] last: bool) {
            let endless = page(json!({ "content": [{ "pubId": "D-1" }] }));

            assert_eq!(is_final_page(&endless, index), last);
        }
    }

    mod list_order {
        use rstest::rstest;
        use serde_json::{Value, json};

        use crate::poller::{ListOrder, list_order};

        const EARLY: &str = "2026-07-01 10:00:00";
        const LATE: &str = "2026-07-01 11:00:00";

        fn created(stamps: &[&str]) -> Vec<Value> {
            stamps.iter().map(|at| json!({ "createdAt": at })).collect()
        }

        #[rstest]
        #[case::newest_first(created(&[LATE, EARLY]), Some(ListOrder::NewestFirst))]
        #[case::oldest_first(created(&[EARLY, LATE]), Some(ListOrder::OldestFirst))]
        #[case::equal_stamps_is_none(created(&[EARLY, EARLY]), None)]
        #[case::single_item_is_none(created(&[EARLY]), None)]
        #[case::empty_is_none(Vec::new(), None)]
        #[case::skips_unreadable_leading_stamp(created(&["not a date", LATE, EARLY]), Some(ListOrder::NewestFirst))]
        #[case::non_string_stamp_is_none(vec![json!({ "createdAt": 7 }), json!({ "createdAt": EARLY })], None)]
        fn compares_outer_readable_stamps(
            #[case] items: Vec<Value>,
            #[case] order: Option<ListOrder>,
        ) {
            assert_eq!(list_order(&items), order);
        }
    }

    mod expected_arrivals {
        use rstest::rstest;

        use crate::poller::expected_arrivals;

        #[rstest]
        #[case::shrunk_expects_one(44, 45, 1)]
        #[case::unchanged_expects_none(45, 45, 0)]
        #[case::grown_by_one(46, 45, 1)]
        #[case::grown_by_many(70, 45, 25)]
        fn from_total_change(#[case] total: u64, #[case] known: u64, #[case] expected: u64) {
            assert_eq!(expected_arrivals(total, known), expected);
        }
    }

    mod walk_after_first_page {
        use rstest::rstest;

        use crate::poller::{ListOrder, walk_after_first_page};

        #[rstest]
        #[case::newest_first_forward(Some(ListOrder::NewestFirst), vec![1, 2, 3])]
        #[case::oldest_first_backward(Some(ListOrder::OldestFirst), vec![3, 2, 1])]
        #[case::unknown_backward(None, vec![3, 2, 1])]
        fn direction_follows_order(#[case] order: Option<ListOrder>, #[case] walk: Vec<u64>) {
            assert_eq!(walk_after_first_page(order, 4), walk);
        }

        #[test]
        fn is_empty_for_single_page() {
            assert!(walk_after_first_page(None, 1).is_empty());
        }
    }

    mod items_before_arrivals {
        use rstest::rstest;

        use crate::poller::items_before_arrivals;

        #[rstest]
        #[case::partial_last_page(45, 2, 5)]
        #[case::page_before_end(40, 1, 20)]
        #[case::exact_end(40, 2, 0)]
        #[case::one_past_full_page(41, 2, 1)]
        #[case::page_past_total_saturates(45, 3, 0)]
        #[case::empty_list(0, 0, 0)]
        fn counts_pre_baseline_items(#[case] total: u64, #[case] page: u64, #[case] kept: usize) {
            assert_eq!(items_before_arrivals(total, page), kept);
        }
    }
}
