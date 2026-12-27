use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use forge_types::{VARIANT_MAX_COLLECTION_LEN, VARIANT_MAX_DEPTH};
use rhai::debugger::{DebuggerCommand, DebuggerEvent};
use rhai::{Dynamic, EvalAltResult, EvalContext, Position};

const MAX_FRAME_DATA_BYTES: usize = 64 << 20;
const ENTRY_BYTES: usize = size_of::<Dynamic>();
const READ_SCRAMBLER: u32 = 0x9E37_79B9;
const SAMPLED_READ_SHIFT: u32 = 24;
const MAX_STEPS_BETWEEN_AUDITS: usize = 1 << 10;
const REFUSED_DATA_NAME: &str = "Script data";

#[derive(Default)]
struct AuditPacing {
    steps: AtomicU32,
    steps_to_skip: AtomicUsize,
    external_variables: AtomicUsize,
}

impl AuditPacing {
    fn is_due(&self) -> bool {
        let skipped = self.steps_to_skip.load(Ordering::Relaxed);
        if skipped > 0 {
            self.steps_to_skip.store(skipped - 1, Ordering::Relaxed);
            return false;
        }
        is_sampled(self.steps.fetch_add(1, Ordering::Relaxed))
    }

    fn rest_after(&self, spent_bytes: usize) {
        let visited = spent_bytes / ENTRY_BYTES;
        self.steps_to_skip
            .store(visited.min(MAX_STEPS_BETWEEN_AUDITS), Ordering::Relaxed);
    }
}

pub(crate) fn install_data_audit(engine: &mut rhai::Engine) {
    let pacing = AuditPacing::default();
    #[expect(
        deprecated,
        reason = "the debugger hook is only marked volatile upstream"
    )]
    engine.register_debugger(
        |_, debugger| debugger,
        move |context, event, _, _, _| {
            if matches!(event, DebuggerEvent::Start) {
                pacing
                    .external_variables
                    .store(context.scope().len(), Ordering::Relaxed);
            }
            if matches!(event, DebuggerEvent::Step) && pacing.is_due() {
                let mut bytes_left = MAX_FRAME_DATA_BYTES;
                let externals = pacing.external_variables.load(Ordering::Relaxed);
                if !frame_fits_budget(&context, externals, &mut bytes_left) {
                    return Err(data_too_large());
                }
                pacing.rest_after(MAX_FRAME_DATA_BYTES - bytes_left);
            }
            Ok(DebuggerCommand::StepInto)
        },
    );
}

fn data_too_large() -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorDataTooLarge(
        REFUSED_DATA_NAME.to_owned(),
        Position::NONE,
    ))
}

pub(crate) fn ensure_result_fits(value: &Dynamic) -> Result<(), Box<EvalAltResult>> {
    if value_fits(value, 0, &mut MAX_FRAME_DATA_BYTES.clone()) {
        Ok(())
    } else {
        Err(data_too_large())
    }
}

fn is_sampled(read: u32) -> bool {
    read.wrapping_mul(READ_SCRAMBLER) >> SAMPLED_READ_SHIFT == 0
}

fn frame_fits_budget(context: &EvalContext, externals: usize, bytes_left: &mut usize) -> bool {
    let bound_below = if context.call_level() == 0 {
        externals
    } else {
        0
    };
    let newest_index = context.scope().len().saturating_sub(1);
    context
        .scope()
        .iter_raw()
        .enumerate()
        .filter(|(from_newest, (_, is_constant, _))| {
            !is_constant || newest_index - from_newest >= bound_below
        })
        .map(|(_, (_, _, value))| value)
        .chain(context.this_ptr())
        .all(|value| value_fits(value, 0, bytes_left))
}

fn value_fits(value: &Dynamic, depth: u8, bytes_left: &mut usize) -> bool {
    if !(value.is_string() || value.is_array() || value.is_map()) {
        return true;
    }
    if let Ok(text) = value.as_immutable_string_ref() {
        return charge(bytes_left, text.len());
    }
    if let Ok(items) = value.as_array_ref() {
        return collection_fits(items.len(), depth, bytes_left)
            && items
                .iter()
                .all(|item| value_fits(item, depth + 1, bytes_left));
    }
    if let Ok(entries) = value.as_map_ref() {
        return collection_fits(entries.len(), depth, bytes_left)
            && entries.iter().all(|(key, item)| {
                charge(bytes_left, key.len()) && value_fits(item, depth + 1, bytes_left)
            });
    }
    true
}

fn collection_fits(len: usize, depth: u8, bytes_left: &mut usize) -> bool {
    depth <= VARIANT_MAX_DEPTH
        && len <= VARIANT_MAX_COLLECTION_LEN
        && charge(bytes_left, len * ENTRY_BYTES)
}

