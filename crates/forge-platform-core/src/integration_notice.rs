use forge_types::MessageCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeSurface {
    Detail,
    SignIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Warning,
    Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeSegment {
    Text(MessageCode),
    Link {
        label: MessageCode,
        url: &'static str,
    },
}

impl NoticeSegment {
    pub const fn text(&self) -> &MessageCode {
        match self {
            Self::Text(text) => text,
            Self::Link { label, .. } => label,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationNotice {
    pub kind: NoticeKind,
    pub surfaces: &'static [NoticeSurface],
    pub headline: Option<MessageCode>,
    pub summary: Option<MessageCode>,
    pub body: &'static [NoticeSegment],
}

impl IntegrationNotice {
    pub fn applies_to(&self, surface: NoticeSurface) -> bool {
        self.surfaces.contains(&surface)
    }
}
