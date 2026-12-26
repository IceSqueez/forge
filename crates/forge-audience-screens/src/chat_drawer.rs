use forge_integration_presence::BadgeKind;
use std::collections::HashMap;

use forge_components::{ForgePalette, fmt_display_relative, hash_accent};
use forge_storage::Viewer;
use forge_types::PlatformId;
use gpui::{Rgba, SharedString};
use time::OffsetDateTime;

use crate::chat_author::AuthorKey;
use crate::chat_feed::{AuthorActivity, AuthorIndex};
use crate::chat_viewer_messages::ViewerMessages;

pub(crate) const DASH: &str = "-";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubStatus {
    Unlimited,
    Subscribed,
    None,
}

pub(crate) struct ViewerSummary {
    pub(crate) key: AuthorKey,
    pub(crate) username: String,
    pub(crate) role: Option<BadgeKind>,
    pub(crate) message_count: u64,
    last_seen_at: OffsetDateTime,
    pub(crate) avatar_letter: char,
    pub(crate) avatar_color: Rgba,
    pub(crate) sub: SubStatus,
}

impl ViewerSummary {
    pub(crate) fn last_seen_label(&self) -> String {
        fmt_display_relative(Some(self.last_seen_at))
    }
}

pub(crate) fn drawer_matches(username: &str, search: &str) -> bool {
    forge_components::contains_folded(username, search)
}

fn sub_status(role: Option<BadgeKind>) -> SubStatus {
    match role {
        Some(BadgeKind::Broadcaster) => SubStatus::Unlimited,
        Some(BadgeKind::Subscriber | BadgeKind::Founder) => SubStatus::Subscribed,
        _ => SubStatus::None,
    }
}

#[derive(Default)]
pub(crate) struct ViewerDirectory {
    viewers: Vec<Viewer>,
    by_key: HashMap<AuthorKey, usize>,
}

impl ViewerDirectory {
    #[cfg(test)]
    pub(crate) fn new(viewers: Vec<Viewer>) -> Self {
        let mut by_key = HashMap::with_capacity(viewers.len());
        for (ix, viewer) in viewers.iter().enumerate() {
            let platform = viewer.platform;
            by_key
                .entry(AuthorKey::by_viewer_id(platform, &viewer.viewer_id))
                .or_insert(ix);
            by_key
                .entry(AuthorKey::by_name(platform, &viewer.username))
                .or_insert(ix);
        }
        Self { viewers, by_key }
    }

    pub(crate) fn absorb(&mut self, fresh: Vec<Viewer>) -> bool {
        let mut changed = false;
        for viewer in fresh {
            let id_key = AuthorKey::by_viewer_id(viewer.platform, &viewer.viewer_id);
            let name_key = AuthorKey::by_name(viewer.platform, &viewer.username);
            match self.by_key.get(&id_key).copied() {
                Some(ix) if self.viewers.get(ix) == Some(&viewer) => continue,
                Some(ix) => {
                    self.by_key.insert(name_key, ix);
                    if let Some(slot) = self.viewers.get_mut(ix) {
                        *slot = viewer;
                    }
                }
                None => {
                    let ix = self.viewers.len();
                    self.by_key.insert(id_key, ix);
                    self.by_key.insert(name_key, ix);
                    self.viewers.push(viewer);
                }
            }
            changed = true;
        }
        changed
    }

    pub(crate) fn forget_platform(&mut self, platform: PlatformId) -> bool {
        if !self
            .viewers
            .iter()
            .any(|viewer| viewer.platform == platform)
        {
            return false;
        }
        let kept: Vec<Viewer> = std::mem::take(&mut self.viewers)
            .into_iter()
            .filter(|viewer| viewer.platform != platform)
            .collect();
        self.by_key.clear();
        self.absorb(kept);
        true
    }

    fn get(&self, key: &AuthorKey) -> Option<&Viewer> {
        self.by_key.get(key).and_then(|ix| self.viewers.get(*ix))
    }
}

pub(crate) fn summary_from_activity(
    key: &AuthorKey,
    activity: &AuthorActivity,
    message_count: u64,
    palette: &ForgePalette,
) -> ViewerSummary {
    let username = activity.name.as_ref();
    let avatar_letter = username
        .chars()
        .next()
        .map_or('?', |c| c.to_ascii_uppercase());
    ViewerSummary {
        key: key.clone(),
        username: username.to_owned(),
        role: activity.role,
        message_count,
        last_seen_at: activity.last_received_at,
        avatar_letter,
        avatar_color: hash_accent(username, palette),
        sub: sub_status(activity.role),
    }
}

fn enrich_with_storage(mut summary: ViewerSummary, viewer: Option<&Viewer>) -> ViewerSummary {
    if let Some(v) = viewer {
        summary.last_seen_at = v.last_seen_at;
    }
    summary
}

pub(crate) fn author_summary(
    key: &AuthorKey,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
    messages: &ViewerMessages,
    palette: &ForgePalette,
) -> Option<ViewerSummary> {
    let activity = authors.get(key)?;
    Some(enrich_with_storage(
        summary_from_activity(key, activity, messages.count(key), palette),
        directory.get(key),
    ))
}

pub(crate) fn selected_summary(
    selected: Option<&AuthorKey>,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
    messages: &ViewerMessages,
    palette: &ForgePalette,
) -> Option<ViewerSummary> {
    let key = displayed_viewer(selected, authors)?;
    author_summary(&key, authors, directory, messages, palette)
}

pub(crate) fn displayed_viewer(
    selected: Option<&AuthorKey>,
    authors: &AuthorIndex,
) -> Option<AuthorKey> {
    selected
        .filter(|key| authors.get(key).is_some())
        .or_else(|| authors.newest().map(|(newest, _)| newest))
        .cloned()
}

pub(crate) fn current_name(
    key: &AuthorKey,
    authors: &AuthorIndex,
    directory: &ViewerDirectory,
) -> Option<SharedString> {
    authors
        .get(key)
        .map(|activity| activity.name.clone())
        .or_else(|| {
            directory
                .get(key)
                .map(|viewer| SharedString::from(viewer.username.clone()))
        })
        .or_else(|| key.fallback_name().cloned())
}