fn charge(bytes_left: &mut usize, bytes: usize) -> bool {
    match bytes_left.checked_sub(bytes) {
        Some(left) => {
            *bytes_left = left;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn array_of(len: usize) -> Dynamic {
        Dynamic::from_array(vec![Dynamic::UNIT; len])
    }

    fn map_of(len: usize) -> Dynamic {
        Dynamic::from_map(
            (0..len)
                .map(|i| (i.to_string().into(), Dynamic::UNIT))
                .collect(),
        )
    }

    fn nested_arrays(collections: usize) -> Dynamic {
        (1..collections).fold(array_of(0), |inner, _| Dynamic::from_array(vec![inner]))
    }

    fn fits(value: &Dynamic) -> bool {
        value_fits(value, 0, &mut MAX_FRAME_DATA_BYTES.clone())
    }

    #[rstest]
    #[case::array(array_of(VARIANT_MAX_COLLECTION_LEN))]
    #[case::map(map_of(VARIANT_MAX_COLLECTION_LEN))]
    fn collection_at_length_limit_fits(#[case] value: Dynamic) {
        assert!(fits(&value));
    }

    #[rstest]
    #[case::array(array_of(VARIANT_MAX_COLLECTION_LEN + 1))]
    #[case::map(map_of(VARIANT_MAX_COLLECTION_LEN + 1))]
    fn collection_past_length_limit_does_not_fit(#[case] value: Dynamic) {
        assert!(!fits(&value));
    }

    #[test]
    fn nesting_at_depth_limit_fits() {
        assert!(fits(&nested_arrays(usize::from(VARIANT_MAX_DEPTH) + 1)));
    }

    #[test]
    fn nesting_past_depth_limit_does_not_fit() {
        assert!(!fits(&nested_arrays(usize::from(VARIANT_MAX_DEPTH) + 2)));
    }

    #[test]
    fn collection_past_limit_is_found_at_any_depth() {
        let buried = Dynamic::from_array(vec![Dynamic::from_array(vec![array_of(
            VARIANT_MAX_COLLECTION_LEN + 1,
        )])]);

        assert!(!fits(&buried));
    }

    mod charge {
        use super::*;

        #[test]
        fn may_spend_whole_budget() {
            let mut left = 10;
            assert!(charge(&mut left, 10));
            assert_eq!(left, 0);
        }

        #[test]
        fn refuses_one_byte_over_budget_leaving_it_untouched() {
            let mut left = 10;
            assert!(!charge(&mut left, 11));
            assert_eq!(left, 10);
        }
    }

    mod data_budget {
        use super::*;

        fn keyed_text() -> (Dynamic, usize) {
            let text = "x".repeat(8);
            let value = Dynamic::from_map([(text.as_str().into(), text.clone().into())].into());
            (value, 2 * text.len() + ENTRY_BYTES)
        }

        #[test]
        fn fits_value_whose_text_key_slot_cost_matches_budget() {
            let (value, spent) = keyed_text();
            assert!(value_fits(&value, 0, &mut spent.clone()));
        }

        #[test]
        fn refuses_value_one_byte_over_text_key_slot_cost() {
            let (value, spent) = keyed_text();
            assert!(!value_fits(&value, 0, &mut (spent - 1)));
        }
    }

    #[test]
    fn scalar_costs_nothing() {
        let mut left = 0;

        assert!(value_fits(&Dynamic::from_int(1), 0, &mut left));
    }

    mod audit_pacing {
        use super::*;

        #[test]
        fn rest_skips_one_step_per_visited_entry() {
            const VISITED: usize = 3;
            let pacing = AuditPacing::default();

            pacing.rest_after(VISITED * ENTRY_BYTES);

            assert!((0..VISITED).all(|_| !pacing.is_due()));
            assert!(pacing.is_due());
        }

        #[rstest]
        #[case::exactly_cap(MAX_STEPS_BETWEEN_AUDITS * ENTRY_BYTES)]
        #[case::one_past_cap((MAX_STEPS_BETWEEN_AUDITS + 1) * ENTRY_BYTES)]
        #[case::whole_frame_budget(MAX_FRAME_DATA_BYTES)]
        #[case::usize_max(usize::MAX)]
        fn rest_never_outlasts_cap_however_much_was_visited(#[case] spent: usize) {
            let pacing = AuditPacing::default();

            pacing.rest_after(spent);

            assert!((0..MAX_STEPS_BETWEEN_AUDITS).all(|_| !pacing.is_due()));
            assert!(pacing.is_due());
        }
    }

    mod read_sampling {
        use super::*;

        const READS: u32 = 1 << 20;

        fn sampled() -> Vec<u32> {
            (0..READS).filter(|read| is_sampled(*read)).collect()
        }

        #[test]
        fn audits_first_read_of_run() {
            assert!(is_sampled(0));
        }

        #[test]
        fn samples_about_one_read_in_two_hundred_fifty_six() {
            const EXPECTED_SAMPLES: usize = 1 << 12;
            const SAMPLE_COUNT_TOLERANCE: usize = 1 << 4;
            assert!(sampled().len().abs_diff(EXPECTED_SAMPLES) <= SAMPLE_COUNT_TOLERANCE);
        }

        #[test]
        fn every_read_window_holds_sample() {
            const LONGEST_TOLERATED_GAP: u32 = 1 << 10;
            let longest_gap = sampled().windows(2).map(|w| w[1] - w[0]).max();
            assert!(longest_gap.is_some_and(|gap| gap <= LONGEST_TOLERATED_GAP));
        }
    }
}
