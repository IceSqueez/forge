#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GateSettings {
    pub(crate) threshold: f32,
    pub(crate) hold_nanos: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateEdge {
    Opened,
    Closed,
}

#[derive(Debug, Default)]
pub(crate) struct GateMachine {
    open: bool,
    last_loud_nanos: u64,
}

impl GateMachine {
    pub(crate) fn tick(
        &mut self,
        peak: f32,
        settings: GateSettings,
        now_nanos: u64,
    ) -> Option<GateEdge> {
        if peak >= settings.threshold {
            self.last_loud_nanos = now_nanos;
            let opened = !self.open;
            self.open = true;
            return opened.then_some(GateEdge::Opened);
        }

        let quiet_nanos = now_nanos.saturating_sub(self.last_loud_nanos);
        if self.open && quiet_nanos >= settings.hold_nanos {
            self.open = false;
            return Some(GateEdge::Closed);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const THRESHOLD: f32 = 0.5;
    const JUST_UNDER: f32 = f32::from_bits(THRESHOLD.to_bits() - 1);
    const SILENCE: f32 = 0.0;
    const HOLD: u64 = 100;
    const LAST_NANO: u64 = u64::MAX;

    const HOLDS: GateSettings = GateSettings {
        threshold: THRESHOLD,
        hold_nanos: HOLD,
    };
    const NO_HOLD: GateSettings = GateSettings {
        threshold: THRESHOLD,
        hold_nanos: 0,
    };
    const LONGEST_HOLD: GateSettings = GateSettings {
        threshold: THRESHOLD,
        hold_nanos: LAST_NANO,
    };
    const NAN_THRESHOLD: GateSettings = GateSettings {
        threshold: f32::NAN,
        hold_nanos: HOLD,
    };

    const OPENED: Option<GateEdge> = Some(GateEdge::Opened);
    const CLOSED: Option<GateEdge> = Some(GateEdge::Closed);

    type Tick = (f32, u64, Option<GateEdge>);

    fn assert_ticks(settings: GateSettings, ticks: &[Tick]) {
        let mut machine = GateMachine::default();
        for (step, (peak, now_nanos, edge)) in ticks.iter().enumerate() {
            assert_eq!(
                machine.tick(*peak, settings, *now_nanos),
                *edge,
                "step {step}, peak {peak} at {now_nanos}"
            );
        }
    }

    mod opening {
        use super::*;

        #[rstest]
        #[case::peak_at_threshold_opens(&[(THRESHOLD, 10, OPENED)])]
        #[case::peak_just_under_stays_closed(&[(JUST_UNDER, 10, None)])]
        #[case::silence_on_closed_gate_is_no_edge(&[(SILENCE, LAST_NANO, None)])]
        fn edge_follows_threshold(#[case] ticks: &[Tick]) {
            assert_ticks(HOLDS, ticks);
        }

        #[test]
        fn fires_once_while_peak_stays_loud() {
            assert_ticks(
                HOLDS,
                &[
                    (THRESHOLD, 10, OPENED),
                    (1.0, 11, None),
                    (THRESHOLD, 12, None),
                ],
            );
        }
    }

    mod closing {
        use super::*;

        #[rstest]
        #[case::one_nanosecond_short_holds_expiry_closes(&[
            (THRESHOLD, 100, OPENED),
            (SILENCE, 199, None),
            (SILENCE, 200, CLOSED),
        ])]
        #[case::loud_tick_restarts_hold(&[
            (THRESHOLD, 100, OPENED),
            (THRESHOLD, 150, None),
            (SILENCE, 249, None),
            (SILENCE, 250, CLOSED),
        ])]
        #[case::peak_just_under_keeps_original_hold(&[
            (THRESHOLD, 100, OPENED),
            (JUST_UNDER, 150, None),
            (SILENCE, 200, CLOSED),
        ])]
        #[case::clock_stepping_back_is_not_long_silence(&[
            (THRESHOLD, 100, OPENED),
            (SILENCE, 50, None),
        ])]
        fn closes_on_exact_nanosecond_hold_expires(#[case] ticks: &[Tick]) {
            assert_ticks(HOLDS, ticks);
        }

        #[test]
        fn fires_once_while_silence_continues() {
            assert_ticks(
                HOLDS,
                &[
                    (THRESHOLD, 100, OPENED),
                    (SILENCE, 200, CLOSED),
                    (SILENCE, 201, None),
                    (SILENCE, 100_000, None),
                ],
            );
        }

        #[test]
        fn reopens_on_first_loud_tick_after_closing() {
            assert_ticks(
                HOLDS,
                &[
                    (THRESHOLD, 100, OPENED),
                    (SILENCE, 200, CLOSED),
                    (THRESHOLD, 201, OPENED),
                ],
            );
        }

        #[test]
        fn zero_hold_closes_on_first_quiet_tick_at_same_instant() {
            assert_ticks(NO_HOLD, &[(THRESHOLD, 10, OPENED), (SILENCE, 10, CLOSED)]);
        }
    }

    mod clock_end {
        use super::*;

        #[rstest]
        #[case::longest_hold_outlasts_last_nanosecond(
            LONGEST_HOLD,
            &[(THRESHOLD, 1, OPENED), (SILENCE, LAST_NANO, None)],
        )]
        #[case::longest_hold_expires_on_last_nanosecond(
            LONGEST_HOLD,
            &[
                (THRESHOLD, 0, OPENED),
                (SILENCE, LAST_NANO - 1, None),
                (SILENCE, LAST_NANO, CLOSED),
            ],
        )]
        #[case::loud_tick_at_last_nanosecond_holds(
            HOLDS,
            &[(THRESHOLD, LAST_NANO, OPENED), (SILENCE, LAST_NANO, None)],
        )]
        fn hold_neither_wraps_nor_releases_early(
            #[case] settings: GateSettings,
            #[case] ticks: &[Tick],
        ) {
            assert_ticks(settings, ticks);
        }
    }

    mod nan {
        use super::*;

        #[rstest]
        #[case::peak_does_not_open(HOLDS, &[(f32::NAN, 10, None)])]
        #[case::peak_inside_hold_keeps_gate_open(
            HOLDS,
            &[(THRESHOLD, 100, OPENED), (f32::NAN, 150, None)],
        )]
        #[case::peak_does_not_restart_hold(
            HOLDS,
            &[
                (THRESHOLD, 100, OPENED),
                (f32::NAN, 150, None),
                (f32::NAN, 200, CLOSED),
            ],
        )]
        #[case::threshold_lets_nothing_through(
            NAN_THRESHOLD,
            &[(1.0, 10, None), (f32::INFINITY, 11, None)],
        )]
        fn counts_as_silence(#[case] settings: GateSettings, #[case] ticks: &[Tick]) {
            assert_ticks(settings, ticks);
        }
    }
}
