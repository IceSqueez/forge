use forge_types::PlatformId;

use gpui::SharedString;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AuthorHandle {
    ViewerId(SharedString),
    Name(SharedString),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AuthorKey {
    pub(crate) platform: PlatformId,
    pub(crate) handle: AuthorHandle,
}

impl AuthorKey {
    pub(crate) fn resolve(
        platform: PlatformId,
        viewer_id: Option<&SharedString>,
        name: &SharedString,
    ) -> Option<Self> {
        if name.is_empty() {
            return None;
        }
        let handle = match viewer_id.filter(|id| !id.is_empty()) {
            Some(id) => AuthorHandle::ViewerId(id.clone()),
            None => AuthorHandle::Name(name.clone()),
        };
        Some(Self { platform, handle })
    }

    pub(crate) fn by_viewer_id(platform: PlatformId, viewer_id: &str) -> Self {
        Self {
            platform,
            handle: AuthorHandle::ViewerId(SharedString::from(viewer_id.to_owned())),
        }
    }

    pub(crate) fn by_name(platform: PlatformId, name: &str) -> Self {
        Self {
            platform,
            handle: AuthorHandle::Name(SharedString::from(name.to_owned())),
        }
    }

    pub(crate) fn fallback_name(&self) -> Option<&SharedString> {
        match &self.handle {
            AuthorHandle::Name(name) => Some(name),
            AuthorHandle::ViewerId(_) => None,
        }
    }

    pub(crate) fn element_id(&self, prefix: &str) -> SharedString {
        let (kind, value) = match &self.handle {
            AuthorHandle::ViewerId(id) => ("id", id),
            AuthorHandle::Name(name) => ("name", name),
        };
        SharedString::from(format!(
            "{prefix}-{platform}-{kind}-{value}",
            platform = self.platform.as_str()
        ))
    }
}
