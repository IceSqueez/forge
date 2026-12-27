use forge_platform_core::SetupTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetSource {
    Pasted,
    Stored,
}

#[derive(Debug, Default)]
pub(super) struct TargetPick {
    pub(super) offered: Vec<SetupTarget>,
    pub(super) source: Option<TargetSource>,
    pub(super) picked: Option<String>,
    pub(super) saved: Option<String>,
}

impl TargetPick {
    pub(super) fn offer(&mut self, source: TargetSource, targets: Vec<SetupTarget>) {
        let keep = self
            .saved
            .clone()
            .filter(|saved| targets.iter().any(|target| &target.id == saved));
        let only = match targets.as_slice() {
            [target] => Some(target.id.clone()),
            _ => None,
        };
        self.picked = keep.or(only);
        self.offered = targets;
        self.source = Some(source);
    }

    pub(super) fn drop_pasted(&mut self) {
        if self.source == Some(TargetSource::Pasted) {
            self.offered.clear();
            self.source = None;
            self.picked = None;
        }
    }

    pub(super) fn pick(&mut self, id: String) {
        self.picked = Some(id);
    }

    pub(super) fn shown(&self) -> Option<&String> {
        self.picked.as_ref().or(self.saved.as_ref())
    }

    pub(super) fn reuses_stored_secret(&self) -> bool {
        self.source != Some(TargetSource::Pasted)
    }

    pub(super) fn can_commit(&self, secret_typed: bool, secret_stored: bool) -> bool {
        let Some(picked) = &self.picked else {
            return false;
        };
        let changes_something =
            self.source == Some(TargetSource::Pasted) || self.saved.as_ref() != Some(picked);
        match self.source {
            Some(TargetSource::Pasted) => secret_typed && changes_something,
            Some(TargetSource::Stored) => secret_stored && changes_something,
            None => false,
        }
    }
}
