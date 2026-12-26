use forge_components::tr;
use forge_host::integration_catalog::viewer_step;
pub(crate) use forge_platform_core::ViewerAction;
use forge_platform_core::ViewerRef;
use forge_speak_queue::AliasKey;
use forge_types::{PlatformId, SubActionStep};

use crate::chat_author::{AuthorHandle, AuthorKey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ViewerTarget {
    pub(crate) platform: PlatformId,
    pub(crate) name: String,
    pub(crate) viewer_id: Option<String>,
}

impl ViewerTarget {
    pub(crate) fn new(key: &AuthorKey, name: impl Into<String>) -> Self {
        let viewer_id = match &key.handle {
            AuthorHandle::ViewerId(id) => Some(id.to_string()),
            AuthorHandle::Name(_) => None,
        };
        Self {
            platform: key.platform,
            name: name.into(),
            viewer_id,
        }
    }

    pub(crate) fn tts_alias_key(&self) -> Option<String> {
        let id = self
            .viewer_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())?;
        Some(AliasKey::new(Some(self.platform), id).to_stored())
    }

    pub(crate) fn builtin_id(&self) -> String {
        self.platform.as_str().to_owned()
    }

    pub(crate) fn supports(&self, action: &ViewerAction) -> bool {
        self.step(action).is_some()
    }

    pub(crate) fn can_whisper(&self) -> bool {
        self.supports(&ViewerAction::Whisper(String::new()))
    }

    pub(crate) fn label(&self, action: &ViewerAction) -> String {
        let name = self.name.as_str();
        match action {
            ViewerAction::Shoutout => tr!("viewer_step_shoutout", name = name),
            ViewerAction::Whisper(_) => tr!("viewer_step_whisper", name = name),
            ViewerAction::Timeout { .. } => tr!("viewer_step_timeout", name = name),
            ViewerAction::Ban => tr!("viewer_step_ban", name = name),
            ViewerAction::Unban => tr!("viewer_step_unban", name = name),
        }
    }

    pub(crate) fn step(&self, action: &ViewerAction) -> Option<SubActionStep> {
        let viewer = ViewerRef {
            name: &self.name,
            viewer_id: self.viewer_id.as_deref(),
        };
        let step = viewer_step(self.platform, viewer, action)?;
        Some(SubActionStep {
            kind_id: step.kind_id.to_owned(),
            config: step.config,
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: Some(self.label(action)),
        })
    }
}
