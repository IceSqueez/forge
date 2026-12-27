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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use forge_types::PlatformId;
    use gpui::SharedString;
    use rstest::rstest;

    use super::{AuthorHandle, AuthorKey};

    #[rstest]
    #[case::viewer_id(Some("u1"), "alice", Some(AuthorHandle::ViewerId("u1".into())))]
    #[case::name_only(None, "alice", Some(AuthorHandle::Name("alice".into())))]
    #[case::empty_viewer_id_falls_back_to_name(Some(""), "alice", Some(AuthorHandle::Name("alice".into())))]
    #[case::id_without_name(Some("u1"), "", None)]
    #[case::nothing(None, "", None)]
    fn resolve_picks_handle(
        #[case] viewer_id: Option<&str>,
        #[case] name: &str,
        #[case] expected: Option<AuthorHandle>,
    ) {
        let viewer_id = viewer_id.map(SharedString::from);

        let resolved = AuthorKey::resolve(
            PlatformId::Kick,
            viewer_id.as_ref(),
            &SharedString::from(name),
        );

        assert_eq!(
            resolved,
            expected.map(|handle| AuthorKey {
                platform: PlatformId::Kick,
                handle,
            })
        );
    }

    #[test]
    fn element_id_is_unique_per_platform_with_handle_kind() {
        let keys = [
            AuthorKey::by_viewer_id(PlatformId::Twitch, "alice"),
            AuthorKey::by_name(PlatformId::Twitch, "alice"),
            AuthorKey::by_viewer_id(PlatformId::Kick, "alice"),
            AuthorKey::by_name(PlatformId::Kick, "alice"),
            AuthorKey::by_name(PlatformId::YouTube, "alice"),
        ];

        let ids: HashSet<SharedString> = keys.iter().map(|key| key.element_id("row")).collect();

        assert_eq!(ids.len(), keys.len());
    }
}
