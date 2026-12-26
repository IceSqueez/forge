use forge_components::fmt_display_relative;
use forge_types::{Variant, VariantKind};
use gpui::SharedString;
use time::OffsetDateTime;

#[derive(Clone, Debug)]
pub(crate) struct Global {
    pub(crate) name: SharedString,
    pub(crate) value: Variant,
    pub(crate) persisted: bool,
    pub(crate) reads: u64,
    pub(crate) writes: u64,
    pub(crate) modified_at: OffsetDateTime,
}

impl Global {
    pub(crate) fn kind(&self) -> VariantKind {
        VariantKind::from_variant(&self.value)
    }

    pub(crate) fn modified_label(&self) -> String {
        fmt_display_relative(Some(self.modified_at))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum GlobalsFilter {
    #[default]
    All,
    Persisted,
    Session,
}

impl GlobalsFilter {
    pub(crate) fn keeps(self, global: &Global) -> bool {
        match self {
            GlobalsFilter::All => true,
            GlobalsFilter::Persisted => global.persisted,
            GlobalsFilter::Session => !global.persisted,
        }
    }
}

pub struct Globals {
    entries: Vec<Global>,
}

impl Globals {
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub(crate) fn set_all(&mut self, mut entries: Vec<Global>) {
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        self.entries = entries;
    }

    pub(crate) fn entries(&self) -> &[Global] {
        &self.entries
    }

    pub(crate) fn total(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn persisted_count(&self) -> usize {
        self.entries.iter().filter(|g| g.persisted).count()
    }

    pub(crate) fn session_count(&self) -> usize {
        self.total() - self.persisted_count()
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|g| g.name.as_ref() == name)
    }
}
