use std::collections::BTreeSet;

const FIRST_COPY_NUMBER: u32 = 2;

#[derive(Debug, Default)]
pub(crate) struct NameBook {
    taken: BTreeSet<String>,
}

impl NameBook {
    pub(crate) fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            taken: names.into_iter().map(str::to_owned).collect(),
        }
    }

    pub(crate) fn is_taken(&self, name: &str) -> bool {
        self.taken.contains(name)
    }

    pub(crate) fn claim(&mut self, name: &str) {
        self.taken.insert(name.to_owned());
    }

    pub(crate) fn claim_copy(&mut self, base: &str) -> String {
        let copy = (FIRST_COPY_NUMBER..=u32::MAX)
            .map(|number| format!("{base} ({number})"))
            .find(|candidate| !self.taken.contains(candidate))
            .unwrap_or_else(|| format!("{base} ({})", ulid::Ulid::generate()));
        self.claim(&copy);
        copy
    }
}

#[cfg(test)]
mod tests {
    mod claim_copy {
        use rstest::rstest;

        use super::super::*;

        #[rstest]
        #[case::only_original(&["Alert"], "Alert (2)")]
        #[case::two_taken(&["Alert", "Alert (2)"], "Alert (3)")]
        #[case::gap_at_two(&["Alert", "Alert (3)"], "Alert (2)")]
        #[case::two_and_three_taken(&["Alert", "Alert (2)", "Alert (3)"], "Alert (4)")]
        fn takes_first_free_number_from_two(#[case] taken: &[&str], #[case] expected: &str) {
            let mut book = NameBook::new(taken.iter().copied());

            assert_eq!(book.claim_copy("Alert"), expected);
        }

        #[test]
        fn never_returns_same_name_twice() {
            let mut book = NameBook::new(["Alert"]);

            let first = book.claim_copy("Alert");

            assert_ne!(book.claim_copy("Alert"), first);
        }

        #[test]
        fn marks_claimed_name_taken() {
            let mut book = NameBook::new(["Alert"]);

            let claimed = book.claim_copy("Alert");

            assert!(book.is_taken(&claimed));
        }

        #[test]
        fn numbers_whole_name_when_name_already_numbered() {
            let mut book = NameBook::new(["Alert (2)"]);

            assert_eq!(book.claim_copy("Alert (2)"), "Alert (2) (2)");
        }
    }
}
