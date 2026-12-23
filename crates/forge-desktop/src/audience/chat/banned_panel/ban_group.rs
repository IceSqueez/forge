use forge_host::integration_catalog::chat_limits;
use forge_platform_core::BanListScope;
use forge_platform_core::{
    BanEntry, BanListOutcome, BanListSource, BanListUnavailable, BanPageToken, UnbanAbility,
};
use forge_types::PlatformId;
use gpui::{Task, UniformListScrollHandle};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::audience::chat::restrictions::ListingTicket;
use crate::audience::chat::viewer_actions::{ViewerAction, ViewerTarget};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UnbanState {
    Idle,
    Running,
    Failed(String),
}

#[derive(Debug)]
pub(crate) struct BanRow {
    pub(crate) entry: BanEntry,
    pub(crate) unban: UnbanState,
}

impl BanRow {
    pub(super) fn listed(entry: BanEntry) -> Self {
        Self {
            entry,
            unban: UnbanState::Idle,
        }
    }

    pub(super) fn target(&self, platform: PlatformId) -> ViewerTarget {
        ViewerTarget {
            platform,
            name: self.entry.name.clone(),
            viewer_id: Some(self.entry.viewer_id.clone()),
        }
    }

    pub(crate) fn can_unban(&self, platform: PlatformId) -> bool {
        self.entry.unban == UnbanAbility::Allowed
            && self.unban != UnbanState::Running
            && self.target(platform).supports(&ViewerAction::Unban)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GroupStatus {
    Loading,
    Unavailable(BanListUnavailable),
    Loaded,
}

#[derive(Debug)]
pub(crate) enum ListResult {
    Page {
        rows: Vec<BanRow>,
        next: Option<BanPageToken>,
    },
    Unavailable(BanListUnavailable),
}

impl ListResult {
    pub(super) fn of(outcome: BanListOutcome) -> Self {
        match outcome {
            BanListOutcome::Page(page) => Self::Page {
                rows: page.entries.into_iter().map(BanRow::listed).collect(),
                next: page.next,
            },
            BanListOutcome::Unavailable(reason) => Self::Unavailable(reason),
        }
    }
}

pub(crate) fn lists_only_what_forge_saw(platform: PlatformId) -> bool {
    chat_limits(platform).ban_list == BanListScope::SeenByForge
}

pub(crate) async fn list_pages(
    source: &dyn BanListSource,
    after: Option<BanPageToken>,
    depth: usize,
) -> ListResult {
    let mut rows: Vec<BanRow> = Vec::new();
    let mut listed: HashSet<String> = HashSet::new();
    let mut token = after;
    for fetched in 0..depth.max(1) {
        match ListResult::of(source.list_bans(token.as_ref()).await) {
            ListResult::Page { rows: page, next } => {
                for row in page {
                    if listed.insert(row.entry.viewer_id.clone()) {
                        rows.push(row);
                    }
                }
                token = next;
                if token.is_none() {
                    break;
                }
            }
            ListResult::Unavailable(reason) if fetched == 0 => {
                return ListResult::Unavailable(reason);
            }
            ListResult::Unavailable(_) => break,
        }
    }
    ListResult::Page { rows, next: token }
}

pub(crate) struct BanGroup {
    pub(crate) platform: PlatformId,
    pub(crate) status: GroupStatus,
    pub(crate) rows: Vec<BanRow>,
    pub(crate) next: Option<BanPageToken>,
    pub(crate) loading_more: bool,
    pub(crate) more_failed: Option<BanListUnavailable>,
    pub(crate) pages: usize,
    pub(crate) recently_unbanned: Vec<(String, Instant)>,
    pub(super) row_scroll: UniformListScrollHandle,
    pub(super) request_id: u64,
    pub(super) request_since: Option<ListingTicket>,
    pub(super) listed_since: Option<ListingTicket>,
    pub(super) _request: Option<Task<()>>,
    pub(super) _relist: Option<Task<()>>,
}

impl BanGroup {
    pub(super) fn new(platform: PlatformId) -> Self {
        Self {
            platform,
            status: GroupStatus::Loading,
            rows: Vec::new(),
            next: None,
            loading_more: false,
            more_failed: None,
            pages: 1,
            recently_unbanned: Vec::new(),
            row_scroll: UniformListScrollHandle::new(),
            request_id: 0,
            request_since: None,
            listed_since: None,
            _request: None,
            _relist: None,
        }
    }

    pub(super) fn row_mut(&mut self, viewer_id: &str) -> Option<&mut BanRow> {
        self.rows
            .iter_mut()
            .find(|row| row.entry.viewer_id == viewer_id)
    }

    fn replace_rows(&mut self, rows: Vec<BanRow>) {
        let mut previous: HashMap<String, UnbanState> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(|row| (row.entry.viewer_id, row.unban))
            .collect();
        self.rows = rows
            .into_iter()
            .map(|mut row| {
                if let Some(unban) = previous.remove(&row.entry.viewer_id) {
                    row.unban = unban;
                }
                row
            })
            .collect();
    }

    fn append_rows(&mut self, rows: Vec<BanRow>) {
        let mut listed: HashSet<String> = self
            .rows
            .iter()
            .map(|row| row.entry.viewer_id.clone())
            .collect();
        self.rows.extend(
            rows.into_iter()
                .filter(|row| listed.insert(row.entry.viewer_id.clone())),
        );
    }

    pub(crate) fn without_recent_unbans(&mut self, result: ListResult, now: Instant) -> ListResult {
        self.recently_unbanned.retain(|(_, until)| *until > now);
        match result {
            ListResult::Page { mut rows, next } => {
                rows.retain(|row| {
                    !self
                        .recently_unbanned
                        .iter()
                        .any(|(viewer_id, _)| *viewer_id == row.entry.viewer_id)
                });
                ListResult::Page { rows, next }
            }
            unavailable @ ListResult::Unavailable(_) => unavailable,
        }
    }

    pub(super) fn apply(&mut self, appending: bool, result: ListResult) {
        self.loading_more = false;
        match (result, appending) {
            (ListResult::Page { rows, next }, true) => {
                self.append_rows(rows);
                self.next = next;
                self.more_failed = None;
                self.pages += 1;
            }
            (ListResult::Page { rows, next }, false) => {
                self.listed_since = self.request_since;
                self.replace_rows(rows);
                self.next = next;
                self.more_failed = None;
                self.status = GroupStatus::Loaded;
            }
            (ListResult::Unavailable(reason), true) => {
                self.more_failed = Some(reason);
            }
            (ListResult::Unavailable(reason), false) => {
                self.rows.clear();
                self.next = None;
                self.more_failed = None;
                self.pages = 1;
                self.status = GroupStatus::Unavailable(reason);
            }
        }
    }
}
