use forge_awake::{Aspect, AspectState, AwakeStatus};
use forge_components::tr;
use forge_types::MessageRef;

use crate::user_text::resolve_message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwakeTone {
    Normal,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwakeIndicator {
    pub tone: AwakeTone,
    pub details: Vec<String>,
}

#[derive(Default)]
pub struct AwakeState {
    status: Option<AwakeStatus>,
}

impl AwakeState {
    pub fn apply(&mut self, status: AwakeStatus) -> bool {
        if self.status.as_ref() == Some(&status) {
            return false;
        }
        self.status = Some(status);
        true
    }

    pub fn enabled(&self) -> Option<bool> {
        self.status.as_ref().map(|status| status.enabled())
    }

    pub fn indicator(&self) -> Option<AwakeIndicator> {
        let status = self.status.as_ref().filter(|status| status.enabled())?;
        let held: Vec<Aspect> = Aspect::ALL
            .into_iter()
            .filter(|aspect| *status.aspect(*aspect) == AspectState::Held)
            .collect();
        let refused: Vec<(Aspect, &MessageRef)> = Aspect::ALL
            .into_iter()
            .filter_map(|aspect| match status.aspect(aspect) {
                AspectState::Unavailable { reason } => Some((aspect, reason)),
                _ => None,
            })
            .collect();

        let headline = match held.as_slice() {
            [] if refused.is_empty() => tr!("stay_awake_tooltip_starting"),
            [] => tr!("stay_awake_tooltip_inactive"),
            [Aspect::Display] => tr!("stay_awake_tooltip_display_only"),
            [Aspect::System] => tr!("stay_awake_tooltip_system_only"),
            _ => tr!("stay_awake_tooltip_both"),
        };
        let mut details = vec![headline];
        details.extend(refused.iter().map(|(aspect, reason)| {
            let reason = resolve_message(reason).inline();
            match aspect {
                Aspect::Display => tr!("stay_awake_tooltip_display_refused", reason = reason),
                Aspect::System => tr!("stay_awake_tooltip_system_refused", reason = reason),
            }
        }));
        let tone = if refused.is_empty() {
            AwakeTone::Normal
        } else {
            AwakeTone::Warning
        };
        Some(AwakeIndicator { tone, details })
    }
}

#[cfg(test)]
mod tests {
    use forge_types::UPSTREAM_FAILURE;
    use rstest::rstest;

    use super::*;

    fn status(enabled: bool, display: AspectState, system: AspectState) -> AwakeStatus {
        AwakeStatus::new(enabled, display, system)
    }

    fn held() -> AwakeStatus {
        status(true, AspectState::Held, AspectState::Held)
    }

    fn refused() -> AspectState {
        AspectState::Unavailable {
            reason: MessageRef::new(UPSTREAM_FAILURE),
        }
    }

    fn indicator_of(status: AwakeStatus) -> Option<AwakeIndicator> {
        let mut state = AwakeState::default();
        state.apply(status);
        state.indicator()
    }

    mod apply {
        use super::*;

        #[test]
        fn reports_change_for_first_status() {
            let mut state = AwakeState::default();

            assert!(state.apply(held()));
        }

        #[test]
        fn reports_no_change_for_same_status() {
            let mut state = AwakeState::default();
            state.apply(held());

            assert!(!state.apply(held()));
        }

        #[test]
        fn reports_change_for_different_status() {
            let mut state = AwakeState::default();
            state.apply(held());

            assert!(state.apply(status(false, AspectState::Off, AspectState::Off)));
        }
    }

    mod indicator {
        use super::*;

        #[rstest]
        #[case::no_status(None)]
        #[case::switched_off(Some(status(false, AspectState::Held, AspectState::Held)))]
        fn absent(#[case] applied: Option<AwakeStatus>) {
            let mut state = AwakeState::default();
            if let Some(applied) = applied {
                state.apply(applied);
            }

            assert_eq!(state.indicator(), None);
        }

        #[rstest]
        #[case::both_held(AspectState::Held, AspectState::Held, AwakeTone::Normal)]
        #[case::both_pending(AspectState::Pending, AspectState::Pending, AwakeTone::Normal)]
        #[case::one_refused(AspectState::Held, refused(), AwakeTone::Warning)]
        #[case::both_refused(refused(), refused(), AwakeTone::Warning)]
        fn warns_only_when_aspect_refused(
            #[case] display: AspectState,
            #[case] system: AspectState,
            #[case] tone: AwakeTone,
        ) {
            let indicator = indicator_of(status(true, display, system)).expect("enabled");

            assert_eq!(indicator.tone, tone);
        }

        #[rstest]
        #[case::both_held(AspectState::Held, AspectState::Held, 1)]
        #[case::both_pending(AspectState::Pending, AspectState::Pending, 1)]
        #[case::one_refused(AspectState::Held, refused(), 2)]
        #[case::both_refused(refused(), refused(), 3)]
        fn adds_detail_per_refusal(
            #[case] display: AspectState,
            #[case] system: AspectState,
            #[case] detail_count: usize,
        ) {
            let indicator = indicator_of(status(true, display, system)).expect("enabled");

            assert_eq!(indicator.details.len(), detail_count);
        }

        #[rstest]
        #[case::both_held(AspectState::Held, AspectState::Held, "stay_awake_tooltip_both")]
        #[case::display_only(
            AspectState::Held,
            AspectState::Pending,
            "stay_awake_tooltip_display_only"
        )]
        #[case::system_only(
            AspectState::Pending,
            AspectState::Held,
            "stay_awake_tooltip_system_only"
        )]
        #[case::starting(
            AspectState::Pending,
            AspectState::Pending,
            "stay_awake_tooltip_starting"
        )]
        #[case::inactive(refused(), refused(), "stay_awake_tooltip_inactive")]
        fn headline_names_held_aspects(
            #[case] display: AspectState,
            #[case] system: AspectState,
            #[case] key: &str,
        ) {
            let indicator = indicator_of(status(true, display, system)).expect("enabled");

            assert_eq!(indicator.details[0], tr!(key));
        }
    }
}
