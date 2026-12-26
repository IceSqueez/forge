use forge_integration_presence::BadgeKind;

use forge_audience_state::FollowKnowledgeHandle;
use forge_components::{DateShape, ForgePalette, fmt_display, tr};
use forge_platform_core::FollowStatus;
use forge_types::{IntegrationId, PlatformId};
use gpui::{Context, Rgba, SharedString, Task};

use super::INFINITY_GLYPH;
use super::viewer_drawer::ViewerDrawer;
use crate::chat_author::{AuthorHandle, AuthorKey};
use crate::chat_drawer::{DASH, displayed_viewer};
use forge_host::integration_catalog::chat_limits;
use forge_host::integrations::BuiltinRegistry;

struct FollowRequest {
    builtin: IntegrationId,
    viewer_id: SharedString,
}

fn follow_request(key: &AuthorKey) -> Option<FollowRequest> {
    let AuthorHandle::ViewerId(viewer_id) = &key.handle else {
        return None;
    };
    shows_follow(key.platform).then(|| FollowRequest {
        builtin: key.platform.integration_id(),
        viewer_id: viewer_id.clone(),
    })
}

fn shows_follow(platform: PlatformId) -> bool {
    chat_limits(platform).follow_lookup
}

pub(crate) fn follow_display(
    platform: PlatformId,
    role: Option<BadgeKind>,
    status: Option<FollowStatus>,
    palette: &ForgePalette,
) -> Option<(SharedString, Rgba)> {
    if !shows_follow(platform) {
        return None;
    }
    if role == Some(BadgeKind::Broadcaster) {
        return Some((INFINITY_GLYPH.into(), palette.text_primary));
    }
    Some(match status {
        Some(FollowStatus::FollowedSince(since)) => (
            fmt_display(DateShape::Date, since).into(),
            palette.text_primary,
        ),
        Some(FollowStatus::NotFollowing) => {
            (tr!("chat_follow_not_following").into(), palette.text_muted)
        }
        Some(FollowStatus::Hidden) => (tr!("chat_follow_hidden").into(), palette.text_muted),
        Some(FollowStatus::Unavailable) | None => (DASH.into(), palette.text_faint),
    })
}

struct FollowSource {
    builtins: BuiltinRegistry,
    knowledge: FollowKnowledgeHandle,
}

#[derive(Default)]
pub(crate) struct DisplayedFollow {
    source: Option<FollowSource>,
    viewer: Option<AuthorKey>,
    status: Option<FollowStatus>,
    _peek: Option<Task<()>>,
    _resolve: Option<Task<()>>,
    _changes: Option<Task<()>>,
}

impl DisplayedFollow {
    pub(crate) fn status_of(&self, key: &AuthorKey) -> Option<FollowStatus> {
        if self.viewer.as_ref() == Some(key) {
            self.status
        } else {
            None
        }
    }

    fn retarget(&mut self, viewer: Option<AuthorKey>) -> bool {
        if self.viewer == viewer {
            return false;
        }
        self.viewer = viewer;
        self.status = None;
        true
    }

    fn settle(&mut self, key: &AuthorKey, status: Option<FollowStatus>) -> bool {
        if self.viewer.as_ref() != Some(key) || self.status == status {
            return false;
        }
        self.status = status;
        true
    }
}

impl ViewerDrawer {
    pub(super) fn set_follow_knowledge(
        &mut self,
        builtins: BuiltinRegistry,
        knowledge: FollowKnowledgeHandle,
        cx: &mut Context<Self>,
    ) {
        let mut changes = knowledge.changes();
        self.follows.source = Some(FollowSource {
            builtins,
            knowledge,
        });
        self.follows._changes = Some(cx.spawn(async move |this, cx| {
            while changes.changed().await {
                if this
                    .update(cx, |this, cx| this.peek_displayed_follow(cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.follows.viewer = None;
        self.sync_displayed_follow(cx);
    }

    pub(super) fn sync_displayed_follow(&mut self, cx: &mut Context<Self>) {
        let displayed =
            displayed_viewer(self.selected_viewer.as_ref(), self.feed.read(cx).authors());
        if self.follows.retarget(displayed) {
            self.peek_displayed_follow(cx);
            cx.notify();
        }
    }

    fn peek_displayed_follow(&mut self, cx: &mut Context<Self>) {
        let Some(source) = &self.follows.source else {
            return;
        };
        let Some(key) = self.follows.viewer.clone() else {
            return;
        };
        let Some(request) = follow_request(&key) else {
            return;
        };
        let knowledge = source.knowledge.clone();
        let platform = key.platform;
        let reply = forge_ui_base::on_runtime(&self.services.rt_handle, async move {
            knowledge.peek(platform, &request.viewer_id).await
        });
        self.follows._peek = Some(cx.spawn(async move |this, cx| {
            let Ok(status) = reply.await else {
                return;
            };
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                if this.follows.settle(&key, status) {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn request_selected_follow(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.selected_viewer.clone() {
            self.resolve_follow(key, cx);
        }
    }

    fn resolve_follow(&mut self, key: AuthorKey, cx: &mut Context<Self>) {
        let Some(source) = &self.follows.source else {
            return;
        };
        let Some(request) = follow_request(&key) else {
            return;
        };
        let role = self
            .feed
            .read(cx)
            .authors()
            .get(&key)
            .and_then(|activity| activity.role);
        if role == Some(BadgeKind::Broadcaster) || !self.platform_running(key.platform, cx) {
            return;
        }
        let builtins = source.builtins.clone();
        let knowledge = source.knowledge.clone();
        let platform = key.platform;
        let reply = forge_ui_base::on_runtime(&self.services.rt_handle, async move {
            let lookup = builtins
                .get(&request.builtin)
                .and_then(|object| object.follow);
            match lookup {
                Some(lookup) => {
                    knowledge
                        .resolve(platform, &request.viewer_id, lookup.as_ref())
                        .await
                }
                None => FollowStatus::Unavailable,
            }
        });
        self.follows._resolve = Some(cx.spawn(async move |this, cx| {
            let Ok(status) = reply.await else {
                return;
            };
            if status == FollowStatus::Unavailable {
                return;
            }
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                if this.follows.settle(&key, Some(status)) {
                    cx.notify();
                }
            });
        }));
    }
}
