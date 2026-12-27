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

#[cfg(test)]
mod tests {
    use forge_types::VerbatimText;
    use rstest::rstest;

    use super::*;

    const SAVED: &str = "jar-saved";
    const OTHER: &str = "jar-other";

    fn targets(ids: &[&str]) -> Vec<SetupTarget> {
        ids.iter()
            .map(|id| SetupTarget {
                id: (*id).to_owned(),
                title: VerbatimText::new(*id).into(),
                details: Vec::new(),
            })
            .collect()
    }

    fn saved_pick() -> TargetPick {
        TargetPick {
            saved: Some(SAVED.to_owned()),
            ..TargetPick::default()
        }
    }

    fn offered(source: TargetSource, picked: Option<&str>) -> TargetPick {
        let mut pick = saved_pick();
        pick.offer(source, targets(&[SAVED, OTHER]));
        pick.picked = picked.map(str::to_owned);
        pick
    }

    mod offer {
        use super::*;

        #[rstest]
        #[case::saved_target_listed(&[OTHER, SAVED], Some(SAVED))]
        #[case::only_target(&[OTHER], Some(OTHER))]
        #[case::choice_between_unsaved(&[OTHER, "jar-third"], None)]
        #[case::nothing_listed(&[], None)]
        fn preselects_saved_or_only_target(
            #[case] listed: &[&str],
            #[case] expected: Option<&str>,
        ) {
            let mut pick = saved_pick();

            pick.offer(TargetSource::Stored, targets(listed));

            assert_eq!(pick.picked.as_deref(), expected);
        }
    }

    mod drop_pasted {
        use super::*;

        #[rstest]
        #[case::pasted(TargetSource::Pasted, true)]
        #[case::stored(TargetSource::Stored, false)]
        fn clears_only_pasted_listing(#[case] source: TargetSource, #[case] cleared: bool) {
            let mut pick = saved_pick();
            pick.offer(source, targets(&[OTHER]));

            pick.drop_pasted();

            assert_eq!(pick.offered.is_empty(), cleared);
        }
    }

    mod can_commit {
        use super::*;

        #[rstest]
        #[case::saved_target_again(TargetSource::Stored, Some(SAVED), false, true, false)]
        #[case::other_target_of_saved_secret(TargetSource::Stored, Some(OTHER), false, true, true)]
        #[case::nothing_picked(TargetSource::Stored, None, false, true, false)]
        #[case::stored_listing_without_stored_secret(
            TargetSource::Stored,
            Some(OTHER),
            false,
            false,
            false
        )]
        #[case::new_secret_for_saved_target(TargetSource::Pasted, Some(SAVED), true, true, true)]
        #[case::pasted_listing_after_secret_cleared(
            TargetSource::Pasted,
            Some(OTHER),
            false,
            true,
            false
        )]
        fn needs_secret_and_change(
            #[case] source: TargetSource,
            #[case] picked: Option<&str>,
            #[case] secret_typed: bool,
            #[case] secret_stored: bool,
            #[case] expected: bool,
        ) {
            assert_eq!(
                offered(source, picked).can_commit(secret_typed, secret_stored),
                expected
            );
        }

        #[test]
        fn refuses_without_listing() {
            let mut pick = saved_pick();
            pick.pick(OTHER.to_owned());

            assert!(!pick.can_commit(true, true));
        }
    }

    #[rstest]
    #[case::pasted(TargetSource::Pasted, false)]
    #[case::stored(TargetSource::Stored, true)]
    fn reuses_stored_secret_unless_listing_was_pasted(
        #[case] source: TargetSource,
        #[case] expected: bool,
    ) {
        assert_eq!(offered(source, None).reuses_stored_secret(), expected);
    }
}
