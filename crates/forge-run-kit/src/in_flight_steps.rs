use std::collections::HashSet;

#[derive(Default)]
pub struct InFlightSteps {
    running: HashSet<(String, String)>,
}

impl InFlightSteps {
    pub fn try_begin(&mut self, row: &str, kind: &str) -> bool {
        self.running.insert((row.to_owned(), kind.to_owned()))
    }

    pub fn finish(&mut self, row: &str, kind: &str) {
        self.running.remove(&(row.to_owned(), kind.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const ROW: &str = "row-1";
    const KIND: &str = "obs.scene.switch";

    fn running_step() -> InFlightSteps {
        let mut steps = InFlightSteps::default();
        steps.try_begin(ROW, KIND);
        steps
    }

    mod try_begin {
        use super::*;

        #[test]
        fn admits_idle_step() {
            assert!(InFlightSteps::default().try_begin(ROW, KIND));
        }

        #[test]
        fn refuses_same_step_on_same_row_while_running() {
            assert!(!running_step().try_begin(ROW, KIND));
        }

        #[rstest]
        #[case::other_row("row-2", KIND)]
        #[case::other_step_kind(ROW, "obs.source.toggle")]
        fn admits_step_beside_running_one(#[case] row: &str, #[case] kind: &str) {
            assert!(running_step().try_begin(row, kind));
        }
    }

    mod finish {
        use super::*;

        #[test]
        fn readmits_step_on_same_row() {
            let mut steps = running_step();

            steps.finish(ROW, KIND);

            assert!(steps.try_begin(ROW, KIND));
        }

        #[rstest]
        #[case::other_step_kind(ROW, "obs.source.toggle")]
        #[case::other_row("row-2", KIND)]
        #[case::never_started("row-9", "never.started")]
        fn keeps_running_step_blocked_when_finishing_idle_step(
            #[case] row: &str,
            #[case] kind: &str,
        ) {
            let mut steps = running_step();

            steps.finish(row, kind);

            assert!(!steps.try_begin(ROW, KIND));
        }
    }
}
